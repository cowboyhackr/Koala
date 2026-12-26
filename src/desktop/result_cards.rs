//! Read static search results without executing page scripts. A result's
//! description must come from the same card, never from an adjacent link.
use html5ever::tokenizer::{BufferQueue, StartTag, Token, TokenSink, TokenSinkResult, Tokenizer};
use serde_json::{Value, json};
use std::{cell::RefCell, collections::HashSet};
use url::Url;

#[derive(Default)]
struct Link {
    href: String,
    text: String,
    heading: String,
    card: Option<usize>,
    result: bool,
}
#[derive(Default, Clone, Copy)]
struct State {
    hidden: bool,
    main: bool,
    heading: bool,
    title_link: bool,
    snippet: bool,
    card: Option<usize>,
    anchor: Option<usize>,
}
#[derive(Default)]
struct Results {
    stack: Vec<(String, State)>,
    links: Vec<Link>,
    descriptions: Vec<String>,
    overflow: bool,
}
fn push_text(out: &mut String, text: &str) {
    if out.len() < 2048 {
        out.extend(text.chars().take(512));
    }
}
fn clean(text: &str, n: usize) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(n)
        .collect()
}
#[derive(Default)]
struct Sink(RefCell<Results>);
impl TokenSink for Sink {
    type Handle = ();
    fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
        let r = &mut *self.0.borrow_mut();
        if r.overflow {
            return TokenSinkResult::Continue;
        }
        let mut state = r.stack.last().map(|x| x.1).unwrap_or_default();
        match token {
            Token::TagToken(t) => {
                let tag = t.name.as_ref();
                if t.kind != StartTag {
                    if let Some(n) = r.stack.iter().rposition(|(name, _)| name == tag) {
                        r.stack.truncate(n);
                    }
                    return TokenSinkResult::Continue;
                }
                if matches!(
                    tag,
                    "area"
                        | "base"
                        | "br"
                        | "col"
                        | "embed"
                        | "hr"
                        | "img"
                        | "input"
                        | "link"
                        | "meta"
                        | "param"
                        | "source"
                        | "track"
                        | "wbr"
                ) {
                    return TokenSinkResult::Continue;
                }
                if r.stack.len() >= 128 || r.links.len() >= 1000 || r.descriptions.len() >= 1000 {
                    r.overflow = true;
                    return TokenSinkResult::Continue;
                }
                let attr = |name: &str| {
                    t.attrs
                        .iter()
                        .find(|a| &*a.name.local == name)
                        .map(|a| &*a.value)
                };
                let has = |classes: &[&str]| {
                    attr("class")
                        .unwrap_or("")
                        .split_ascii_whitespace()
                        .any(|s| classes.contains(&s))
                };
                state.hidden |= matches!(
                    tag,
                    "head"
                        | "script"
                        | "style"
                        | "template"
                        | "noscript"
                        | "iframe"
                        | "title"
                        | "textarea"
                        | "svg"
                        | "nav"
                        | "footer"
                        | "select"
                ) || attr("hidden").is_some()
                    || attr("aria-hidden") == Some("true")
                    || attr("role") == Some("navigation")
                    || attr("data-type") == Some("ad")
                    || has(&["result--ad", "b_ad", "sponsored"])
                    || attr("rel").is_some_and(|v| {
                        v.split_ascii_whitespace()
                            .any(|s| s.eq_ignore_ascii_case("sponsored"))
                    });
                if !state.hidden {
                    state.main |= tag == "main" || attr("role") == Some("main");
                    if tag == "article"
                        || has(&[
                            "result",
                            "result-content",
                            "snippet",
                            "b_algo",
                            "mw-search-result",
                            "search-result",
                        ])
                    {
                        state.card = Some(r.descriptions.len());
                        r.descriptions.push(String::new());
                        state.snippet = false;
                    }
                    state.heading |= matches!(tag, "h2" | "h3") || has(&["title"]);
                    state.title_link |= has(&["snippet-title", "mw-search-result-heading"]);
                    state.snippet |= tag == "p"
                        || has(&[
                            "result__snippet",
                            "snippet-description",
                            "content",
                            "b_caption",
                            "searchresult",
                        ]);
                    if tag == "a" {
                        state.anchor = attr("href")
                            .filter(|s| !s.is_empty() && !s.starts_with('#') && s.len() <= 8192)
                            .map(|href| {
                                let index = r.links.len();
                                r.links.push(Link {
                                    href: href.to_owned(),
                                    card: state.card,
                                    result: state.heading
                                        || state.title_link
                                        || has(&[
                                            "result__a",
                                            "result-link",
                                            "snippet-title",
                                            "l1",
                                        ])
                                        || attr("data-testid") == Some("result-title-a")
                                        || state.main && state.card.is_some() && !state.snippet,
                                    ..Default::default()
                                });
                                index
                            });
                    }
                }
                r.stack.push((tag.to_string(), state));
                use html5ever::tokenizer::states::RawKind;
                match tag {
                    "script" => return TokenSinkResult::RawData(RawKind::ScriptData),
                    "style" | "iframe" | "noscript" => {
                        return TokenSinkResult::RawData(RawKind::Rawtext);
                    }
                    "textarea" | "title" => return TokenSinkResult::RawData(RawKind::Rcdata),
                    _ => {}
                }
            }
            Token::CharacterTokens(text) if !state.hidden => {
                if let Some(n) = state.anchor {
                    let link = &mut r.links[n];
                    push_text(&mut link.text, &text);
                    if state.heading {
                        link.result = true;
                        push_text(&mut link.heading, &text);
                    }
                }
                if state.snippet
                    && let Some(n) = state.card
                    && state.anchor.is_none_or(|i| !r.links[i].result)
                {
                    push_text(&mut r.descriptions[n], &text);
                }
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }
}
pub fn extract(base: &Url, html: &str, limit: usize) -> Vec<Value> {
    let input = BufferQueue::default();
    input.push_back(html.into());
    let parser = Tokenizer::new(Sink::default(), Default::default());
    let _ = parser.feed(&input);
    parser.end();
    let data = parser.sink.0.borrow();
    let structured = data.links.iter().any(|l| l.result);
    let mut seen = HashSet::new();
    data.links
        .iter()
        .filter(|l| !structured || l.result)
        .filter_map(|link| {
            let mut title = clean(&link.heading, 240);
            if title.is_empty() {
                title = clean(&link.text, 240);
            }
            if title.is_empty() {
                return None;
            }
            let url = crate::services::result_url(base, &link.href, true)?;
            if !seen.insert(url.to_string()) {
                return None;
            }
            let mut entry = json!({"title":title,"url":url.as_str()});
            if let Some(i) = link.card {
                let description = clean(&data.descriptions[i], 320);
                if !description.is_empty() {
                    entry["description"] = json!(description);
                }
            }
            Some(entry)
        })
        .take(limit)
        .collect()
}
