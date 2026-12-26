use super::*;
use pulldown_cmark::{Event as Md, Options, Parser, Tag, TagEnd};
use std::ops::Range;
use widgets::*;

#[derive(Default)]
struct Cell {
    text: String,
    spans: Vec<(Range<usize>, HighlightStyle)>,
    links: Vec<(Range<usize>, String)>,
}
#[derive(Default)]
struct Block {
    cells: Vec<Cell>,
    heading: usize,
    code: bool,
    quote: bool,
    rule: bool,
    header: bool,
    table: bool,
    depth: usize,
}
impl Block {
    fn cell(&mut self) -> &mut Cell {
        if self.cells.is_empty() {
            self.cells.push(Cell::default())
        }
        self.cells.last_mut().unwrap()
    }
    fn flush(&mut self, output: &mut Vec<Block>) {
        let block = std::mem::take(self);
        if block.rule || block.table || block.cells.iter().any(|c| !c.text.is_empty()) {
            output.push(block)
        }
    }
}
fn parse(source: &str, accent: Rgba, soft: Rgba) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut block = Block::default();
    let mut styles = vec![HighlightStyle::default()];
    let mut link: Option<(usize, String)> = None;
    let mut lists = Vec::new();
    let mut quotes = 0usize;
    for event in Parser::new_ext(
        source,
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS,
    ) {
        let mut style = *styles.last().unwrap();
        match event {
            Md::Start(Tag::BlockQuote(_)) => {
                block.flush(&mut blocks);
                quotes += 1;
            }
            Md::End(TagEnd::BlockQuote(_)) => {
                block.flush(&mut blocks);
                quotes = quotes.saturating_sub(1);
            }
            Md::Start(Tag::Heading { level, .. }) => {
                block.flush(&mut blocks);
                block.heading = level as usize;
            }
            Md::Start(Tag::CodeBlock(_)) => {
                block.flush(&mut blocks);
                block.code = true;
            }
            Md::Start(Tag::TableHead | Tag::TableRow) => {
                block.flush(&mut blocks);
                block.table = true;
                block.header = matches!(event, Md::Start(Tag::TableHead));
            }
            Md::Start(Tag::TableCell) => block.cells.push(Cell::default()),
            Md::Start(Tag::List(n)) => {
                block.flush(&mut blocks);
                lists.push(n);
            }
            Md::End(TagEnd::List(_)) => {
                block.flush(&mut blocks);
                lists.pop();
            }
            Md::Start(Tag::Item) => {
                block.flush(&mut blocks);
                block.depth = lists.len();
                block.cell().text = if let Some(Some(n)) = lists.last_mut() {
                    let marker = format!("{n}.  ");
                    *n += 1;
                    marker
                } else {
                    "•   ".into()
                };
            }
            Md::End(
                TagEnd::Paragraph
                | TagEnd::Item
                | TagEnd::Heading(_)
                | TagEnd::CodeBlock
                | TagEnd::TableHead
                | TagEnd::TableRow,
            ) => block.flush(&mut blocks),
            Md::Start(Tag::Strong) => {
                style.font_weight = Some(FontWeight::BOLD);
                styles.push(style);
            }
            Md::Start(Tag::Emphasis) => {
                style.font_style = Some(FontStyle::Italic);
                styles.push(style);
            }
            Md::Start(Tag::Strikethrough) => {
                style.strikethrough = Some(Default::default());
                styles.push(style);
            }
            Md::Start(Tag::Link { dest_url, .. }) => {
                if let Ok(url) = services::public_url(&dest_url) {
                    link = Some((block.cell().text.len(), url.to_string()));
                    style.color = Some(accent.into());
                    style.underline = Some(Default::default());
                }
                styles.push(style);
            }
            Md::End(TagEnd::Link) => {
                if let Some((start, url)) = link.take() {
                    let end = block.cell().text.len();
                    if start < end {
                        block.cell().links.push((start..end, url));
                    }
                }
                styles.pop();
            }
            Md::End(TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough) => {
                styles.pop();
            }
            Md::Rule => {
                block.flush(&mut blocks);
                block.rule = true;
                block.flush(&mut blocks);
            }
            Md::SoftBreak | Md::HardBreak => block.cell().text.push('\n'),
            Md::TaskListMarker(done) => {
                block.cell().text.push_str(if done { "☑ " } else { "☐ " })
            }
            Md::Text(_) | Md::InlineHtml(_) | Md::Html(_) | Md::Code(_) => {
                block.quote = quotes > 0;
                if matches!(event, Md::Code(_)) {
                    style.background_color = Some(soft.into());
                }
                let (Md::Text(s) | Md::InlineHtml(s) | Md::Html(s) | Md::Code(s)) = event else {
                    unreachable!()
                };
                let cell = block.cell();
                let start = cell.text.len();
                cell.text.push_str(&s);
                if style != HighlightStyle::default() && !s.is_empty() {
                    cell.spans.push((start..cell.text.len(), style));
                }
            }
            Md::End(TagEnd::HtmlBlock) => block.flush(&mut blocks),
            _ => {}
        }
    }
    block.flush(&mut blocks);
    blocks
}
pub(super) struct Details<'a> {
    pub intro: Option<&'a str>,
    pub fields: Vec<(&'a str, &'a str)>,
}
// Match only a complete plain paragraph. Keep ambiguous text, links, lists,
// code and Markdown tables on their ordinary rendering paths.
fn details(b: &Block) -> Option<Details<'_>> {
    if b.code || b.table || b.quote || b.heading > 0 || b.depth > 0 || b.cells.len() != 1 {
        return None;
    }
    let cell = &b.cells[0];
    let text = cell.text.as_str();
    if !cell.spans.is_empty() || !cell.links.is_empty() {
        return None;
    }
    plain_details(text)
}
pub(super) fn plain_details(text: &str) -> Option<Details<'_>> {
    if !text.contains(" | ") || text.contains(['\r', '\n']) {
        return None;
    }
    static FIELD: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^([\p{L}][\p{L}\p{N} /()-]{0,30}):\s+(.+)$").unwrap()
    });
    let mut intro = None;
    let mut fields = Vec::new();
    for (index, mut item) in text.split(" | ").enumerate() {
        if index == 0
            && let Some((lead, rest)) = item.split_once(':')
            && !lead.contains('|')
            && (1..=80).contains(&lead.chars().count())
            && rest.starts_with(char::is_whitespace)
            && FIELD.is_match(rest.trim())
        {
            intro = Some(&item[..lead.len() + 1]);
            item = rest;
        }
        let caps = FIELD.captures(item.trim())?;
        fields.push((caps.get(1)?.as_str(), caps.get(2)?.as_str()));
    }
    Some(Details { intro, fields })
}

