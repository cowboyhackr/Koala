use super::*;
use panels::{Operation::*, *};
use widgets::*;
pub(super) struct InfoTip(pub(super) String);
pub(super) fn tip(text: String) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView + 'static {
    move |_, cx| cx.new(|_| InfoTip(text.clone())).into()
}
impl Render for InfoTip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(10.))
            .py(px(6.))
            .rounded(px(6.))
            .bg(rgb(0x222428))
            .text_color(rgb(0xffffff))
            .text_size(px(12.))
            .max_w(px(260.))
            .child(self.0.clone())
    }
}
pub(super) fn connector_logo(svg: &'static [u8], cx: &App) -> std::sync::Arc<RenderImage> {
    type Logos = HashMap<&'static [u8], std::sync::Arc<RenderImage>>;
    thread_local! {static CACHE:std::cell::RefCell<Logos>=Default::default();}
    CACHE.with(|cache| {
        cache
            .borrow_mut()
            .entry(svg)
            .or_insert_with(|| {
                cx.svg_renderer()
                    .render_single_frame(svg, 3.)
                    .expect("bundled connector icon")
            })
            .clone()
    })
}
impl Desktop {
    pub fn brand_icon(&self, n: f32) -> Div {
        if let Some(b) = image::RgbaImage::from_raw(96, 96, self.data.ext.logo.clone()) {
            let data = std::sync::Arc::new(RenderImage::new(vec![image::Frame::new(b)]));
            return div().size(px(n)).child(gpui::img(data).size_full());
        }
        koala_mark(self.dark, n)
    }
    pub fn screen_title(&self, t: &str) -> Div {
        bold(t.to_owned())
            .text_size(px(if self.panel.mobile { 26. } else { 30. }))
            .line_height(px(if self.panel.mobile { 31.2 } else { 36. }))
    }
    pub fn network_model_card(&self, cx: &mut Context<Self>) -> Div {
        let address = self.get("server").trim();
        let label = if local_api::plain_network(address) {
            "Server URL (unencrypted)"
        } else {
            "Server URL"
        };
        let mut card = self
            .card()
            .child(bold("Remote model server"))
            .child(self.field("server", label, 44., cx))
            .child(
                row().child(
                    self.primary(
                        if self.server_check {
                            "Connecting…"
                        } else {
                            "Connect"
                        },
                        Connect,
                        cx,
                    )
                    .h(px(44.)),
                ),
            );
        if let Some((server, result)) = &self.network_models {
            match result {
                Ok(names) => {
                    let active = self.data.selected_server().as_ref() == Ok(server)
                        && names.contains(&self.data.model);
                    card = card.child(self.combo(
                        "network_model",
                        if active {
                            "Active model"
                        } else {
                            "Available models"
                        },
                        if active {
                            &self.data.model
                        } else {
                            "Select a model"
                        },
                        names.iter().map(|m| (m.clone(), m.clone())).collect(),
                        cx,
                    ));
                }
                Err(error) => {
                    card = card.child(
                        div()
                            .text_sm()
                            .text_color(rgb(if self.dark { 0xff817d } else { 0xba2623 }))
                            .child(error.clone()),
                    );
                }
            }
        } else if !self.server_check
            && !address.is_empty()
            && address == self.data.server
            && !self.data.model.is_empty()
        {
            card = card.child(self.label(self.health.label(&self.data)));
        }
        card
    }

