// A private, non-executing reader for Workspace HTML. No script, network,
// file or navigation capabilities are exposed to the document.
use html5ever::tokenizer::{BufferQueue, StartTag, Token, TokenSink, TokenSinkResult, Tokenizer};
use std::cell::RefCell;
#[derive(Default)]
struct Reader {
    links: Vec<(String, String)>,
    anchor: Option<(String, usize)>,
    hidden: String,
    title: String,
    in_title: bool,
    crawl: bool,
    metadata: serde_json::Map<String, serde_json::Value>,
    tag: String,
    buffer: String,
    blocks: Vec<(String, String)>,
}
impl Reader {
    fn flush(&mut self) {
        let text = if self.tag == "pre" {
            self.buffer.clone()
        } else {
            self.buffer.split_whitespace().collect::<Vec<_>>().join(" ")
        };
        if !text.is_empty() && self.blocks.len() < 4096 {
            self.blocks.push((self.tag.clone(), text));
        }
        self.buffer.clear();
    }
}
#[derive(Default)]
struct Sink(RefCell<Reader>);
impl TokenSink for Sink {
    type Handle = ();
    fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
        let mut r = self.0.borrow_mut();
        match token {
            Token::CharacterTokens(s) if r.in_title && r.title.len() < 4096 => {
                r.title.extend(s.chars().take(512))
            }
            Token::CharacterTokens(s) if r.hidden.is_empty() => r.buffer.push_str(&s),
            Token::TagToken(t) => {
                let name = t.name.as_ref();
                let open = t.kind == StartTag;
                if r.crawl && open && name == "meta" && matches!(r.hidden.as_str(), "" | "head") {
                    let field = t
                        .attrs
                        .iter()
                        .find(|a| matches!(&*a.name.local, "property" | "name"))
                        .and_then(|a| match a.value.trim().to_ascii_lowercase().as_str() {
                            "article:published_time" | "date" | "dc.date" => Some("publishedAt"),
                            "author" | "dc.creator" => Some("author"),
                            _ => None,
                        });
                    if let Some(k) = field
                        && !r.metadata.contains_key(k)
                        && let Some(value) = t
                            .attrs
                            .iter()
                            .find(|a| &*a.name.local == "content")
                            .map(|a| a.value.trim())
                            .filter(|v| !v.is_empty())
                    {
                        r.metadata.insert(
                            k.into(),
                            serde_json::Value::String(value.chars().take(300).collect()),
                        );
                    }
                }
                if name == "title" && matches!(r.hidden.as_str(), "" | "title" | "head") {
                    r.in_title = open && r.title.is_empty();
                } else if name == "head" && !open {
                    r.in_title = false;
                }
                if !r.hidden.is_empty() {
                    if !open && r.hidden == name {
                        r.hidden.clear();
                    }
                } else if open
                    && matches!(
                        name,
                        "head"
                            | "script"
                            | "style"
                            | "template"
                            | "noscript"
                            | "svg"
                            | "iframe"
                            | "title"
                    )
                {
                    r.hidden = name.into();
                } else if name == "a" && r.links.len() < 300 {
                    if open {
                        r.anchor = None;
                        if !(r.crawl
                            && t.attrs.iter().any(|a| {
                                &*a.name.local == "rel"
                                    && a.value
                                        .split_ascii_whitespace()
                                        .any(|v| v.eq_ignore_ascii_case("nofollow"))
                            }))
                            && let Some(a) = t.attrs.iter().find(|a| &*a.name.local == "href")
                            && a.value.len() < 4096
                        {
                            r.anchor = Some((a.value.to_string(), r.buffer.len()));
                        }
                    } else if let Some((href, start)) = r.anchor.take() {
                        let label = r
                            .buffer
                            .get(start..)
                            .unwrap_or("")
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ")
                            .chars()
                            .take(240)
                            .collect();
                        r.links.push((href, label));
                    }
                } else if matches!(
                    name,
                    "p" | "div"
                        | "pre"
                        | "br"
                        | "hr"
                        | "header"
                        | "footer"
                        | "section"
                        | "main"
                        | "nav"
                        | "article"
                        | "h1"
                        | "h2"
                        | "h3"
                        | "h4"
                        | "li"
                        | "blockquote"
                        | "tr"
                        | "button"
                ) {
                    r.flush();
                    if open && name == "hr" {
                        r.blocks.push(("hr".into(), String::new()));
                    }
                    if name != "br" {
                        r.tag = if open { name.into() } else { String::new() };
                    }
                } else if name == "td" || name == "th" {
                    r.buffer.push(' ');
                } else if open
                    && name == "img"
                    && let Some(a) = t.attrs.iter().find(|a| &*a.name.local == "alt")
                {
                    r.buffer.push_str(&a.value);
                }
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }
}
pub fn blocks(html: &str) -> Vec<(String, String)> {
    parse(html).0
}
type Items = Vec<(String, String)>;
pub fn parse(html: &str) -> (Items, Items) {
    let (blocks, links, _) = with_title(html);
    (blocks, links)
}
pub fn with_title(html: &str) -> (Items, Items, String) {
    read(html, false)
}
pub fn read(html: &str, crawl: bool) -> (Items, Items, String) {
    let (blocks, links, title, _) = extract(html, crawl);
    (blocks, links, title)
}
pub fn extract(html: &str, crawl: bool) -> (Items, Items, String, serde_json::Value) {
    let input = BufferQueue::default();
    input.push_back(html.into());
    let parser = Tokenizer::new(Sink::default(), Default::default());
    parser.sink.0.borrow_mut().crawl = crawl;
    let _ = parser.feed(&input);
    parser.end();
    let mut reader = parser.sink.0.borrow_mut();
    reader.flush();
    (
        std::mem::take(&mut reader.blocks),
        std::mem::take(&mut reader.links),
        reader
            .title
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(if crawl { 300 } else { 180 })
            .collect(),
        serde_json::Value::Object(std::mem::take(&mut reader.metadata)),
    )
}
