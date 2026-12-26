use super::*;
use crate::exchanges::Turn;
use crate::flow::{self, Selection, Side};

fn pick(event: usize, root: String, decoded: bool, path: Vec<Option<String>>) -> Cmd {
    open_value(
        event,
        &Selection {
            root,
            decoded,
            path,
            block: None,
        },
    )
}
fn open_value(event: usize, selection: &Selection) -> Cmd {
    op(Detail(event, serde_json::to_string(selection).unwrap()))
}
fn target(root: String, decoded: bool) -> Selection {
    Selection {
        root,
        decoded,
        ..Default::default()
    }
}
fn duration_text(n: f64) -> String {
    if n < 1000. {
        format!("{n:.0} ms")
    } else {
        format!("{:.1} s", n / 1000.)
    }
}
fn key_label(key: &str) -> String {
    match key {
        "toolId" => "Tool ID".into(),
        "num_ctx" => "Context length".into(),
        "stdout" => "Output".into(),
        "stderr" => "Error output".into(),
        _ => {
            let mut out = String::new();
            for (i, c) in key.chars().enumerate() {
                if i == 0 {
                    out.extend(c.to_uppercase())
                } else if c == '_' {
                    out.push(' ')
                } else {
                    if c.is_ascii_uppercase() {
                        out.push(' ')
                    }
                    out.push(c)
                }
            }
            out
        }
    }
}
fn raw_block(value: &Value, lines: bool) -> Div {
    let text = flow::source(value);
    div()
        .font_family("Menlo")
        .text_size(px(12.))
        .line_height(px(19.8))
        .child(if value.is_string() {
            text
        } else {
            exchanges::display(text, lines)
        })
}
impl Desktop {
    pub(crate) fn fold_record(
        &self,
        k: &str,
        label: &str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let open = self.yes(k);
        self.hit(label, Toggle(k.into()), cx)
            .min_h(px(41.))
            .py(px(8.))
            .flex_none()
            .aria_expanded(open)
            .gap(px(5.))
            .text_size(px(14.))
            .line_height(px(21.))
            .child(div().text_size(px(12.)).child(if open { "▼" } else { "▶" }))
            .child(bold(label.to_owned()).min_w_0())
    }
    fn payload_text(&self, text: &str, key: &str, cx: &mut Context<Self>) -> Div {
        static MARKDOWN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(r"(?m)^ {0,3}(?:#{1,6} |[-*+] |\d+[.)] |~~~|```|>|---|\|)|\*\*|\*[^*\n]+\*|`[^\n`]+`").unwrap()
        });
        if MARKDOWN.is_match(text) {
            self.prose(text, key, cx)
        } else {
            div().min_w_0().child(if text.is_empty() {
                "Empty text".to_owned()
            } else {
                text.to_owned()
            })
        }
    }
    fn role_colors(&self, role: &str) -> [u32; 4] {
        match (role, self.dark) {
            ("assistant", false) => [0xf1f9f3, 0xcce3d3, 0x00863b, 0x206638],
            ("assistant", true) => [0x202e25, 0x3a5140, 0x40c977, 0x94d9aa],
            ("system", false) => [0xfaf7ed, 0xe6dcc2, 0x8a681b, 0x735614],
            ("system", true) => [0x302d23, 0x544c36, 0xd9b65c, 0xe7ce8d],
            ("tool", false) => [0xf7f3fe, 0xdfd2ed, 0x924ff7, 0x69409e],
            ("tool", true) => [0x2c2635, 0x51415f, 0xad7bf9, 0xcfaefb],
            (_, false) => [0xf1f7ff, 0xccdeef, 0x247bc3, 0x175d99],
            (_, true) => [0x1d2c3c, 0x364e66, 0x66b4ff, 0x9aceff],
        }
    }
    pub(crate) fn formatted_value(
        &self,
        value: &Value,
        key: &str,
        depth: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut body = col()
            .min_w_0()
            .flex_none()
            .text_size(px(14.))
            .line_height(px(23.1));
        let mobile = self.panel.viewport_width <= 600.;
        let count = match value {
            Value::Object(map) => map.len(),
            Value::Array(items) => items.len(),
            Value::String(text) => {
                let groups = if depth < 6 {
                    flow::blocks(text)
                } else {
                    vec![]
                };
                if groups.is_empty() {
                    return body.child(self.payload_text(text, key, cx));
                }
                let mut start = 0;
                for block in groups {
                    let label = format!("{key}/decoded/{}", block.range[0]);
                    if start < block.span[0] {
                        body = body.child(self.payload_text(
                            &text[start..block.span[0]],
                            &format!("{key}/text/{start}"),
                            cx,
                        ));
                    }
                    if let Some(title) = block.label {
                        body = body.child(
                            bold(title.to_owned())
                                .text_size(px(13.))
                                .mt(px(18.))
                                .mb(px(10.)),
                        );
                    }
                    body = body.child(
                        self.formatted_value(&block.value, &label, depth + 1, cx)
                            .bg(rgba(if self.dark { 0x181818a8 } else { 0xffffffa8 }))
                            .border_1()
                            .border_color(self.line())
                            .rounded(px(8.))
                            .px(px(16.))
                            .py(px(12.)),
                    );
                    start = block.span[1];
                }
                if start < text.len() {
                    body = body.child(self.payload_text(
                        &text[start..],
                        &format!("{key}/text/{start}"),
                        cx,
                    ));
                }
                return body;
            }
            _ => {
                return body
                    .when(!value.is_null(), |d| {
                        d.text_color(rgb(self.role_colors("assistant")[3]))
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .child(flow::source(value));
            }
        };
        if count == 0 {
            return body
                .italic()
                .text_color(self.muted())
                .child(if value.is_array() {
                    "Empty list"
                } else {
                    "Empty object"
                });
        }
        let page = format!("{key}/page");
        let limit = self.get(&page).parse::<usize>().unwrap_or(40);
        let nested = |v: &Value| {
            v.as_array().is_some_and(|v| !v.is_empty())
                || v.as_object().is_some_and(|v| !v.is_empty())
        };
        let render = |i: usize, label: &str, child: &Value, cx: &mut Context<Self>| {
            let path = format!("{key}/{i}");
            if depth >= 6 && nested(child) {
                let mut field = col()
                    .flex_none()
                    .min_w_0()
                    .child(self.fold_record(&path, label, cx));
                if self.yes(&path) {
                    field = field.child(
                        self.formatted_value(child, &path, depth + 1, cx)
                            .pl(px(10.)),
                    );
                }
                field
            } else {
                self.formatted_value(child, &path, depth + 1, cx)
            }
        };
        if let Some(values) = value.as_array() {
            for (i, child) in values.iter().take(limit).enumerate() {
                let entry = render(i, &format!("Item {}", i + 1), child, cx);
                body = body.child(
                    row()
                        .items_start()
                        .min_w_0()
                        .flex_none()
                        .when(i > 0, |d| d.mt(px(14.)))
                        .child(
                            div()
                                .w(px(if mobile { 23. } else { 29. }))
                                .flex_none()
                                .text_size(px(12.))
                                .text_color(self.muted())
                                .child(format!("{}.", i + 1)),
                        )
                        .child(div().flex_1().min_w_0().child(entry)),
                );
            }
        } else if let Some(map) = value.as_object() {
            let role = value["role"]
                .as_str()
                .filter(|_| map.contains_key("content"));
            if let Some(role) = role {
                let [bg, line, stripe, ink] = self.role_colors(role);
                body = body
                    .relative()
                    .overflow_hidden()
                    .bg(rgb(bg))
                    .border_1()
                    .border_color(rgb(line))
                    .rounded(px(8.))
                    .px(px(if mobile { 12. } else { 18. }))
                    .py(px(if mobile { 12. } else { 14. }))
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left_0()
                            .w(px(4.))
                            .bg(rgb(stripe)),
                    )
                    .child(
                        bold(key_label(role).to_uppercase())
                            .text_size(px(12.))
                            .text_color(rgb(ink))
                            .mb(px(8.)),
                    );
            }
            let mut first = true;
            for (i, (name, child)) in map.iter().take(limit).enumerate() {
                if role.is_some() && name == "role" {
                    continue;
                }
                let message = role.is_some() && name == "content";
                let stacked = mobile
                    || nested(child)
                    || matches!(name.as_str(), "content" | "stdout" | "answer" | "messages");
                let mut field = if stacked {
                    col().gap(px(if mobile { 3. } else { 8. }))
                } else {
                    row().items_start().gap(px(16.))
                };
                field = field
                    .flex_none()
                    .min_w_0()
                    .pb(px(9.))
                    .when(!message, |d| d.pt(px(9.)))
                    .when(!first, |d| d.border_t_1().border_color(self.line()))
                    .when(name == "input", |d| {
                        d.pl(px(12.))
                            .bg(rgb(self.role_colors("user")[0]))
                            .border_l(px(3.))
                            .border_color(rgb(self.role_colors("user")[2]))
                    });
                first = false;
                let label = key_label(name);
                if !message && !(depth >= 6 && nested(child)) {
                    field = field.child(
                        bold(label.clone())
                            .when(!stacked, |d| d.w(px(130.)).flex_none())
                            .text_size(px(12.))
                            .line_height(px(19.8))
                            .text_color(self.muted())
                            .pt(px(2.)),
                    );
                }
                let entry = render(i, &label, child, cx)
                    .when(matches!(name.as_str(), "id" | "toolId"), |d| {
                        d.font_family("Menlo")
                            .text_size(px(12.))
                            .text_color(rgb(self.role_colors("tool")[3]))
                    })
                    .when(name == "url", |d| {
                        d.text_color(rgb(self.role_colors("user")[3]))
                    })
                    .when(matches!(name.as_str(), "error" | "stderr"), |d| {
                        d.text_color(rgb(if self.dark { 0xff9188 } else { 0xb42318 }))
                    });
                body = body.child(
                    field.child(div().min_w_0().when(!stacked, |d| d.flex_1()).child(entry)),
                );
            }
        }
        if count > limit {
            body = body.child(self.link_button(
                "Show more",
                Choose(page, (limit + 40).to_string()),
                cx,
            ));
        }
        body
    }
    fn payload_card(
        &self,
        title: String,
        outbound: bool,
        payload: &Value,
        key: &str,
        raw: bool,
        cx: &mut Context<Self>,
    ) -> (Div, Div) {
        let head = row()
            .flex_wrap()
            .justify_between()
            .gap(px(12.))
            .child(bold(title.clone()).text_size(px(14.)).line_height(px(17.)))
            .child(
                self.button("Copy", Copy(flow::source(payload)), cx)
                    .px(px(4.))
                    .id(SharedString::from(format!("{key}/copy")))
                    .aria_label(format!("Copy {title}"))
                    .w(px(66.))
                    .h(px(44.))
                    .text_size(px(13.)),
            );
        let mut block = col()
            .flex_none()
            .p(px(14.))
            .gap(px(12.))
            .when(!outbound, |d| d.border_t_1().border_color(self.line()))
            .child(head);
        let display = |v: &Value, k: &str, cx: &mut Context<Self>| {
            if raw {
                raw_block(v, self.yes("ext_lines"))
            } else {
                self.formatted_value(v, k, 0, cx)
            }
        };
        block = block.child(display(payload, key, cx));
        let record = col().border_t_1().border_color(self.line()).child(
            self.fold_record(key, "Koala record (harness)", cx)
                .text_color(self.muted())
                .text_size(px(13.))
                .min_h(px(38.)),
        );
        (block, record)
    }

    pub(crate) fn absent_payload(
        &self,
        t: &Turn,
        tab: &str,
        raw: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let key = format!("ext_absent/{}/{}", t.key(), tab);
        let (payload, saved) = crate::run_details::missing_side(t, tab);
        let (block, mut record) = self.payload_card(
            format!("Koala · No {tab} recorded"),
            tab == "request",
            &payload,
            &key,
            raw,
            cx,
        );
        if self.yes(&key) {
            record = record.child(if raw {
                raw_block(&saved, self.yes("ext_lines"))
            } else {
                self.formatted_value(&saved, &format!("{key}/record"), 0, cx)
            });
        }
        block.child(record)
    }
    pub(crate) fn payload_view(
        &self,
        t: &Turn,
        side: &Side,
        raw: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let target = if t.model() {
            "Model"
        } else if t.records[0]["action"].is_object() || t.records[0]["kind"] == "Tool" {
            "Tool"
        } else if t.archived.is_some() {
            "Connector"
        } else {
            "Koala"
        };
        let title = if side.outbound {
            format!("Koala → {target} · Request")
        } else if side.field == "error" {
            "Koala · Error".into()
        } else if t.archived.is_some()
            && t.model()
            && side.field == "response"
            && !side.payload["text"].is_string()
        {
            "Koala · Response record".into()
        } else if side.field.is_empty() {
            "Koala · Record".into()
        } else {
            format!("{target} → Koala · Response")
        };
        let scoped = self.panel.overlay == Some(crate::panels::Layer::Inspect);
        let projected;
        let content = side.model_content();
        let payload = if let Some(content) = content.as_ref() {
            content
        } else if scoped && side.field.is_empty() {
            projected = crate::run_details::record_side(side.raw, false).unwrap_or(Value::Null);
            &projected
        } else {
            side.payload
        };
        let key = format!("ext_payload/{}/{}", side.key(), side.field);
        let (block, mut record) = self.payload_card(title, side.outbound, payload, &key, raw, cx);
        let display = |v: &Value, k: &str, cx: &mut Context<Self>| {
            if raw {
                raw_block(v, self.yes("ext_lines"))
            } else {
                self.formatted_value(v, k, 0, cx)
            }
        };
        if self.yes(&key) {
            let saved;
            let raw = if scoped && t.archived.is_some() && side.outbound {
                &side.raw["request"]
            } else if scoped {
                saved =
                    crate::run_details::record_side(side.raw, side.outbound).unwrap_or(Value::Null);
                &saved
            } else {
                side.raw
            };
            record = record.child(display(raw, &format!("{key}/record"), cx));
            if !side.outbound && t.model() {
                for (offset, v) in t
                    .records
                    .iter()
                    .enumerate()
                    .skip(1)
                    .filter(|(_, v)| v.get("usage").is_some() || v.get("tool_calls").is_some())
                {
                    let extra;
                    let value = if scoped {
                        extra = crate::run_details::record_side(v, false).unwrap_or(Value::Null);
                        &extra
                    } else {
                        v
                    };
                    record = record.child(display(value, &format!("{key}/extra/{offset}"), cx))
                }
            }
        }
        block.child(record)
    }
    fn field_list(
        &self,
        event: usize,
        value: &Value,
        selection: Selection,
        cx: &mut Context<Self>,
    ) -> Div {
        let key = format!(
            "ext_paths/{event}/{}/{}/{:?}",
            selection.root, selection.decoded, selection.block
        );
        let page = format!("{key}/page");
        let limit = self.get(&page).parse::<usize>().unwrap_or(60);
        let paths = flow::fields(value);
        let mut list = row().flex_wrap().gap(px(4.)).flex_none().my(px(2.));
        for path in paths.iter().take(limit) {
            if path.as_slice() == [None] {
                continue;
            }
            let name = flow::label(path);
            let preview = if let [Some(key)] = path.as_slice() {
                value
                    .get(key)
                    .filter(|v| {
                        v.is_number()
                            || v.is_boolean()
                            || v.as_str().is_some_and(|s| s.chars().count() < 65)
                    })
                    .map(flow::source)
            } else {
                None
            };
            list = list.child(
                self.hit(
                    &name,
                    open_value(
                        event,
                        &Selection {
                            path: path.clone(),
                            ..selection.clone()
                        },
                    ),
                    cx,
                )
                .rounded(px(5.))
                .px(px(7.))
                .py(px(5.))
                .max_w_full()
                .gap(px(6.))
                .font_family("Menlo")
                .text_size(px(12.))
                .line_height(px(15.))
                .bg(self.surface())
                .border_1()
                .border_color(self.line())
                .child(
                    div()
                        .min_w_0()
                        .font_family("Menlo")
                        .text_size(px(12.))
                        .child(name.clone()),
                )
                .when_some(preview, |d, p| {
                    d.child(div().min_w_0().text_color(self.muted()).child(p))
                }),
            );
        }
        if paths.len() > limit {
            list = list.child(self.link_button(
                "Show more",
                Choose(page, (limit + 60).to_string()),
                cx,
            ))
        }
        list
    }
    pub(super) fn finish_timing(&self, t: &Turn, end: i64, ms: i64) -> Div {
        self.timing_meter(
            t,
            "Koala after response",
            Some(ms as f64),
            Some(end.div_euclid(1000)),
            Some(end),
        )
        .border_l_2()
        .border_color(self.line())
        .pl(px(12.))
    }
    fn timing_meter(
        &self,
        t: &Turn,
        caption: &str,
        ms: Option<f64>,
        stamp: Option<i64>,
        at: Option<i64>,
    ) -> Div {
        let duration = ms.map_or_else(|| "Not recorded".to_owned(), duration_text);
        col()
            .flex_none()
            .mt(px(6.))
            .items_end()
            .gap(px(3.))
            .text_size(px(12.))
            .line_height(px(17.))
            .child(bold(format!("{caption} · {duration}")))
            .when_some(ms.filter(|_| t.longest > 0.), |view, d| {
                view.child(
                    div()
                        .w(px(80.))
                        .h(px(3.))
                        .rounded(px(2.))
                        .bg(self.line())
                        .child(
                            div()
                                .h_full()
                                .rounded(px(2.))
                                .bg(self.accent())
                                .w(px((80. * d / t.longest) as f32)),
                        ),
                )
            })
            .when_some(
                t.start_ms
                    .zip(at)
                    .and_then(|(start, end)| end.checked_sub(start))
                    .filter(|n| *n >= 0),
                |view, since| {
                    view.child(
                        div().child(format!("{} since run start", duration_text(since as f64))),
                    )
                },
            )
            .child(
                div().child(
                    stamp
                        .filter(|v| *v > 0 && *v < 100_000_000_000)
                        .map_or_else(
                            || "Time not recorded".to_owned(),
                            agent_overview::response_time,
                        ),
                ),
            )
    }
    fn timing_line(&self, t: &Turn, outbound: bool) -> Div {
        let ms = if outbound {
            t.before_ms.map(|n| n as f64)
        } else {
            t.elapsed()
        };
        let caption = if outbound {
            "Koala before send"
        } else if t.archived.is_some()
            && t.records[0]["nestedExchanges"]
                .as_u64()
                .is_some_and(|n| n > 0)
        {
            "Tool total (includes nested calls)"
        } else if t.model() {
            "Model round trip"
        } else {
            "Tool round trip"
        };
        let stamp = if t.archived.is_some() {
            t.recorded_ms(outbound).map(|v| v.div_euclid(1000))
        } else if outbound {
            t.records[0]["time"].as_i64()
        } else {
            t.records.iter().find_map(|v| {
                v["finishedAt"]
                    .as_i64()
                    .or_else(|| v["recordedAt"].as_i64())
            })
        };
        let mut timing = self.timing_meter(t, caption, ms, stamp, t.recorded_ms(outbound));
        if t.model() {
            let saved = t.usage();
            let usage = saved.as_deref().unwrap_or(&Value::Null);
            let name = if outbound { "input" } else { "output" };
            let mut label = usage[name].as_u64().map_or_else(
                || format!("{name} tokens not recorded"),
                |n| format!("{n} {name} token{}", if n == 1 { "" } else { "s" }),
            );
            if outbound && let Some(n) = usage["input"].as_u64().filter(|n| *n > 0) {
                if let Some(cached) = usage["cached"]
                    .as_u64()
                    .or_else(|| n.checked_sub(usage["fresh"].as_u64()?))
                    .filter(|c| *c <= n)
                {
                    label.push_str(&format!(
                        " · {:.0}% cached",
                        cached as f64 * 100. / n as f64
                    ));
                }
                if let Some(rate) = usage["rate"].as_f64() {
                    label.push_str(&format!(" · {rate:.1} prompt tokens/s"));
                } else if let Some(ms) = usage["promptMs"].as_f64().filter(|ms| *ms > 0.) {
                    let fresh = usage["fresh"].as_u64().unwrap_or(n);
                    label.push_str(&format!(
                        " · {:.1} prompt tokens/s",
                        fresh as f64 * 1000. / ms
                    ));
                }
            }
            timing = timing.child(self.label(label).text_size(px(11.)).line_height(px(15.)));
        }
        timing
    }
    fn flow_side(&self, t: &Turn, side: &Side, cx: &mut Context<Self>) -> Div {
        let e = &t.records[0];
        let value = side.payload;
        let peer = e["request"]["model"]
            .as_str()
            .or_else(|| e["request"]["body"]["model"].as_str())
            .or_else(|| e["request"]["scope"]["payload"]["model"].as_str())
            .or_else(|| e["action"]["tool"].as_str())
            .or_else(|| e["request"]["name"].as_str())
            .or_else(|| e["kind"].as_str())
            .unwrap_or("Koala");
        let name = if side.outbound {
            format!("Koala → {peer}")
        } else if peer == "Koala" {
            t.title()
        } else {
            format!("{peer} → Koala")
        };
        let mut head = col()
            .flex_1()
            .gap(px(2.))
            .child(bold(name.clone()).text_size(px(16.)).line_height(px(20.)))
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(21.))
                    .child(flow::summary(t, side)),
            );
        if !t.model()
            && let Some(preview) = flow::tool_preview(side)
        {
            head = head.child(
                bold(flow::brief(preview, 400))
                    .text_size(px(14.))
                    .line_height(px(21.)),
            );
        }
        let mut card = col()
            .flex_none()
            .rounded(px(10.))
            .border_1()
            .border_color(self.line())
            .bg(if side.outbound {
                self.side()
            } else {
                self.surface()
            })
            .gap(px(6.))
            .p(px(12.))
            .child(
                self.hit(name, pick(side.event, side.root(), false, vec![]), cx)
                    .px(px(6.))
                    .py(px(1.))
                    .flex_none()
                    .child(head),
            );
        let key = format!("ext_step/{}/{}", side.key(), side.field);
        let link = |label: &str, cmd: Cmd, cx: &mut Context<Self>| {
            self.hit(label, cmd, cx)
                .min_h(px(26.))
                .flex_none()
                .text_size(px(13.))
                .line_height(px(18.))
                .text_color(self.muted())
                .child(div().min_w_0().child(label.to_owned()))
        };
        if !side.outbound
            && let Some(results) = value["matches"].as_array().filter(|m| !m.is_empty())
        {
            let mut list = col().flex_none().gap(px(10.)).mt(px(2.)).mb(px(6.));
            for (i, m) in results.iter().enumerate() {
                let title = m["title"]
                    .as_str()
                    .filter(|v| !v.is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("Result {}", i + 1));
                let host = m["url"]
                    .as_str()
                    .and_then(|u| url::Url::parse(u).ok())
                    .and_then(|u| u.host_str().map(str::to_owned));
                let info = col()
                    .min_w_0()
                    .flex_1()
                    .child(bold(title.clone()).text_size(px(13.)).line_height(px(17.)))
                    .when_some(host, |d, v| {
                        d.child(self.label(v).text_size(px(12.)).line_height(px(17.)))
                    })
                    .when(m["description"].is_string(), |d| {
                        d.child(
                            div()
                                .mt(px(3.))
                                .text_size(px(13.))
                                .line_height(px(19.))
                                .child(flow::brief(&m["description"], 180)),
                        )
                    });
                let target = pick(
                    side.event,
                    format!("{}/matches/{i}", side.root()),
                    false,
                    vec![],
                );
                list = list.child(
                    self.hit(title, target, cx)
                        .items_start()
                        .flex_none()
                        .child(
                            self.label(format!("{}.", i + 1))
                                .w(px(24.))
                                .text_size(px(12.)),
                        )
                        .child(info),
                );
            }
            card = card.child(list);
        }
        let root = value.as_object();
        if root.is_some_and(|m| !m.is_empty()) || value.as_array().is_some_and(|a| !a.is_empty()) {
            let k = format!("{key}/fields");
            let keys = root.map_or_else(
                || "Array items".to_string(),
                |m| m.keys().cloned().collect::<Vec<_>>().join(", "),
            );
            let title = if t.model() {
                format!("Fields · {keys}")
            } else {
                "All fields".into()
            };
            card = card.child(self.fold_record(&k, &title, cx));
            if self.yes(&k) {
                card =
                    card.child(self.field_list(side.event, value, target(side.root(), false), cx))
            }
        }
        if side.field == "request" {
            let messages = flow::messages(value);
            if !messages.is_empty() {
                let k = format!("{key}/messages");
                card =
                    card.child(self.fold_record(&k, &format!("Messages ({})", messages.len()), cx));
                if self.yes(&k) {
                    let field = if value["messages"].is_array() {
                        "messages"
                    } else {
                        "input"
                    };
                    for (i, m) in messages.iter().enumerate() {
                        card = card.child(link(
                            &format!(
                                "{} · {} · {}",
                                i + 1,
                                flow::role(m),
                                flow::brief(&m["content"], 110)
                            ),
                            pick(
                                side.event,
                                format!("{}/{field}/{i}", side.root()),
                                false,
                                vec![],
                            ),
                            cx,
                        ));
                        if let Some(text) = m["content"].as_str() {
                            for block in flow::blocks(text) {
                                let fold = format!("{key}/message/{i}/{}", block.range[0]);
                                let label = format!(
                                    "{} · {}",
                                    block.label.unwrap_or("JSON in message"),
                                    i + 1
                                );
                                card = card.child(self.fold_record(&fold, &label, cx).ml(px(12.)));
                                if self.yes(&fold) {
                                    let selection = Selection {
                                        block: Some(block.range),
                                        ..target(
                                            format!("{}/{field}/{i}/content", side.root()),
                                            true,
                                        )
                                    };
                                    card = card
                                        .child(link(
                                            "Decoded JSON",
                                            open_value(side.event, &selection),
                                            cx,
                                        ))
                                        .child(self.field_list(
                                            side.event,
                                            &block.value,
                                            selection,
                                            cx,
                                        ));
                                }
                            }
                        }
                    }
                }
            }
        }
        if side.field == "response" && t.model() {
            let reply = side.reply_value();
            if reply.is_string() {
                card = card.child(link(
                    "Reply text",
                    pick(side.event, side.reply_root(), false, vec![]),
                    cx,
                ));
            }
            if let Some(json) = flow::decoded(reply) {
                let k = format!("{key}/json");
                card = card.child(self.fold_record(&k, "JSON in reply", cx));
                if self.yes(&k) {
                    card = card
                        .child(link(
                            "Decoded JSON",
                            pick(side.event, side.reply_root(), true, vec![]),
                            cx,
                        ))
                        .child(self.field_list(
                            side.event,
                            &json,
                            target(side.reply_root(), true),
                            cx,
                        ))
                }
            }
            if let Some(n) = t.records.iter().position(|v| v.get("tool_calls").is_some()) {
                card = card.child(link(
                    "Tool calls",
                    pick(
                        t.first + n,
                        format!("{}/tool_calls", side.record_root()),
                        false,
                        vec![],
                    ),
                    cx,
                ))
            }
        }
        if side.field == "error" {
            card = card.child(link(
                "Error JSON",
                if t.archived.is_some() {
                    pick(side.event, side.root(), false, vec![])
                } else {
                    op(Detail(side.event, "error".into()))
                },
                cx,
            ))
        }
        card.child(link(
            "Koala record",
            if t.archived.is_some() {
                pick(side.event, side.record_root(), false, vec![])
            } else {
                op(Detail(side.event, "raw".into()))
            },
            cx,
        ))
        .child(self.timing_line(t, side.outbound))
    }
    pub(super) fn exchange_card(
        &self,
        key: &str,
        t: &Turn,
        index: usize,
        summary: Div,
        cx: &mut Context<Self>,
    ) -> (Div, Vec<Div>) {
        let mut replies = Vec::new();
        let mode = self.get("ext_format");
        let toggle = format!("ext_turn/{mode}/{}", t.key());
        let show = mode == "Flow";
        let open = show || (index == 0) != self.yes(&toggle);
        let mut card = if show {
            col()
                .flex_none()
                .gap(px(6.))
                .pl(px(12.))
                .border_l_2()
                .border_color(self.line())
                .child(summary.mb(px(2.)))
        } else {
            col()
                .flex_none()
                .rounded(px(9.))
                .overflow_hidden()
                .border_1()
                .border_color(self.line())
                .bg(self.control())
                .child(
                    self.hit(t.title(), Toggle(toggle), cx)
                        .aria_expanded(open)
                        .px(px(10.))
                        .min_h(px(59.))
                        .gap(px(10.))
                        .flex_none()
                        .rounded(px(0.))
                        .bg(self.side())
                        .border_b_1()
                        .border_color(self.line())
                        .child(self.label(if open { "⌄" } else { "›" }).text_size(px(20.)))
                        .child(summary),
                )
        };
        if open {
            for side in t.sides() {
                let part = if show {
                    self.flow_side(t, &if t.model() { side.as_stream() } else { side }, cx)
                } else {
                    self.payload_view(t, &side, mode == "Raw JSON", cx)
                };
                let part = if side.field == "response"
                    && t.model()
                    && t.archived.is_none()
                    && let Some((offset, event)) =
                        t.records.iter().enumerate().find(|(_, e)| {
                            e["modelStream"]["count"].as_u64().is_some_and(|n| n > 0)
                        }) {
                    let n = event["modelStream"]["count"].as_u64().unwrap_or_default();
                    let label = if event["modelStream"]["omitted"]
                        .as_u64()
                        .is_some_and(|n| n > 0)
                    {
                        format!("Stream events ({n}, partial)")
                    } else {
                        format!("Stream events ({n})")
                    };
                    part.child(row().child(self.link_button(
                        &label,
                        op(Detail(t.first + offset, "stream".into())),
                        cx,
                    )))
                } else {
                    part
                };
                if show
                    && !side.outbound
                    && (side.field == "response"
                        || (t.archived.is_none()
                            && (side.field == "result"
                                || side.field == "error" && side.raw.get("result").is_none())))
                    && let Some(events) = side.raw["browserCheckEvents"].as_array()
                {
                    let research = side.raw["request"]["template"] == "research-browser"
                        || side.raw["action"]["tool"] == "research_browser";
                    let mut timeline = col()
                        .gap(px(4.))
                        .flex_none()
                        .id(("browser-check-timeline", t.first))
                        .role(Role::List)
                        .aria_label("Browser check timeline");
                    for (i, event) in events.iter().enumerate() {
                        let label = match event["event"].as_str() {
                            Some("requested") if research => "Waiting for browser assistance",
                            Some("requested") if event["type"] == "consent" => {
                                "Google requested consent"
                            }
                            Some("requested") => "Google requested a browser check",
                            Some("completed") if research => "User resumed research",
                            Some("completed") => "Check completed · Google returned to results",
                            Some("resumed") => "Koala resumed the search",
                            Some("cancelled") => "Check cancelled",
                            Some("stopped") => "Run stopped before completion",
                            Some("timed-out") => "Check timed out",
                            Some("unconfirmed") => "Check completion unconfirmed",
                            _ => "Browser check event",
                        };
                        let stamp = exchanges::instant(&event["at"])
                            .map(|ms| agent_overview::response_time(ms.div_euclid(1000)));
                        let action = pick(
                            side.event,
                            format!("{}/browserCheckEvents/{i}", side.record_root()),
                            false,
                            vec![],
                        );
                        timeline = timeline.child(
                            div().flex_none().child(
                                self.hit(label, action, cx)
                                    .flex_wrap()
                                    .gap(px(6.))
                                    .py(px(5.))
                                    .text_size(px(13.))
                                    .child(label)
                                    .when_some(stamp, |d, s| {
                                        d.child(self.label(s).text_size(px(12.)))
                                    }),
                            ),
                        );
                    }
                    if !events.is_empty() {
                        if t.archived.is_some() {
                            replies.push(div().flex_none().child(timeline));
                        } else {
                            card = card.child(timeline);
                        }
                    }
                }
                if show
                    && !side.outbound
                    && t.archived.is_none()
                    && (side.field == "result"
                        || side.field == "error" && side.raw.get("result").is_none())
                    && let Some(reads) = side.raw["mailReads"].as_array()
                {
                    let mut messages = col().flex_none().gap(px(4.));
                    for (i, read) in reads.iter().enumerate() {
                        let subject = read["result"]["subject"]
                            .as_str()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("No subject");
                        let label = format!(
                            "{} · {}",
                            i + 1,
                            subject.chars().take(120).collect::<String>()
                        );
                        let open = pick(
                            side.event,
                            format!("{}/mailReads/{i}", side.record_root()),
                            false,
                            vec![],
                        );
                        messages = messages.child(self.link_button(&label, open, cx));
                    }
                    card = card.child(messages);
                }
                if show && t.archived.is_some() && !side.outbound {
                    replies.push(part);
                    continue;
                }
                card = card.child(part);
                if t.archived.is_none()
                    && side.field == "result"
                    && side.payload["template"] == python_tools::MARKDOWN
                    && side.payload["status"] == 0
                    && side.raw["error"].is_null()
                {
                    card = card.child(bar().child(self.button(
                        "Open Markdown",
                        op(OpenMarkdown(key.into(), side.event)),
                        cx,
                    )))
                }
            }
        }
        (card, replies)
    }
}
