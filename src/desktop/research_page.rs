//! Read only the format supplied by the site. In particular neither text
//! files nor JSON strings are HTML link discovery surfaces.
use super::{research_search, services};
use crate::store::Result;
use serde_json::{Value, json};
use url::Url;
pub(super) struct Page {
    pub url: Url,
    pub text: String,
    pub links: Vec<String>,
    pub title: String,
    pub metadata: Value,
}
fn xml(base: &Url, body: &str) -> Result<(String, Vec<String>, String)> {
    let doc = roxmltree::Document::parse_with_options(
        body,
        roxmltree::ParsingOptions {
            nodes_limit: 100000,
            ..Default::default()
        },
    )
    .map_err(|_| "Invalid XML source.")?;
    let root = doc.root_element();
    if !matches!(
        root.tag_name().name(),
        "rss" | "feed" | "urlset" | "sitemapindex"
    ) {
        return Err("Expected RSS, Atom or a sitemap.".into());
    }
    let mut out = vec![];
    let mut title = String::new();
    let mut text = String::new();
    for node in root.descendants() {
        if node.is_text()
            && let Some(chunk) = node.text()
        {
            let s = chunk.trim();
            if !s.is_empty() {
                if !text.is_empty() {
                    text.push(' ')
                }
                text.push_str(s);
            }
        }
        if !node.is_element() {
            continue;
        }
        let tag = node.tag_name().name();
        if tag == "title" && title.is_empty() {
            title = node
                .text()
                .unwrap_or_default()
                .trim()
                .chars()
                .take(300)
                .collect();
        }
        if out.len() >= 5000
            || !(tag == "loc"
                || tag == "link" && node.attribute("rel").is_none_or(|v| v == "alternate"))
        {
            continue;
        }
        if let Some(href) = node
            .attribute("href")
            .or_else(|| node.text())
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 4096)
            && let Ok(mut url) = base.join(href)
        {
            url.set_fragment(None);
            out.push(url.to_string());
        }
    }
    Ok((text, out, title))
}
pub(super) fn read(base: Url, mime: &str, body: &str, extended: bool) -> Result<Page> {
    let mut metadata = json!({});
    let (text, mut links, mut title) = match mime {
        "text/html" | "application/xhtml+xml" => {
            let (blocks, items, title, meta) = crate::document::extract(body, true);
            metadata = meta;
            let text = blocks
                .into_iter()
                .map(|(_, t)| t)
                .collect::<Vec<_>>()
                .join("\n");
            let (_, items) = services::parsed_links(&base, vec![], items, false, 300);
            let links = items
                .iter()
                .filter_map(|v| v["url"].as_str().map(str::to_owned))
                .collect();
            (text, links, title)
        }
        "text/plain" => (body.to_owned(), vec![], String::new()),
        "application/json" if extended => {
            let data = serde_json::from_str::<Value>(body).map_err(|_| "Invalid JSON source.")?;
            let text = serde_json::to_string_pretty(&data).map_err(|_| "Invalid JSON source.")?;
            (
                text,
                vec![],
                format!("{}{}", base.host_str().unwrap_or_default(), base.path()),
            )
        }
        "application/rss+xml" | "application/atom+xml" | "application/xml" | "text/xml"
            if extended =>
        {
            xml(&base, body)?
        }
        _ => return Err("Expected HTML, plain text, RSS, Atom, a sitemap or JSON.".into()),
    };
    if text.trim().is_empty() {
        return Err("No readable source text.".into());
    }
    let lower = text.to_lowercase();
    if research_search::challenge(&title, &text)
        || [
            "verify you are human",
            "enable javascript and cookies to continue",
            "checking your browser before accessing",
            "access denied",
        ]
        .iter()
        .any(|k| lower.contains(k))
        || body.contains("cf-chl-")
    {
        return Err("Source requires access verification.".into());
    }
    links.retain(|s| {
        s.len() <= 4096 && services::public_url(s).is_ok_and(|u| u.origin() == base.origin())
    });
    let cap = if extended { 200_000 } else { 64_000 };
    let mut content = text.chars();
    let text = content.by_ref().take(cap).collect();
    metadata["contentType"] = json!(mime);
    metadata["truncated"] = json!(content.next().is_some());
    if title.is_empty() {
        title = base.host_str().unwrap_or_default().into()
    }
    Ok(Page {
        url: base,
        text,
        links,
        title: title.chars().take(300).collect(),
        metadata,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plain_text_and_api_values_are_not_links() {
        let input = r#"<a href="/page">keep &amp; this</a>"#;
        let base = Url::parse("https://example.org/data").unwrap();
        let plain = read(base.clone(), "text/plain", input, true).unwrap();
        assert!(plain.links.is_empty());
        assert_eq!(plain.text, input);
        let api = read(
            base.clone(),
            "application/json",
            &json!({"body":input,"next":"/next"}).to_string(),
            true,
        )
        .unwrap();
        assert!(api.links.is_empty());
        assert_eq!(api.title, "example.org/data");
        assert!(read(base.clone(), "application/json", input, true).is_err());
        assert!(read(base.clone(), "application/pdf", "%PDF", true).is_err());
        let text = "λ".repeat(200_001);
        let long = read(base, "text/plain", &text, true).unwrap();
        assert_eq!(long.text.chars().count(), 200000);
        assert_eq!(long.metadata["truncated"], true);
    }
    #[test]
    fn feeds_and_sitemaps_use_same_origin_alternate_links() {
        let base = Url::parse("https://example.org/data").unwrap();
        for body in [
            r#"<feed xmlns="http://www.w3.org/2005/Atom"><title>Journal</title><link rel="alternate" href="/a"/><link href="/next" rel="next"/><link href="https://other.org/"/></feed>"#,
            r#"<rss><channel><title>Journal</title><link>/a</link></channel></rss>"#,
        ] {
            let page = read(base.clone(), "application/xml", body, true).unwrap();
            assert_eq!(page.title, "Journal");
            assert_eq!(page.links, ["https://example.org/a"]);
            assert!(page.text.contains("Journal"));
        }
        let sitemap = read(
            base.clone(),
            "text/xml",
            "<sitemapindex><sitemap><loc>/a?b=1&amp;c=2</loc></sitemap></sitemapindex>",
            true,
        )
        .unwrap();
        assert_eq!(sitemap.links, ["https://example.org/a?b=1&c=2"]);
        assert!(read(base.clone(), "text/xml", "<foo><link>/a</link></foo>", true).is_err());
        assert!(
            read(
                base,
                "text/xml",
                "<!DOCTYPE feed [<!ENTITY note 'x'>]><feed>&note;</feed>",
                true
            )
            .is_err()
        );
    }
}