    pub fn models_page(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let gutter = if self.panel.mobile { 20. } else { 24. };
        let stacked = width
            - if self.panel.mobile {
                51.
            } else if width < 600. {
                65.
            } else {
                87.
            }
            <= 470.;
        let mut providers = vec![(String::new(), "Custom server".to_owned())];
        providers.extend(
            self.data
                .connections
                .iter()
                .filter(|c| c.local.is_some())
                .map(|c| (c.id.clone(), c.name.clone())),
        );
        let selected = &self.data.model_connection;
        if !providers.iter().any(|(id, _)| id == selected) {
            providers.push((selected.clone(), "Unavailable model connection".into()));
        }
        providers.push(("add-local-model".into(), "Add model server…".into()));
        let missing = !self.data.model.is_empty()
            && (self.model_online() || !self.data.models.is_empty())
            && !self.data.models.contains(&self.data.model);
        let mut available = Vec::new();
        if missing {
            available.push((
                self.data.model.clone(),
                format!("{} (unavailable)", self.data.model),
            ));
        }
        available.extend(self.data.models.iter().map(|m| (m.clone(), m.clone())));
        let mut active = col()
            .flex_none()
            .px(px(gutter))
            .pt(px(gutter))
            .pb(px(18.))
            .gap(px(12.))
            .child(
                row()
                    .h(px(37.))
                    .mb(px(-2.))
                    .child(bold("Active model").text_size(px(16.)))
                    .child(space())
                    .child(
                        match self.pull_server() {
                            Ok(_) => self.link_button("＋  Add model", show(Layer::Model, ""), cx),
                            Err(reason) => row()
                                .id("add-model-unavailable")
                                .when(!self.panel.behind_dialog, |d| {
                                    d.role(Role::Button)
                                        .aria_label("Add model")
                                        .aria_description(reason.clone())
                                })
                                .tooltip(move |_, cx| cx.new(|_| InfoTip(reason.clone())).into())
                                .min_h(px(30.))
                                .text_size(px(13.))
                                .opacity(0.45)
                                .child("＋  Add model"),
                        }
                        .px_0()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(self.ink()),
                    ),
            )
            .child(
                self.combo("provider", "Provider", selected, providers, cx)
                    .line_height(px(16.))
                    .gap(px(14.)),
            )
            .child(
                row()
                    .items_start()
                    .gap(px(10.))
                    .child(
                        self.combo(
                            "model",
                            "",
                            if self.data.models.is_empty()
                                && self.health.state(&self.data) == Some(false)
                            {
                                "Server unavailable"
                            } else if self.data.model.is_empty() {
                                if self.model_online() {
                                    "No models installed"
                                } else {
                                    "No connection"
                                }
                            } else {
                                &self.data.model
                            },
                            available,
                            cx,
                        )
                        .flex_1(),
                    )
                    .child(
                        self.hit("Refresh models", RefreshModels, cx)
                            .mt(px(2.))
                            .size(px(40.))
                            .justify_center()
                            .text_size(px(20.))
                            .child(self.mark(Mark::Refresh, 20.)),
                    ),
            );
        let custom = self.get("saved_server").is_empty();
        let expanded = custom && self.yes("server_expanded");
        let address = self.get("server").trim();
        let plain = crate::local_api::plain_network(address);
        active = active
            .child(div().mt(px(6.)).mb(px(6.)).h(px(1.)).bg(self.line()))
            .child(
                bar()
                    .gap(px(if stacked { 12. } else { 20. }))
                    .child(
                        col()
                            .when(stacked, |d| d.w_full().flex_none())
                            .when(!stacked, |d| d.flex_1().min_w_0())
                            .gap(px(2.))
                            .when(custom, |d| {
                                d.child(
                                    row()
                                        .child(
                                            self.hit(
                                                "Model server",
                                                Toggle("server_expanded".into()),
                                                cx,
                                            )
                                            .when(!self.panel.behind_dialog, |d| {
                                                d.aria_expanded(expanded)
                                            })
                                            .h(px(29.))
                                            .child(
                                                bold(match (expanded, plain) {
                                                    (true, true) => "▾  Model server (unencrypted)",
                                                    (false, true) => {
                                                        "▸  Model server (unencrypted)"
                                                    }
                                                    (true, false) => "▾  Model server",
                                                    _ => "▸  Model server",
                                                }),
                                            ),
                                        )
                                        .when(expanded && !plain, |r| {
                                            r.child(space()).child(
                                                self.link_button(
                                                    "API key",
                                                    Toggle("server_key_expanded".into()),
                                                    cx,
                                                )
                                                .when(!self.panel.behind_dialog, |d| {
                                                    d.aria_expanded(self.yes("server_key_expanded"))
                                                }),
                                            )
                                        }),
                                )
                            })
                            .when(expanded, |d| {
                                d.child(
                                    row()
                                        .gap(px(10.))
                                        .mt(px(6.))
                                        .child(
                                            self.input("server", "Model server URL", "", 44., cx)
                                                .min_w_0()
                                                .flex_1(),
                                        )
                                        .child(
                                            self.button("Connect", Connect, cx)
                                                .h(px(44.))
                                                .px(px(16.))
                                                .text_size(px(13.))
                                                .font_weight(FontWeight::SEMIBOLD),
                                        ),
                                )
                                .when(
                                    !plain && self.yes("server_key_expanded"),
                                    |d| {
                                        d.child(
                                            row()
                                                .gap(px(10.))
                                                .mt(px(6.))
                                                .child(
                                                    self.input(
                                                        "key", "API key", "API key", 44., cx,
                                                    )
                                                    .min_w_0()
                                                    .flex_1(),
                                                )
                                                .child(self.link_button(
                                                    "Remove key",
                                                    RemoveKey,
                                                    cx,
                                                )),
                                        )
                                    },
                                )
                            })
                            .when(!expanded, |d| {
                                d.child(
                                    self.label(if plain && !custom {
                                        format!("{address} (unencrypted)")
                                    } else {
                                        address.to_owned()
                                    })
                                    .line_height(px(16.)),
                                )
                            }),
                    )
                    .child(
                        self.button(
                            match &self.health.probe {
                                crate::model_health::Probe::Running(_) => {
                                    "Testing model connection…"
                                }
                                crate::model_health::Probe::Passed => {
                                    "Test Model Connection · Passed"
                                }
                                crate::model_health::Probe::Failed(_) => {
                                    "Test Model Connection · Failed"
                                }
                                _ if self.server_check => "Connecting…",
                                _ => "Test Model Connection",
                            },
                            TestConnection,
                            cx,
                        )
                        .when(
                            matches!(self.health.probe, crate::model_health::Probe::Passed),
                            |d| {
                                d.text_color(rgb(if self.dark { 0x88db9e } else { 0x176734 }))
                                    .bg(rgb(if self.dark { 0x203427 } else { 0xecf8ef }))
                            },
                        )
                        .when(
                            matches!(self.health.probe, crate::model_health::Probe::Failed(_)),
                            |d| {
                                d.text_color(rgb(if self.dark { 0xff817d } else { 0xba2623 }))
                                    .bg(rgb(if self.dark { 0x3d2324 } else { 0xfff1f1 }))
                            },
                        )
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .px(px(16.))
                        .h(px(44.)),
                    ),
            );
        if let crate::model_health::Probe::Failed(e) = &self.health.probe {
            active = active.child(
                div()
                    .text_sm()
                    .text_color(rgb(if self.dark { 0xff817d } else { 0xba2623 }))
                    .child(e.clone()),
            )
        }
        let [context, memory, speed] = self.model_values();
        let mut cells = if stacked {
            col().gap(px(10.)).flex_none()
        } else {
            row().gap(px(16.)).flex_none()
        };
        for (k, v) in [
            ("Active context", context),
            ("Model memory", memory),
            ("Last response speed", speed),
        ] {
            cells = cells.child(
                (if stacked {
                    row().flex_none().justify_between().gap(px(12.)).flex_wrap()
                } else {
                    col().flex_1().gap(px(5.))
                })
                .child(self.label(k).line_height(px(16.)))
                .child({
                    let label = bold(v).text_size(px(15.)).line_height(px(18.));
                    if k == "Last response speed"
                        && let Some(time) = self.speed_time()
                    {
                        label
                            .id("model-response-speed")
                            .aria_description(time.clone())
                            .tooltip(move |_, cx| cx.new(|_| InfoTip(time.clone())).into())
                            .into_any_element()
                    } else {
                        label.into_any_element()
                    }
                }),
            )
        }
        let meters = col()
            .bg(self.side())
            .px(px(gutter))
            .pt(px(10.))
            .pb(px(20.))
            .gap(px(8.))
            .border_t_1()
            .border_color(self.line())
            .child(
                row().child(bold("Model statistics")).child(space()).child(
                    self.hit("Refresh model statistics", op(Stats), cx)
                        .justify_center()
                        .size(px(40.))
                        .child(self.mark(Mark::Refresh, 20.)),
                ),
            )
            .child(cells)
            .when_some(self.stats_error(), |d, message| {
                d.child(
                    div()
                        .mt(px(4.))
                        .p(px(12.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(rgb(if self.dark { 0x773531 } else { 0xf1c2bd }))
                        .bg(rgb(if self.dark { 0x382220 } else { 0xfff3f1 }))
                        .text_color(rgb(if self.dark { 0xffaba4 } else { 0xb42318 }))
                        .text_size(px(13.))
                        .line_height(px(18.))
                        .child(message.to_owned()),
                )
            });
        let section = |title: &str| {
            self.card().p(px(gutter)).gap_0().child(
                bold(title.to_owned())
                    .text_size(px(16.))
                    .line_height(px(18.))
                    .mb(px(4.)),
            )
        };
        let setting = |label: &str, control: Div| {
            let label = bold(label.to_owned())
                .text_size(px(13.))
                .line_height(px(16.));
            if stacked {
                col().gap(px(8.)).child(label).child(control)
            } else {
                row()
                    .gap(px(18.))
                    .child(label.flex_1())
                    .child(control.w(px(192.)).flex_none())
            }
        };
        let limits = || {
            col()
                .py(px(14.))
                .border_b_1()
                .border_color(self.line())
                .when(stacked, |d| d.gap(px(8.)))
        };
        let mut models = vec![(String::new(), "Active model".to_owned())];
        models.extend(self.data.models.iter().map(|m| (m.clone(), m.clone())));
        let selected = self.get("routine");
        if !selected.is_empty() && !self.data.models.iter().any(|m| m == selected) {
            models.push((selected.to_owned(), format!("{selected} (unavailable)")));
        }
        let parameters = section("Agent inference")
            .child(limits().child(setting(
                "Connector and first tool decisions",
                self.combo("routine", "", selected, models, cx),
            )))
            .child(limits().child(setting(
                "Concurrent scheduled agents",
                self.dropdown("parallel", "", &["1", "2", "3", "4"], cx),
            )));
        let mut bench = self.card().p(px(gutter)).child(
            self.hit("Model server benchmark", Toggle("bench".into()), cx)
                .h(px(45.5))
                .text_size(px(17.))
                .line_height(px(20.))
                .child(bold(if self.yes("bench") {
                    "▾  Model server benchmark"
                } else {
                    "▸  Model server benchmark"
                })),
        );
        if self.yes("bench") {
            let busy = self.panel.bench_stop.is_some();
            let engine = self
                .dropdown(
                    "backend",
                    "Engine",
                    &["llama.cpp", "Ollama", "MLX", "vLLM"],
                    cx,
                )
                .line_height(px(16.));
            let url = self
                .field("bench_url", "Server URL", 44., cx)
                .line_height(px(16.));
            let server = if stacked {
                col().gap(px(14.)).child(engine).child(url)
            } else {
                row()
                    .gap(px(14.))
                    .child(engine.w(relative(0.326)))
                    .child(url.flex_1())
            };
            bench = bench
                .child(server.mt(px(4.)))
                .child(self.benchmark_input(cx).line_height(px(16.)))
                .child(
                    row()
                        .when(busy, |d| {
                            d.child(self.label(format!("Task {} of 3", self.panel.bench_task)))
                        })
                        .child(space())
                        .child(
                            self.button(
                                if busy { "Stop" } else { "Run benchmark" },
                                op(Benchmark),
                                cx,
                            )
                            .h(px(44.))
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD),
                        ),
                );
            for (engine, report) in &self.data.ext.benchmarks {
                let date = report["timestamp"]
                    .as_i64()
                    .and_then(|s| time::OffsetDateTime::from_unix_timestamp(s).ok())
                    .map(crate::timing::local_date)
                    .unwrap_or_else(|| "Date unavailable".into());
                let mut section = col()
                    .mt(px(6.))
                    .line_height(px(18.))
                    .pt(px(16.))
                    .border_t_1()
                    .border_color(self.line())
                    .gap(px(4.))
                    .child(bold(format!(
                        "{} · {}",
                        engine,
                        report["model"].as_str().unwrap_or_default()
                    )))
                    .child(
                        self.label(format!(
                            "{} · {}",
                            report["server"].as_str().unwrap_or_default(),
                            date
                        ))
                        .line_height(px(15.)),
                    );
                for (index, line) in crate::model_stats::benchmark_values(report)
                    .chunks(3)
                    .enumerate()
                {
                    let mut stats = if stacked { col() } else { row() };
                    for (label, value) in line {
                        let cell = if stacked {
                            row()
                        } else {
                            col().gap(px(5.)).flex_1()
                        };
                        stats = stats.child(
                            cell.child(self.label(*label).line_height(px(15.)))
                                .when(stacked, |d| d.child(space()))
                                .child(bold(value.clone()).text_size(px(15.))),
                        );
                    }
                    section =
                        section.child(stats.gap(px(10.)).mt(px(if index == 0 { 11. } else { 6. })));
                }
                for task in report["samples"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|r| r["passed"] == false)
                {
                    section = section.child(div().my(px(12.)).text_size(px(16.)).child(format!(
                        "Failed · {}",
                        task["name"].as_str().unwrap_or_default()
                    )));
                }
                bench = bench.child(section);
            }
        }
        let save = |key: &'static str, cx: &mut Context<Self>| {
            self.button("Save", SaveRequest(key), cx)
                .aria_label(match key {
                    "tool_limit" => "Save tool-call limit",
                    "ctx" => "Save context length",
                    _ => "Save generation settings",
                })
                .w(px(64.))
                .h(px(44.))
                .px(px(8.))
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
        };
        let input = |key: &'static str, label: &str, cx: &mut Context<Self>| {
            row()
                .gap(px(10.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(self.input(key, label, "", 44., cx)),
                )
                .child(save(key, cx))
        };
        let mut calls = limits().child(setting(
            "Tool-call limit",
            self.dropdown("request_mode", "", &["Set limit", "No limit"], cx),
        ));
        if self.get("request_mode") == "No limit" {
            calls = calls.child(row().child(save("tool_limit", cx)));
        } else {
            calls = calls.child(setting(
                "Tool calls per request",
                input("tool_limit", "Tool calls per request", cx),
            ));
        }
        let mut request = self
            .card()
            .p(px(gutter))
            .gap_0()
            .child(
                row()
                    .h(px(18.))
                    .mb(px(4.))
                    .child(
                        bold("Request settings")
                            .text_size(px(16.))
                            .line_height(px(18.)),
                    )
                    .child(space())
                    .child(
                        self.hit("Generation settings", Toggle("generation".into()), cx)
                            .tooltip(tip("Generation settings".into()))
                            .size(px(34.))
                            .justify_center()
                            .when(self.yes("generation"), |d| d.bg(self.hover()))
                            .child(glyph("settings", 17., self.dark.then_some([234, 237, 240]))),
                    ),
            )
            .child(limits().child(setting(
                "Context length (tokens)",
                input("ctx", "Context length (tokens)", cx),
            )))
            .child(calls)
            .child(
                col()
                    .pt(px(18.))
                    .gap(px(10.))
                    .child(
                        bold("System prompt")
                            .text_size(px(13.))
                            .line_height(px(16.)),
                    )
                    .child(self.input(
                        "system",
                        "System prompt",
                        "",
                        if self.panel.mobile { 179.56 } else { 160.34 },
                        cx,
                    ))
                    .child(
                        row().child(space()).child(
                            self.button("Save system prompt", SaveRequest("system"), cx)
                                .h(px(44.))
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD),
                        ),
                    ),
            );
        if self.yes("generation") {
            let mut more = col()
                .mt(px(18.))
                .border_t_1()
                .border_color(self.line())
                .pt(px(18.))
                .gap(px(14.))
                .child(bold("Generation settings"));
            for (key, title) in [
                ("agent_temp", "Agent temperature"),
                ("temperature", "Temperature"),
                ("top_p", "Top P"),
                ("tokens", "Maximum response tokens"),
                ("keep_alive", "Keep alive"),
                ("seed", "Seed (optional)"),
            ] {
                more = more.child(self.field(key, title, 44., cx));
            }
            request = request.child(more.child(row().child(space()).child(save("advanced", cx))));
        }
        col()
            .flex_none()
            .gap(px(20.))
            .child(
                col()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(self.line())
                    .overflow_hidden()
                    .child(active)
                    .child(meters),
            )
            .child(parameters)
            .child(bench)
            .child(request)
    }
    pub fn catalog(&self, cx: &mut Context<Self>) -> Div {
        let mobile = self.panel.mobile;
        let groups = self.panel.section == "Groups";
        let mut page = col().flex_none().gap(px(20.)).child(
            bar()
                .when(mobile, |d| d.gap(px(8.)).gap_y(px(14.)))
                .child(self.screen_title("Tools").when(mobile, |d| d.w_full()))
                .when(!mobile, |d| d.child(space()))
                .child(
                    self.hit("Refresh tools", op(RefreshCatalog), cx)
                        .size(px(40.))
                        .justify_center()
                        .child(self.mark(Mark::Refresh, 20.)),
                )
                .child(
                    self.primary(
                        if groups { "New group" } else { "Add tool" },
                        show(
                            if groups {
                                Layer::Group
                            } else {
                                Layer::ToolType
                            },
                            "",
                        ),
                        cx,
                    )
                    .h(px(44.))
                    .px(px(16.)),
                ),
        );
        let mut tabs = row()
            .id("tool-tabs")
            .when(!self.panel.behind_dialog, |d| {
                d.role(Role::TabList).aria_label("Tool catalog")
            })
            .mt(px(8.))
            .gap(px(if mobile { 0. } else { 4. }))
            .border_b_1()
            .border_color(self.line());
        for name in ["Tools", "Groups"] {
            tabs = tabs.child(
                self.tab_button(
                    name,
                    op(Section(name.into())),
                    format!("#tool-tab/{name}"),
                    cx,
                )
                .when(!self.panel.behind_dialog, |d| {
                    d.role(Role::Tab)
                        .aria_selected((name == "Groups") == groups)
                })
                .when(mobile, |d| d.flex_1().justify_center())
                .text_size(px(16.))
                .text_color(if (name == "Groups") == groups {
                    self.ink()
                } else {
                    self.muted()
                })
                .h(px(44.))
                .px(px(14.))
                .rounded_none()
                .when((name == "Groups") == groups, |d| {
                    d.border_b_2()
                        .border_color(rgb(0x339cff))
                        .font_weight(FontWeight::SEMIBOLD)
                })
                .child(name),
            )
        }
        page = page.child(tabs);
        if groups {
            if self.data.ext.groups.is_empty() {
                return page.child(self.label("No tool groups"));
            }
            let mut list = col().flex_none();
            for g in &self.data.ext.groups {
                let info = col()
                    .min_w_0()
                    .gap(px(2.))
                    .child(bold(g.name.clone()).text_size(px(16.)).line_height(px(19.)))
                    .child(self.label(g.members(&self.data)).line_height(px(18.85)));
                let edit = self
                    .button("Edit", show(Layer::Group, &g.id), cx)
                    .aria_label(format!("Edit group: {}", g.name))
                    .h(px(44.))
                    .px(px(16.));
                let item = if mobile {
                    col().gap(px(8.)).child(info).child(row().child(edit))
                } else {
                    row().gap(px(12.)).child(info.flex_1()).child(edit)
                };
                list = list.child(
                    item.flex_none()
                        .py(px(14.))
                        .border_b_1()
                        .border_color(self.line()),
                );
            }
            return page.child(list);
        }
        let recent = self.panel.recent_tool_removal.as_ref();
        if let Some(tool) = self
            .data
            .ext
            .catalog
            .iter()
            .find(|d| d.archived && recent == Some(&d.id))
        {
            page = page.child(
                row()
                    .gap(px(8.))
                    .child(
                        div()
                            .id("tool-undo")
                            .role(Role::Status)
                            .child("Tool deleted."),
                    )
                    .child(
                        self.button("Undo", op(UndoTool(tool.id.clone())), cx)
                            .aria_label(format!("Undo deletion of {}", tool.name))
                            .h(px(44.)),
                    ),
            );
        }
        let mut list = col().flex_none();
        for (id, name, description) in self.data.definitions() {
            let edit_label = format!("Edit tool: {name}");
            let badge = name
                .split_whitespace()
                .filter_map(|w| w.chars().next())
                .take(2)
                .collect::<String>();
            let info = row()
                .when(!mobile, |d| d.flex_1())
                .when(mobile, |d| d.w_full().flex_none())
                .min_w_0()
                .gap(px(12.))
                .child(
                    row()
                        .size(px(38.))
                        .flex_none()
                        .justify_center()
                        .rounded(px(10.))
                        .bg(linear_gradient(
                            145.,
                            linear_color_stop(rgb(if self.dark { 0xffffff } else { 0x626262 }), 0.),
                            linear_color_stop(rgb(if self.dark { 0xaaaaaa } else { 0x080808 }), 1.),
                        ))
                        .text_color(rgb(if self.dark { 0x101010 } else { 0xffffff }))
                        .child(if let Some(svg) = crate::tool_icons::icon(&id, self.dark) {
                            gpui::img(connector_logo(svg, cx))
                                .size(px(21.))
                                .into_any_element()
                        } else {
                            bold(badge).text_size(px(14.)).into_any_element()
                        }),
                )
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.))
                        .child(bold(name).text_size(px(16.)).line_height(px(18.)))
                        .child(
                            self.label(description)
                                .text_size(px(13.))
                                .line_height(px(18.84)),
                        )
                        .child(
                            row()
                                .gap(px(4.))
                                .text_color(self.muted())
                                .text_size(px(12.))
                                .line_height(px(17.))
                                .child(div().flex_none().child("Tool ID"))
                                .child(
                                    div()
                                        .min_w_0()
                                        .font_family("Menlo")
                                        .child(self.data.tool_id(&id).to_owned()),
                                ),
                        ),
                );
            let actions = row()
                .flex_none()
                .flex_wrap()
                .gap(px(8.))
                .when(mobile, |d| d.pl(px(50.)))
                .when(id == "computer", |d| {
                    d.child(
                        self.button("Demo", Open(Modal::Demo, String::new()), cx)
                            .aria_label("Computer Use demo")
                            .h(px(44.))
                            .px(px(16.)),
                    )
                })
                .child(
                    self.button("Edit", self.tool_editor(&id), cx)
                        .aria_label(edit_label)
                        .h(px(44.))
                        .px(px(16.)),
                );
            let item = if mobile {
                col().gap(px(8.)).child(info).child(actions)
            } else {
                row().gap(px(16.)).child(info).child(actions)
            };
            list = list.child(
                item.flex_none()
                    .min_h(px(87.))
                    .py(px(14.))
                    .border_b_1()
                    .border_color(self.line()),
            );
        }
        page = page.child(list);
        for d in self
            .data
            .ext
            .catalog
            .iter()
            .filter(|d| d.archived && recent != Some(&d.id))
        {
            page = page.child(
                row().child(self.label(d.name.clone())).child(
                    self.link_button("Undo", op(UndoTool(d.id.clone())), cx)
                        .aria_label(format!("Undo deletion of {}", d.name)),
                ),
            );
        }
        page
    }
    pub fn connectors(&self, cx: &mut Context<Self>) -> Div {
        let selected = self.get("project_account");
        let project = self.data.projects.iter().find(|p| p.id == selected);
        let mobile = self.panel.mobile;
        let mut page = col()
            .flex_none()
            .child(
                row()
                    .mb(px(24.))
                    .child(self.screen_title("Connectors"))
                    .child(space())
                    .child(
                        self.hit("Refresh connectors", op(RefreshConnectors), cx)
                            .size(px(40.))
                            .justify_center()
                            .child(self.mark(Mark::Refresh, 20.)),
                    ),
            )
            .when(!self.panel.connector_problem.is_empty(), |d| {
                d.child(
                    self.lookup_error(&self.panel.connector_problem, op(RefreshConnectors), cx)
                        .mb(px(16.)),
                )
            })
            .child(
                self.combo(
                    "project_account",
                    "Project",
                    selected,
                    self.data.project_choices(true),
                    cx,
                )
                .max_w(px(420.))
                .mb(px(24.)),
            );
        if project.is_none() {
            page = page.child(
                bar().child(
                    self.primary("New project", Open(Modal::Project, String::new()), cx)
                        .h(px(44.))
                        .px(px(16.)),
                ),
            );
        }
        let mut list = col().rounded(px(12.)).border_1().border_color(self.line());
        let logos: [(&str, &str, &[u8]); 4] = [
            (
                "Gmail",
                "Connect Gmail",
                include_bytes!("../../platform/gmail.svg"),
            ),
            (
                "Zoho",
                "Zoho Mail",
                include_bytes!("../../platform/zoho.svg"),
            ),
            (
                "Talk2Machine",
                "Talk2Machine",
                include_bytes!("../../platform/zoho.svg"),
            ),
            (
                "Files",
                "File paths",
                include_bytes!("../../platform/files.svg"),
            ),
        ];
        for (provider, title, svg) in logos {
            let accounts = self
                .data
                .ext
                .mail
                .iter()
                .filter(|a| {
                    project.is_some() && a.project == selected && mail::connector(a) == provider
                })
                .collect::<Vec<_>>();
            for i in 0..accounts.len().max(1) {
                let account = accounts.get(i);
                let caption = if let Some(a) = account
                    && (provider == "Gmail" || accounts.len() > 1)
                {
                    mail::mailbox_name(a, &self.data.ext.mail)
                } else {
                    title
                };
                let (connected, unavailable) = if provider == "Files" {
                    let paths = self
                        .data
                        .connections
                        .iter()
                        .filter(|c| {
                            c.folder_connection()
                                && project.is_some_and(|p| p.connections.contains(&c.id))
                        })
                        .collect::<Vec<_>>();
                    (
                        !paths.is_empty(),
                        paths
                            .iter()
                            .any(|c| self.panel.connector_state.get(&c.id) == Some(&false)),
                    )
                } else {
                    (
                        account.is_some(),
                        account.is_some_and(|a| {
                            mail::check_binding(a).is_err()
                                || self.panel.connector_state.get(&a.id) == Some(&false)
                        }),
                    )
                };
                let (state, tint) = if project.is_none() {
                    ("No project", 0x73777e)
                } else if account.is_some_and(|a| mail::sign_in_needed(&a.id)) {
                    ("Sign in", 0xc38107)
                } else if unavailable {
                    ("Unavailable", 0xab3219)
                } else if connected {
                    ("Connected", 0x18794e)
                } else {
                    ("Not connected", 0xc38107)
                };
                let n = if mobile { 30. } else { 36. };
                let content = row()
                    .flex_1()
                    .min_w_0()
                    .min_h(px(if mobile { 80. } else { 88. }))
                    .px(px(if mobile { 14. } else { 24. }))
                    .gap(px(if mobile { 10. } else { 16. }))
                    .when(provider != "Files", |d| {
                        d.border_b_1().border_color(self.line())
                    })
                    .child(gpui::img(connector_logo(svg, cx)).size(px(n)).flex_none())
                    .child(
                        bold(caption.to_owned())
                            .text_size(px(if mobile { 14. } else { 16. }))
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    )
                    .child(
                        row()
                            .flex_none()
                            .gap(px(if mobile { 5. } else { 8. }))
                            .child(div().size(px(8.)).rounded_full().bg(rgb(tint)))
                            .child(
                                self.label(state)
                                    .text_size(px(if mobile { 11. } else { 12. })),
                            ),
                    )
                    .child(self.mark(Mark::Forward, if mobile { 12. } else { 16. }));
                if project.is_none() {
                    list = list.child(content.opacity(0.5));
                    continue;
                }
                let command = if provider == "Files" {
                    op(ProjectPath(project_paths::Action::Open))
                } else {
                    op(MailSettings(
                        provider.into(),
                        account.map(|a| a.id.clone()).unwrap_or_default(),
                    ))
                };
                list = list.child(
                    self.hit(
                        format!("{title} {}", account.map_or(caption, |a| a.email.as_str())),
                        command,
                        cx,
                    )
                    .child(content),
                );
            }
        }
        page = page.child(list);
        let mut connections = self.card().child(
            bar()
                .child(
                    bold("Project connections")
                        .text_size(px(17.))
                        .flex_1()
                        .min_w_0(),
                )
                .child(
                    self.button("New connection", Open(Modal::Connection, String::new()), cx)
                        .h(px(44.))
                        .px(px(16.))
                        .flex_none(),
                ),
        );
        for c in self.data.configured_connections() {
            let enabled = !self.data.inactive(&c.id);
            connections = connections.child(
                bar()
                    .child(
                        col().flex_1().child(bold(c.name.clone())).child(
                            self.label(if !enabled {
                                "Disabled".to_owned()
                            } else {
                                c.pages
                                    .as_ref()
                                    .map(|d| format!("Cloudflare Pages · {}", d.project))
                                    .unwrap_or_else(|| {
                                        if let Some(local) = &c.local {
                                            local.endpoint.clone()
                                        } else if c.repository.is_some() {
                                            "Repository".into()
                                        } else if c.execution.is_some() {
                                            "Execution".into()
                                        } else if c.youtube.is_some() {
                                            "YouTube API".into()
                                        } else {
                                            c.folder.clone()
                                        }
                                    })
                            })
                            .truncate(),
                        ),
                    )
                    .when(enabled && c.folder_connection(), |b| {
                        b.child(self.button("Open folder", Browse(c.id.clone(), String::new()), cx))
                    })
                    .when(enabled, |b| {
                        b.child(
                            self.button("Test", CheckSaved(c.id.clone()), cx)
                                .aria_label(format!("Test connection: {}", c.name)),
                        )
                    })
                    .child(
                        self.button("Edit", Open(Modal::Connection, c.id.clone()), cx)
                            .aria_label(format!("Edit connection: {}", c.name)),
                    ),
            );
            if let Some((_, result)) = self.connection_status.get(&c.id) {
                connections = connections.child(self.label(result.clone()))
            }
        }
        page.child(connections)
    }
    pub fn agent_list(&self, cx: &mut Context<Self>) -> Div {
        let selected = self
            .data
            .agents
            .iter()
            .find(|a| a.id == self.panel.agent_page);
        let mut view = col().flex_none().child(
            bar()
                .mb(px(28.))
                .when(self.panel.mobile, |d| d.gap_y(px(14.)))
                .child(
                    self.screen_title(selected.map_or("Agents", |a| a.settings.name.as_str()))
                        .when(self.panel.mobile, |d| d.w_full()),
                )
                .when(!self.panel.mobile, |d| d.child(space()))
                .child(
                    self.hit("Dictate agent instructions", op(StartDictation), cx)
                        .size(px(40.))
                        .justify_center()
                        .child(self.symbol("microphone", 20.)),
                )
                .child(
                    self.button("Connectors", Go(View::Connections), cx)
                        .h(px(44.))
                        .text_size(px(13.))
                        .px(px(16.)),
                ),
        );
        let paused = self.data.paused_until > now();
        let mut summary = bar()
            .px(px(20.))
            .min_h(px(58.))
            .bg(self.side())
            .border_1()
            .border_color(self.line())
            .rounded(px(10.));
        summary = summary
            .text_size(px(12.))
            .line_height(px(18.))
            .gap_y(px(4.))
            .py(px(18.))
            .child(self.label("Runs").text_size(px(12.)))
            .child(
                self.hit("Pause or resume schedules", Resume, cx)
                    .child(if paused {
                        "Paused until tomorrow"
                    } else {
                        "While Koala is open"
                    }),
            )
            .child(self.label("Time zone").text_size(px(12.)).ml(px(12.)))
            .child("Host local time")
            .child(self.label("Model").text_size(px(12.)).ml(px(12.)))
            .child(if self.data.model.is_empty() {
                "No connection".into()
            } else {
                self.data.model.clone()
            });
        view = view.child(summary.mb(px(18.)));
        if let Some(a) = selected {
            return view.child(self.agent_overview(a, cx));
        }
        if self.data.agents.is_empty() {
            view.child(div().text_size(px(14.)).child("No agents"))
        } else {
            view.child(self.agent_rows(cx))
        }
    }
    pub fn contexts_view(&self, cx: &mut Context<Self>) -> Div {
        let section = self.panel.section.as_str();
        let mut tabs = bar().gap(px(12.));
        for name in ["Records", "Access", "Review", "History", "Runs", "New"] {
            tabs = tabs.child(
                self.button(name, op(Section(name.into())), cx)
                    .h(px(44.))
                    .px(px(16.))
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .when(
                        name == section || section.is_empty() && name == "Records",
                        |d| d.bg(self.side()).underline().font_weight(FontWeight::BOLD),
                    ),
            );
        }
        tabs = tabs.child(
            self.button("Back up", op(Backup), cx)
                .h(px(44.))
                .px(px(16.))
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD),
        );
        let mut page = col().gap(px(16.)).child(tabs);
        if matches!(section, "Access" | "Runs") {
            return page.child(self.context_permissions(section == "Runs", cx));
        }
        if section == "New" {
            return page.child(self.new_context_fields(cx));
        }
        let choices = self
            .data
            .ext
            .contexts
            .iter()
            .filter(|r| !r.archived)
            .map(|c| (c.id.clone(), c.name.clone()))
            .collect::<Vec<_>>();
        let selected = self.get("record_picker");
        if let Some(c) = self
            .data
            .ext
            .contexts
            .iter()
            .find(|c| !c.archived && c.id == selected)
        {
            page = page.child(self.combo("record_picker", "Context", selected, choices, cx));
            page = match section {
                "Review" if c.family() => page.child(self.family_proposals(c, cx)),
                "Review" => page.child(self.proposals(c, cx)),
                "History" => page.child(self.context_history(c, cx)),
                _ if !c.kind.is_empty() => page.child(self.context_rows(c, cx)),
                _ => page.child(
                    self.card()
                        .child(
                            bar()
                                .child(bold(c.name.clone()))
                                .child(space())
                                .child(self.label(format!("Revision {}", c.revision)))
                                .child(self.context_button(
                                    "Edit",
                                    show(Layer::Context, &c.id),
                                    cx,
                                )),
                        )
                        .child(div().line_clamp(3).child(c.text.clone())),
                ),
            }
        } else if !choices.is_empty() {
            page = page.child(self.combo("record_picker", "Context", "", choices, cx))
        } else {
            page = page.child(
                div()
                    .text_size(px(14.))
                    .line_height(px(22.))
                    .py(px(14.))
                    .child("No contexts"),
            );
        }
        if section == "Review" {
            for c in self.data.ext.contexts.iter().filter(|c| c.archived) {
                page =
                    page.child(bar().child(bold(c.name.clone())).child(space()).child(
                        self.context_button("Restore", op(RestoreContext(c.id.clone())), cx),
                    ));
            }
        }
        page
    }
}

