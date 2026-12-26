//! Only for the browser client. No active links, embedded resources or
//! model-provided markup. The desktop renders these messages in GPUI.
use super::escape;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd, html};

pub(super) const STYLE: &str = include_str!("../../platform/shared-messages.css");

fn fields(text: &str) -> Option<String> {
    let paragraph = text.trim_end_matches(['\r', '\n']);
    if paragraph.contains(['*', '_', '`', '[', ']', '~', '<', '>', '&', '\\']) {
        return None;
    }
    let data = crate::prose::plain_details(paragraph)?;
    let mut out = String::new();
    if let Some(intro) = data.intro {
        out.push_str(&format!("<p>{}</p>", escape(intro)));
    }
    out.push_str("<dl class=answer-details>");
    for (key, value) in data.fields {
        out.push_str(&format!(
            "<dt>{}</dt><dd>{}</dd>",
            escape(key),
            escape(value)
        ));
    }
    out.push_str("</dl>");
    Some(out)
}
pub(super) fn append(out: &mut String, role: &str, source: &str) {
    if role == "user" {
        out.push_str("<article class='message user' aria-label='You'><div>");
        out.push_str(&escape(source));
        out.push_str("</div></article>");
        return;
    }
    if role != "assistant" {
        return;
    }
    out.push_str("<article class='message assistant' aria-label='Assistant'>");
    let parser = Parser::new_ext(
        source,
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH,
    );
    let mut skip = 0usize;
    let mut depth = 0usize;
    let events = parser.into_offset_iter().filter_map(|(event, range)| {
        if skip > 0 {
            match event {
                Event::Start(_) => skip += 1,
                Event::End(_) => skip -= 1,
                _ => {}
            }
            return None;
        }
        match event {
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => {
                skip = 1;
                Some(Event::Text(source[range].into()))
            }
            Event::Start(Tag::Paragraph) if depth == 0 => {
                if let Some(html) = fields(&source[range]) {
                    skip = 1;
                    Some(Event::Html(html.into()))
                } else {
                    depth += 1;
                    Some(event)
                }
            }
            Event::Html(text) | Event::InlineHtml(text) => Some(Event::Text(text)),
            Event::Start(Tag::HtmlBlock) => Some(Event::Start(Tag::Paragraph)),
            Event::End(TagEnd::HtmlBlock) => Some(Event::End(TagEnd::Paragraph)),
            Event::SoftBreak => Some(Event::HardBreak),
            Event::Start(_) => {
                depth += 1;
                Some(event)
            }
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                Some(event)
            }
            _ => Some(event),
        }
    });
    html::push_html(out, events);
    out.push_str("</article>");
}

#[test]
fn only_static_text_and_structured_replies_reach_the_browser() {
    let mut html = String::new();
    append(&mut html, "user", "**plain** <input>");
    append(
        &mut html,
        "assistant",
        "## Notes\n\n**A**\nnext\n\nRecord: Area: Lake | Year: 1950\n\nA | B\n--|--\n1 | 2\n\n![alt](https://example.org/image) [open](https://example.org/) <https://example.org>\n\n<script>run()</script>\n\n- Apple\n- Pear",
    );
    append(&mut html, "system", "hidden");
    for s in [
        "**plain** &lt;input&gt;",
        "<h2>Notes</h2>",
        "<strong>A</strong><br",
        "<dt>Year</dt><dd>1950</dd>",
        "<table>",
        "![alt](https://example.org/image)",
        "[open](https://example.org/)",
        "&lt;script&gt;",
        "<li>Apple</li>",
    ] {
        assert!(html.contains(s), "{s} {html}");
    }
    for s in ["<script", "<input", "<img", "<a ", "hidden"] {
        assert!(!html.contains(s));
    }
}