fn measure(fonts: &WindowTextSystem, text: &str, weight: FontWeight) -> f32 {
    measure_cell(fonts, text, weight, 15.)
}
pub(super) fn measure_cell(
    fonts: &WindowTextSystem,
    text: &str,
    weight: FontWeight,
    size: f32,
) -> f32 {
    if text.len() > 1024 {
        return 420.;
    }
    text.lines()
        .map(|s| {
            let font = Font {
                weight,
                ..Default::default()
            };
            let run = TextRun {
                len: s.len(),
                font,
                color: rgb(0).into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            logical(fonts.layout_line(s, px(size), &[run], None).width)
        })
        .fold(0., f32::max)
}
fn fit_columns(blocks: &[Block], fonts: &WindowTextSystem) -> Vec<f32> {
    let mut widths = vec![0f32; blocks[0].cells.len()];
    for (i, b) in blocks.iter().enumerate() {
        if !b.table || (i > 0 && b.header) {
            break;
        }
        for (width, c) in widths.iter_mut().zip(&b.cells) {
            let weight = if b.header || !c.spans.is_empty() {
                FontWeight::BOLD
            } else {
                FontWeight::NORMAL
            };
            // Allow for both borders and fractional glyph advances. Wrapped text
            // still uses the same column on every row.
            *width = width.max((measure(fonts, &c.text, weight) + 22.5).ceil().min(420.));
        }
    }
    widths
}

impl Desktop {
    fn answer_details(
        &self,
        details: Details<'_>,
        fonts: &WindowTextSystem,
        selectable: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let stacked = self.panel.mobile;
        let label_width = details
            .fields
            .iter()
            .map(|(name, _)| measure(fonts, name, FontWeight::SEMIBOLD))
            .fold(0., f32::max)
            .ceil()
            .min(180.);
        let mut part = col()
            .min_w_0()
            .flex_none()
            .gap(px(if stacked { 9. } else { 7.5 }))
            .mb(px(11.))
            .line_height(px(26.25));
        let text = |s: &str, sep, cx: &mut Context<Self>| {
            if selectable {
                self.reading_part(s.to_owned(), vec![], vec![], sep, cx)
            } else {
                div().min_w_0().child(s.to_owned())
            }
        };
        if let Some(intro) = details.intro {
            part = part.child(
                text(intro, "\n", cx)
                    .line_height(px(24.))
                    .mb(px(if stacked { 5. } else { 6.5 })),
            )
        } else {
            part = part.mt(px(7.5))
        }
        for (label, value) in details.fields {
            let group = if stacked {
                col()
            } else {
                div().flex().flex_row().items_start().gap(px(18.75))
            };
            part = part.child(
                group
                    .w_full()
                    .flex_none()
                    .child(
                        text(label, "\n", cx)
                            .font_weight(FontWeight::SEMIBOLD)
                            .when(!stacked, |d| d.flex_none().w(px(label_width))),
                    )
                    .child(text(value, "\t", cx).when(!stacked, |d| d.flex_1())),
            );
        }
        part
    }
    pub fn prose(&self, source: &str, namespace: &str, cx: &mut Context<Self>) -> Div {
        let mut out = col().w_full().min_w_0();
        let mut previous_table = false;
        let summary = namespace == "summary";
        let transcript = namespace.starts_with("run/");
        let selectable =
            (summary || transcript || namespace.starts_with("chat/")) && !self.panel.behind_dialog;
        let mut first_table = true;
        // Keep each table in a single horizontal viewport, including the header.
        let mut table: Option<(usize, Div)> = None;
        let viewport = |index: usize, rows: Div| {
            col()
                .id(SharedString::from(format!("{namespace}/table/{index}")))
                .min_w_0()
                .w_full()
                .flex_none()
                .overflow_x_scroll()
                .child(rows)
        };
        let chat = transcript || namespace.starts_with("chat/");
        let mut blocks = parse(source, self.link(), self.hover());
        let system = cx.text_system().clone();
        let fonts = std::cell::LazyCell::new(move || WindowTextSystem::new(system));
        let mut widths = Vec::<f32>::new();
        let mut label_share = 0.49;
        let mut previous_heading = 0;
        let mut previous_depth = 0;
        for index in 0..blocks.len() {
            if chat && blocks[index].header {
                widths = fit_columns(&blocks[index..], &fonts);
            } else if summary
                && !first_table
                && blocks[index].header
                && blocks[index].cells.len() == 2
            {
                // Leave space for values even when labels contain long measurements.
                let widths = fit_columns(&blocks[index..], &fonts);
                label_share = (widths[0] / (widths[0] + widths[1])).clamp(0.32, 0.74);
            }
            let block = std::mem::take(&mut blocks[index]);
            if (!block.table || block.header)
                && let Some((i, rows)) = table.take()
            {
                out = out.child(viewport(i, rows));
            }
            let columns = block.cells.len();
            if previous_table && !block.table {
                first_table = false;
            }
            let gap = if chat {
                match previous_heading {
                    1 => 28.,
                    2 => 18.,
                    3 => 12.,
                    _ if block.depth > 0 && previous_depth > 0 => 4.5,
                    _ if block.depth > 0 || previous_depth > 0 => 15.,
                    _ => 14.,
                }
            } else if summary && ((previous_table && block.heading > 0) || previous_heading >= 2) {
                0.
            } else if block.depth > 0 {
                5.
            } else if summary && index == 1 {
                if self.panel.narrow { 24. } else { 28. }
            } else {
                14.
            };
            previous_heading = block.heading;
            previous_depth = block.depth;
            if chat && let Some(fields) = details(&block) {
                previous_table = false;
                out = out.child(
                    self.answer_details(fields, &fonts, selectable, cx)
                        .when(index > 0, |d| d.mt(px(gap))),
                );
                continue;
            }
            let mut part = div()
                .flex()
                .flex_row()
                .w_full()
                .min_w_0()
                .flex_none()
                .line_height(px(if summary && block.table {
                    18.
                } else if transcript || (chat && (block.table || block.depth > 0)) {
                    26.25
                } else if summary {
                    25.6
                } else if namespace.starts_with("chat/") {
                    24.
                } else {
                    25.
                }))
                .when(index > 0 && !(previous_table && block.table), |d| {
                    d.mt(px(gap))
                })
                .when(block.rule, |d| d.h(px(1.)).bg(self.line()))
                .when(block.quote, |d| {
                    d.border_l_2()
                        .border_color(self.line())
                        .pl(px(16.))
                        .italic()
                })
                .when(block.depth > 0, |d| {
                    d.pl(px(if chat {
                        8. + 24. * (block.depth.min(6) - 1) as f32
                    } else {
                        16. * block.depth.min(6) as f32
                    }))
                })
                .when(block.header, |d| d.font_weight(FontWeight::SEMIBOLD))
                .when(block.heading > 0, |d| {
                    let size = match block.heading {
                        2 if chat || summary => 16.,
                        3 if chat || summary => 14.,
                        1 if summary && self.panel.narrow => 26.,
                        1 => 30.,
                        2 => 23.,
                        _ => 18.,
                    };
                    d.text_size(px(size))
                        .line_height(px(if summary || (chat && block.heading == 1) {
                            size * 1.2
                        } else if chat && block.heading == 2 {
                            28.
                        } else if chat {
                            size * 1.75
                        } else {
                            size + 7.
                        }))
                        .font_weight(if chat || summary {
                            FontWeight(650.)
                        } else {
                            FontWeight::BOLD
                        })
                });
            previous_table = block.table;
            if block.code {
                let code = block.cells[0].text.clone();
                let display = code.strip_suffix('\n').unwrap_or(&code).to_owned();
                let content = if selectable {
                    self.read_only_text(display, cx)
                } else {
                    div().child(display)
                };
                if chat {
                    let copy = self
                        .hit("Copy code", Copy(code.clone()), cx)
                        .id(SharedString::from(format!("{namespace}/copy/{index}")))
                        .absolute()
                        .top(px(4.))
                        .right(px(4.))
                        .p(px(4.))
                        .bg(self.side())
                        .when(
                            !self.panel.show_actions()
                                && !self
                                    .keyboard_action
                                    .borrow()
                                    .as_ref()
                                    .is_some_and(|cmd| matches!(cmd,Copy(s) if s==&code)),
                            |d| d.invisible().group_hover("code-snippet", |d| d.visible()),
                        )
                        .child(self.symbol("copy-muted", 15.));
                    let area = div()
                        .id(SharedString::from(format!("{namespace}/code/{index}")))
                        .w_full()
                        .min_w_0()
                        .overflow_x_scroll()
                        .whitespace_nowrap()
                        .font_family("Menlo")
                        .text_size(px(12.))
                        .line_height(px(19.8))
                        .child(content);
                    out = out.child(
                        part.relative()
                            .group("code-snippet")
                            .rounded(px(9.))
                            .border_1()
                            .border_color(self.line())
                            .p(px(16.))
                            .bg(self.side())
                            .when(index + 1 == blocks.len(), |d| d.mb(px(8.)))
                            .child(area)
                            .child(copy),
                    );
                    continue;
                }
                out = out.child(
                    part.flex_col()
                        .gap(px(6.))
                        .rounded(px(9.))
                        .border_1()
                        .border_color(self.line())
                        .bg(self.side())
                        .p(px(14.))
                        .child(
                            row().justify_end().child(
                                self.hit("Copy code", Copy(code), cx)
                                    .id(SharedString::from(format!("{namespace}/copy/{index}")))
                                    .p(px(3.))
                                    .child(self.symbol("copy-muted", 15.)),
                            ),
                        )
                        .child(
                            div()
                                .font_family("Menlo")
                                .text_size(px(12.))
                                .line_height(px(20.))
                                .child(content),
                        ),
                );
                continue;
            }
            for (j, c) in block.cells.into_iter().enumerate() {
                let mut cell = div().flex_1().min_w_0().when(block.table, |d| {
                    if chat {
                        d.flex_none()
                            .w(px(widths.get(j).copied().unwrap_or(118.)))
                            .border_b_1()
                            .when(block.header, |d| d.border_t_1())
                            .border_l_1()
                            .when(j + 1 == columns, |d| d.border_r_1())
                            .border_color(self.line())
                            .px(px(9.75))
                            .py(px(5.25))
                    } else if summary {
                        d.border_b_1()
                            .when(block.header, |d| d.border_t_1())
                            .border_l_1()
                            .when(j + 1 == columns, |d| d.border_r_1())
                            .border_color(self.line())
                            .px(px(10.4))
                            .py(px(5.6))
                            .when(j == 0 && columns == 2, |d| {
                                d.flex_none().w(relative(label_share))
                            })
                    } else {
                        d.border_1().border_color(self.line()).px(px(9.)).py(px(5.))
                    }
                });
                let wrap_id = summary
                    && block.table
                    && c.spans.is_empty()
                    && c.links.is_empty()
                    && uuid::Uuid::parse_str(&c.text).is_ok();
                let display = if wrap_id {
                    c.text.replace('-', "-\u{200b}")
                } else {
                    c.text
                };
                if selectable {
                    let separator = if block.table && j > 0 { "\t" } else { "\n" };
                    part = part.child(
                        cell.child(self.reading_part(display, c.spans, c.links, separator, cx)),
                    );
                    if wrap_id {
                        self.panel.summary_reading.borrow_mut().mark_wrapped_id();
                    }
                    continue;
                }
                let text = StyledText::new(display).with_highlights(c.spans);
                if c.links.is_empty() {
                    cell = cell.child(text);
                } else {
                    let (ranges, urls): (Vec<_>, Vec<_>) = c.links.into_iter().unzip();
                    let app = cx.weak_entity();
                    let id = SharedString::from(format!("{namespace}/link/{index}/{j}"));
                    cell = cell.child(InteractiveText::new(id, text).on_click(
                        ranges,
                        move |i, _, cx| {
                            let _ = app
                                .update(cx, |s, cx| s.dispatch(LinkAddress(urls[i].clone()), cx));
                        },
                    ));
                }
                part = part.child(cell);
            }
            if block.table && (chat || columns > 2) {
                let (start, rows) = table.take().unwrap_or_else(|| {
                    (
                        index,
                        if chat {
                            col().flex_none().w(px(widths.iter().sum::<f32>() + 1.))
                        } else {
                            col().flex_none().w_full().min_w(px(columns as f32 * 118.))
                        },
                    )
                });
                table = Some((start, rows.child(part)));
            } else {
                out = out.child(part);
            }
        }
        if let Some((i, rows)) = table {
            out = out.child(viewport(i, rows));
        }
        out
    }
}

#[::core::prelude::v1::test]
fn markdown_keeps_unicode_styles_lists_tables_and_safe_link_targets() {
    let b = parse(
        "1. **Ångström** *🦀*\n2. [Read](https://example.org) [No](file:///a)\n\nA | B\n---|---\n1 | 2\n\n```\n  let x = 1;\n```\n\n<script>x</script>",
        rgb(1),
        rgb(2),
    );
    let a = &b[0].cells[0];
    assert_eq!(&a.text[a.spans[0].0.clone()], "Ångström");
    assert_eq!(&a.text[a.spans[1].0.clone()], "🦀");
    let c = &b[1].cells[0];
    assert!(c.text.starts_with("2."));
    assert_eq!(c.links.len(), 1);
    assert_eq!(&c.text[c.links[0].0.clone()], "Read");
    assert!(b[2].header);
    assert_eq!(b[3].cells.len(), 2);
    assert_eq!(b[4].cells[0].text, "  let x = 1;\n");
    assert!(b[5].cells[0].text.contains("<script>"));
}

#[::core::prelude::v1::test]
fn only_plain_complete_field_lists_use_the_answer_grid() {
    let parse_blocks = |s: &str| parse(s, rgb(1), rgb(2));
    let b =
        parse_blocks("Review: Título: Notes | Revision (2): Ready | Further work: Review: result");
    let found = details(&b[0]).unwrap();
    assert_eq!(found.intro, Some("Review:"));
    assert_eq!(
        found.fields,
        [
            ("Título", "Notes"),
            ("Revision (2)", "Ready"),
            ("Further work", "Review: result")
        ]
    );
    let b = parse_blocks("Name: 🦀 | Count: 1");
    assert!(details(&b[0]).unwrap().intro.is_none());
    for s in [
        "No fields | Count: 1",
        "Name: item | Missing:",
        "Name: **bold** | Title: Book",
        "> First: value | Second: value",
        "Name: [note](https://example.org) | Count: 1",
        "- Name: first | Count: 1",
        "```\nName: item | Count: 1\n```",
        "First: one\nmore | Next: two",
    ] {
        let b = parse_blocks(s);
        assert!(b.iter().all(|v| details(v).is_none()), "{s}");
    }
    let b = parse_blocks("Line one\nLine two  \nLine three");
    assert_eq!(b[0].cells[0].text, "Line one\nLine two\nLine three");
}