impl Desktop {
    pub fn sheet(&self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let (title, max) = match self.view {
            View::Evals => ("Evals", 1088.),
            View::Contexts => ("Contexts", 768.),
            _ => ("Unread chats", 440.),
        };
        let mut top = row().flex_none().gap(px(12.)).child(
            bold(title)
                .when(self.view == View::Contexts, |d| {
                    d.mt(px(4.)).line_height(px(18.))
                })
                .text_size(px(if self.view == View::Activity {
                    if width <= 600. { 21. } else { 22. }
                } else {
                    16.
                })),
        );
        if self.view == View::Contexts {
            top = top.items_start();
        }
        if self.view == View::Evals && !self.data.agents.is_empty() {
            top = top
                .flex_wrap()
                .child(
                    self.combo(
                        "eval_agent",
                        "Agent",
                        self.get("eval_agent"),
                        self.data
                            .agents
                            .iter()
                            .map(|a| (a.id.clone(), a.settings.name.clone()))
                            .collect(),
                        cx,
                    )
                    .min_w(px(140.))
                    .flex_1(),
                )
                .when(width >= 550., |d| {
                    d.child(
                        self.button("Refresh", op(Eval("refresh".into())), cx)
                            .h(px(44.))
                            .px(px(16.))
                            .text_size(px(13.)),
                    )
                });
        }
        if self.view != View::Evals {
            top = top.child(space());
        }
        if self.view == View::Contexts && self.panel.section == "History" {
            top = top.child(self.context_button("Import", op(ImportContexts), cx));
        }
        let content = match self.view {
            View::Evals => self
                .evals(width, cx)
                .when(!self.error.is_empty(), |d| d.child(self.problem())),
            View::Contexts => self
                .contexts_view(cx)
                .when(!self.error.is_empty(), |d| d.child(self.problem())),
            _ => {
                let labels = self.data.project_labels();
                let unread = self.data.unread();
                let any = !unread.is_empty();
                let mark_all = if any {
                    self.button("Mark all as read", op(MarkAll), cx)
                        .h(px(44.))
                        .px(px(16.))
                        .text_size(px(13.))
                        .into_any_element()
                } else {
                    row()
                        .h(px(44.))
                        .px(px(16.))
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .border_1()
                        .rounded(px(8.))
                        .border_color(self.control_line())
                        .bg(self.control())
                        .opacity(0.5)
                        .child("Mark all as read")
                        .into_any_element()
                };
                let mut panel = col()
                    .when(any, |d| d.pr(px(14.)))
                    .child(row().justify_end().mb(px(8.)).child(mark_all));
                if !any {
                    panel = panel.child(
                        self.label("All chats read")
                            .text_size(px(14.))
                            .line_height(px(22.4))
                            .py(px(32.)),
                    );
                }
                let today = time::OffsetDateTime::now_local()
                    .unwrap_or_else(|_| time::OffsetDateTime::now_utc())
                    .date();
                let mut last = String::new();
                for c in unread.iter().take(self.panel.activity_limit) {
                    let period = c.period(today);
                    if period != last {
                        panel = panel.child(
                            bold(period.clone())
                                .line_height(px(16.))
                                .when(!last.is_empty(), |d| {
                                    d.mt(px(18.)).border_t_2().border_color(self.line())
                                })
                                .text_size(px(13.))
                                .px(px(8.))
                                .pt(px(12.))
                                .pb(px(6.)),
                        );
                        last = period;
                    }
                    let stamp = if c.updated > 0 && c.updated < 253402300800 {
                        views::stamp(c.updated)
                    } else {
                        "Date unavailable".into()
                    };
                    let title = self.activity_label(c);
                    panel = panel.child(
                        row()
                            .gap(px(8.))
                            .border_b_1()
                            .border_color(self.line())
                            .child(
                                self.hit(title.clone(), Select(c.id.clone()), cx)
                                    .flex_1()
                                    .min_w_0()
                                    .px(px(8.))
                                    .py(px(14.))
                                    .child(
                                        col()
                                            .gap(px(5.))
                                            .min_w_0()
                                            .line_height(px(15.))
                                            .child(
                                                bold(title.clone())
                                                    .text_size(px(16.))
                                                    .line_height(px(18.))
                                                    .line_clamp(2),
                                            )
                                            .child(
                                                self.label(self.data.activity_owner(c, &labels))
                                                    .text_size(px(12.)),
                                            )
                                            .child(self.label(stamp).text_size(px(12.))),
                                    ),
                            )
                            .child(
                                self.hit(
                                    format!("Mark as read: {title}"),
                                    op(MarkRead(c.id.clone())),
                                    cx,
                                )
                                .flex_none()
                                .min_h(px(44.))
                                .p(px(8.))
                                .text_size(px(12.))
                                .child("Mark as read"),
                            ),
                    );
                }
                if unread.len() > self.panel.activity_limit {
                    panel = panel.child(self.button("Show more chats", op(MoreActivity), cx));
                }
                panel.when(!self.error.is_empty(), |d| d.child(self.problem()))
            }
        };
        top = if self.view == View::Evals && width < 550. && !self.data.agents.is_empty() {
            top.child(
                row()
                    .flex_none()
                    .gap(px(12.))
                    .mt(px(8.))
                    .child(
                        self.button("Refresh", op(Eval("refresh".into())), cx)
                            .h(px(44.))
                            .px(px(16.))
                            .text_size(px(13.)),
                    )
                    .child(
                        self.button("Close", Close, cx)
                            .h(px(44.))
                            .px(px(16.))
                            .text_size(px(13.)),
                    ),
            )
        } else if self.view == View::Activity {
            top.child(
                self.hit("Close activity", Close, cx)
                    .size(px(40.))
                    .justify_center()
                    .child(self.mark(Mark::Close, 20.)),
            )
        } else {
            top.child(
                self.button("Close", Close, cx)
                    .h(px(44.))
                    .px(px(16.))
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD),
            )
        };
        if matches!(self.view, View::Evals | View::Contexts) {
            let scroll = self.panel.sheet_scroll.clone();
            let gutter = scroll.max_offset().y > px(0.);
            return row()
                .absolute()
                .inset_0()
                .occlude()
                .justify_center()
                .bg(self.overlay_color())
                .child(
                    col()
                        .relative()
                        .on_children_prepainted(move |_, w, _| {
                            if gutter != (scroll.max_offset().y > px(0.)) {
                                w.request_animation_frame();
                            }
                        })
                        .id("workspace-sheet")
                        .when(!self.panel.behind_dialog, |d| {
                            d.role(Role::Dialog).aria_label(title)
                        })
                        .w(px(if self.view == View::Contexts {
                            (width * 0.94).min(max)
                        } else {
                            (width * 0.96).min(max).min(width - 20.)
                        }))
                        .max_h(px(height * 0.88))
                        .rounded(px(13.))
                        .bg(self.surface())
                        .shadow(self.dialog_shadow())
                        .child(
                            col()
                                .id("sheet-content")
                                .track_scroll(&self.panel.sheet_scroll)
                                .overflow_y_scroll()
                                .min_h_0()
                                .p(px(21.))
                                .when(gutter, |d| d.mr(px(15.)))
                                .gap(px(16.))
                                .child(top)
                                .child(content.flex_none()),
                        )
                        .child(
                            self.scrollbar(&self.panel.sheet_scroll, cx)
                                .when(gutter, |d| {
                                    d.w(px(15.))
                                        .bg(self.control())
                                        .border_l_1()
                                        .border_color(self.line())
                                }),
                        ),
                );
        }
        row()
            .absolute()
            .inset_0()
            .occlude()
            .justify_center()
            .bg(self.overlay_color())
            .child(
                col()
                    .id("workspace-sheet")
                    .when(!self.panel.behind_dialog, |d| {
                        d.role(Role::Dialog).aria_label(title)
                    })
                    .w(px((width - 32.).min(max)))
                    .border_1()
                    .border_color(self.line())
                    .max_h(px(if self.view == View::Activity {
                        height * 0.8
                    } else {
                        height * 0.88
                    }))
                    .p(px(if self.view == View::Activity && width > 600. {
                        28.
                    } else {
                        20.
                    }))
                    .gap(px(if self.view == View::Activity {
                        if width <= 600. { 20. } else { 24. }
                    } else {
                        16.
                    }))
                    .rounded(px(14.))
                    .bg(self.surface())
                    .shadow(self.dialog_shadow())
                    .child(top)
                    .child(
                        col()
                            .relative()
                            .child(
                                col()
                                    .id("sheet-content")
                                    .track_scroll(&self.panel.sheet_scroll)
                                    .overflow_y_scroll()
                                    .child(content.flex_none()),
                            )
                            .child(self.scrollbar(&self.panel.sheet_scroll, cx)),
                    ),
            )
    }
}
