//! Read Sources compares the first article, then main, then body. Keep one
//! text buffer and record byte ranges so nested tags cannot multiply the input.
use crate::store::Result;
use html5ever::tokenizer::{
    BufferQueue, StartTag, Token, TokenSink, TokenSinkResult, Tokenizer, states::RawKind,
};
use std::cell::RefCell;
#[derive(Default)]
struct Region {
    start: Option<usize>,
    end: Option<usize>,
    depth: usize,
}
impl Region {
    fn boundary(&mut self, open: bool, at: usize) {
        if self.end.is_some() {
            return;
        }
        if open {
            self.start.get_or_insert(at);
            self.depth += 1;
        } else if self.depth > 0 {
            self.depth -= 1;
            if self.depth == 0 {
                self.end = Some(at)
            }
        }
    }
    fn slice<'a>(&self, text: &'a str) -> Option<&'a str> {
        text.get(self.start?..self.end.unwrap_or(text.len()))
    }
}
#[derive(Default)]
struct Article {
    text: String,
    title: String,
    in_title: bool,
    hidden: Option<(String, usize)>,
    article: Region,
    main: Region,
    body: Region,
}
#[derive(Default)]
struct Sink(RefCell<Article>);
impl TokenSink for Sink {
    type Handle = ();
    fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
        use TokenSinkResult::{Continue, RawData};
        let mut doc = self.0.borrow_mut();
        match token {
            Token::CharacterTokens(text) if doc.in_title => {
                if doc.title.len() < 4096 {
                    doc.title.extend(text.chars().take(4096))
                }
            }
            Token::CharacterTokens(text) if doc.hidden.is_none() => doc.text.push_str(&text),
            Token::TagToken(tag) => {
                let name = tag.name.as_ref();
                let open = tag.kind == StartTag;
                let mode = match (open, name) {
                    (true, "script") => RawData(RawKind::ScriptData),
                    (true, "style" | "iframe" | "noscript") => RawData(RawKind::Rawtext),
                    (true, "title" | "textarea") => RawData(RawKind::Rcdata),
                    _ => Continue,
                };
                if name == "title" && doc.hidden.as_ref().is_none_or(|(k, _)| k == "head") {
                    doc.in_title = open && doc.title.is_empty();
                    return mode;
                }
                if let Some((hidden, depth)) = &mut doc.hidden {
                    if hidden == name {
                        if open {
                            *depth += 1
                        } else if *depth > 1 {
                            *depth -= 1
                        } else {
                            doc.hidden = None;
                            doc.text.push(' ');
                        }
                    } else if hidden == "head" && open && name == "body" {
                        // An explicit </head> is optional in HTML.
                        doc.hidden = None;
                    } else {
                        return mode;
                    }
                    if doc.hidden.is_some() {
                        return mode;
                    }
                }
                if open
                    && matches!(
                        name,
                        "head"
                            | "header"
                            | "footer"
                            | "nav"
                            | "svg"
                            | "script"
                            | "style"
                            | "iframe"
                            | "template"
                            | "noscript"
                            | "textarea"
                    )
                {
                    doc.hidden = Some((name.into(), 1));
                    return mode;
                }
                let at = doc.text.len();
                match name {
                    "body" => doc.body.boundary(open, at),
                    "main" => doc.main.boundary(open, at),
                    "article" => doc.article.boundary(open, at),
                    "p" | "br" | "hr" | "li" | "td" | "th" | "tr" | "section" | "div" | "h1"
                    | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote" | "pre" | "dt" | "dd" => {}
                    _ => return mode,
                }
                doc.text.push(' ');
                return mode;
            }
            _ => {}
        }
        Continue
    }
}
pub(super) fn parse(html: &str) -> Result<(String, String)> {
    let queue = BufferQueue::default();
    queue.push_back(html.into());
    let parser = Tokenizer::new(Sink::default(), Default::default());
    let _ = parser.feed(&queue);
    parser.end();
    let doc = parser.sink.0.borrow();
    let selected = doc
        .article
        .slice(&doc.text)
        .or_else(|| doc.main.slice(&doc.text))
        .or_else(|| doc.body.slice(&doc.text))
        .unwrap_or(&doc.text);
    let text = selected.split_whitespace().collect::<Vec<_>>().join(" ");
    let title = doc
        .title
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(300)
        .collect::<String>();
    if text.is_empty()
        || crate::crawler::challenge(&title, &text)
        || ["access denied", "just a moment", "verify you are human"]
            .iter()
            .any(|s| {
                text.get(..s.len())
                    .is_some_and(|head| head.eq_ignore_ascii_case(s))
            })
    {
        return Err("The publisher did not return the article.".into());
    }
    Ok((title, text))
}
#[test]
fn prefer_article_and_ignore_page_chrome_and_script_markup() {
    let html = r#"<html><head><script>const x = '<title>Wrong</title><article>Wrong</article>'</script>
 <title>Ports &amp; Rail</title></head><body><nav><nav>Boat</nav>North</nav>
 <main>Other content<article><header>Menu</header><p>Rai<em>l</em> link</p>
 <article>Old route</article><footer>Related links</footer>West</article><article>Another report</article></main></body></html>"#;
    assert_eq!(
        parse(html).unwrap(),
        ("Ports & Rail".into(), "Rail link Old route West".into())
    );
    assert_eq!(
        parse("<html><head><title>A</title><body>Other<main>One<br>Two</main>More")
            .unwrap()
            .1,
        "One Two"
    );
    assert_eq!(
        parse("<body>Body<header>Menu</header>text</body>")
            .unwrap()
            .1,
        "Body text"
    );
    assert!(parse("<html><nav>News</nav><main>Sign in to continue</main></html>").is_err());
    assert!(parse("<html><head><title>Just a moment...</title></head><body>Wait</body>").is_err());
    assert!(parse("<html><body><script>document.write('hello')</script></body></html>").is_err());
}
