use crate::{Desktop, capabilities::Grants, services, store::Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::Url;

const MODES: &[&str] = &["Web", "All"];
const PERIODS: &[&str] = &[
    "Any time",
    "Past hour",
    "Past day",
    "Past week",
    "Past month",
    "Past year",
];
const SAFE: &[&str] = &["Google default", "Filter", "Off"];

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
#[serde(default)]
pub struct Options {
    template: String,
    language: String,
    region: String,
    mode: String,
    period: String,
    safe: String,
    pub limit: usize,
    title: usize,
    snippet: usize,
    pub(crate) seconds: u64,
    pub minutes: u64,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            template: "{query}".into(),
            language: "en".into(),
            region: String::new(),
            mode: MODES[0].into(),
            period: PERIODS[0].into(),
            safe: SAFE[0].into(),
            limit: 15,
            title: 240,
            snippet: 480,
            seconds: 30,
            minutes: 5,
        }
    }
}
impl Options {
    pub fn saved(ext: &crate::capabilities::Extensions) -> Self {
        ext.google.clone().unwrap_or_else(|| Self {
            limit: ext.search_limit.unwrap_or(15).clamp(1, 50),
            ..Self::default()
        })
    }
    fn check(&self) -> Result<()> {
        if self.template.chars().count() > 500
            || self.template.chars().any(char::is_control)
            || self.template.matches("{query}").count() != 1
        {
            return Err("Include {query} once in the query template.".into());
        }
        let (language, sub) = self
            .language
            .split_once('-')
            .map_or((self.language.as_str(), None), |(l, s)| (l, Some(s)));
        let letters = |s: &str| s.bytes().all(|c| c.is_ascii_alphabetic());
        if !letters(language)
            || !(2..=3).contains(&language.len())
            || sub.is_some_and(|s| !(2..=4).contains(&s.len()) || !letters(s))
        {
            return Err("Enter a language code.".into());
        }
        if !self.region.is_empty() && (self.region.len() != 2 || !letters(&self.region)) {
            return Err("Enter a two-letter country code.".into());
        }
        if !MODES.contains(&self.mode.as_str())
            || !PERIODS.contains(&self.period.as_str())
            || !SAFE.contains(&self.safe.as_str())
        {
            return Err("Choose a valid search filter.".into());
        }
        if !(1..=50).contains(&self.limit)
            || !(1..=1000).contains(&self.title)
            || self.snippet > 4000
        {
            return Err("Use 1 to 50 results, 1 to 1,000 title characters and 0 to 4,000 snippet characters.".into());
        }
        if !(1..=300).contains(&self.seconds) || !(1..=60).contains(&self.minutes) {
            return Err("Use 1 to 300 seconds and 1 to 60 minutes.".into());
        }
        Ok(())
    }
    fn address(&self, a: &Value) -> Result<(Url, usize)> {
        self.check()?;
        if a.as_object().is_none_or(|o| {
            o.keys()
                .any(|k| !matches!(k.as_str(), "tool" | "query" | "offset"))
        }) {
            return Err("Supply search terms and an optional offset.".into());
        }
        let query = a["query"]
            .as_str()
            .map(str::trim)
            .filter(|q| !q.is_empty() && q.len() <= 512 && !q.chars().any(char::is_control))
            .ok_or("Check search terms.")?;
        let offset = match a.get("offset") {
            None => 0,
            Some(v) => v
                .as_u64()
                .filter(|n| *n <= 100)
                .ok_or("Invalid search offset.")? as usize,
        };
        let mut url = Url::parse("https://www.google.com/search").unwrap();
        {
            let mut params = url.query_pairs_mut();
            params
                .append_pair("q", &self.template.replace("{query}", query))
                .append_pair("hl", &self.language)
                .append_pair("num", &self.limit.to_string())
                .append_pair("start", &offset.to_string());
            if self.mode == "Web" {
                params.append_pair("udm", "14");
            }
            if !self.region.is_empty() {
                params.append_pair("gl", &self.region);
            }
            if self.safe != SAFE[0] {
                params.append_pair(
                    "safe",
                    if self.safe == "Filter" {
                        "active"
                    } else {
                        "off"
                    },
                );
            }
            let n = PERIODS.iter().position(|s| *s == self.period).unwrap();
            if n > 0 {
                params.append_pair("tbs", ["", "qdr:h", "qdr:d", "qdr:w", "qdr:m", "qdr:y"][n]);
            }
        }
        Ok((url, offset))
    }
}
pub fn search(g: &Grants, a: &Value, allow_help: bool) -> Result<Value> {
    let (u, offset) = g.google.address(a)?;
    g.search_health
        .request(None, || fetch_results(g, u, offset, allow_help))
}
fn fetch_results(g: &Grants, u: Url, offset: usize, allow_help: bool) -> Result<Value> {
    let (status, bytes) =
        services::download_timeout(u.as_str(), 1_048_576, "Koala/1.0", g.google.seconds)?;
    let html = String::from_utf8_lossy(&bytes);
    let challenge = || {
        if allow_help {
            g.google_help.replace(Some(u.to_string()));
            format!(
                "Google requires verification. Request manual Research Browser assistance for this URL only: {u}"
            )
        } else {
            "Google requires verification.".to_owned()
        }
    };
    if status == 429 {
        return Err(format!("HTTP 429. {}", challenge()));
    }
    if status != 200 {
        return Err("Google did not return search results.".into());
    }
    let page = crate::platform::render_report(&html, Some(1180))?;
    let text = page["text"].as_str().unwrap_or_default().to_lowercase();
    if page["gated"] == true
        || [
            "unusual traffic",
            "before you continue to google",
            "not a robot",
        ]
        .iter()
        .any(|s| text.contains(s))
    {
        return Err(challenge());
    }
    let items = results(&g.google, &u, &page);
    if items.is_empty()
        && !text.contains("did not match any documents")
        && !text.contains("no results found for")
    {
        return Err("Google did not return readable results.".into());
    }
    g.search_matches(&items);
    let next = offset + items.len();
    Ok(json!({"results":items,"next":(items.len()==g.google.limit&&next<=100).then_some(next)}))
}
fn results(o: &Options, base: &Url, page: &Value) -> Vec<Value> {
    let mut seen = std::collections::HashSet::new();
    page["results"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| {
            let mut u = base.join(v["href"].as_str()?).ok()?;
            if u.origin() == base.origin() && u.path() == "/url" {
                u = u
                    .query_pairs()
                    .find(|(k, _)| k == "q" || k == "url")
                    .and_then(|(_, value)| Url::parse(&value).ok())?;
            }
            u.set_fragment(None);
            if u.host_str()
                .is_some_and(|h| h == "google.com" || h.ends_with(".google.com"))
                || u.as_str().len() > 4096
                || services::public_url(u.as_str()).is_err()
            {
                return None;
            }
            let title = v["title"]
                .as_str()?
                .trim()
                .chars()
                .take(o.title)
                .collect::<String>();
            if title.is_empty() || !seen.insert(u.to_string()) {
                return None;
            }
            let mut row = json!({"title":title,"url":u.as_str()});
            if o.snippet > 0 {
                row["description"] = json!(
                    v["description"]
                        .as_str()
                        .unwrap_or_default()
                        .chars()
                        .take(o.snippet)
                        .collect::<String>()
                );
            }
            Some(row)
        })
        .take(o.limit)
        .collect()
}

use crate::px;
use crate::widgets::{bold, col, row};
use gpui::{Context, Div, div, prelude::*};
impl Desktop {
    pub fn google_options(&mut self, v: Options) {
        for (key, value) in [
            ("google_query", v.template),
            ("google_language", v.language),
            ("google_region", v.region),
            ("google_mode", v.mode),
            ("google_period", v.period),
            ("google_safe", v.safe),
            ("limit", v.limit.to_string()),
            ("google_title", v.title.to_string()),
            ("google_snippet", v.snippet.to_string()),
            ("google_seconds", v.seconds.to_string()),
            ("google_help", v.minutes.to_string()),
        ] {
            self.put(key, value);
        }
    }
    pub fn read_google(&self) -> Result<Options> {
        let number = |key| {
            self.get(key)
                .trim()
                .parse::<usize>()
                .map_err(|_| "Use whole numbers for the search limits.")
        };
        let s = |key| self.get(key).trim().to_string();
        let o = Options {
            template: s("google_query"),
            language: s("google_language"),
            region: s("google_region").to_ascii_uppercase(),
            mode: s("google_mode"),
            period: s("google_period"),
            safe: s("google_safe"),
            limit: number("limit")?,
            title: number("google_title")?,
            snippet: number("google_snippet")?,
            seconds: number("google_seconds")? as u64,
            minutes: number("google_help")? as u64,
        };
        o.check()?;
        Ok(o)
    }
    pub fn google_form(&self, narrow: bool, cx: &mut Context<Self>) -> Div {
        let section = |title: &'static str| {
            col().flex_none().mt(px(20.)).gap(px(4.)).child(
                row()
                    .h(px(16.))
                    .mb(px(4.))
                    .gap(px(8.))
                    .child(bold(title).text_size(px(13.)))
                    .child(div().h(px(1.)).flex_1().bg(self.line())),
            )
        };
        let pair = |a: Div, b: Div| {
            if narrow {
                col().flex_none().gap(px(4.)).child(a).child(b)
            } else {
                row()
                    .items_end()
                    .gap(px(16.))
                    .child(col().min_w_0().flex_1().child(a))
                    .child(col().min_w_0().flex_1().child(b))
            }
        };
        let expanded = self.yes("tool_availability");
        col()
            .line_height(px(16.))
            .flex_none()
            .child(self.field("name", "Tool name", 44., cx))
            .child(self.field("summary", "Seven-word summary", 44., cx))
            .child(self.field(
                "tool_description",
                "Instructions for the model",
                if self.panel.mobile { 103. } else { 93. },
                cx,
            ))
            .child(
                row()
                    .mt(px(11.))
                    .h(px(15.))
                    .gap(px(4.))
                    .text_color(self.muted())
                    .child(
                        self.hit(
                            "Tool ID and availability",
                            crate::Cmd::Toggle("tool_availability".into()),
                            cx,
                        )
                        .when(!self.panel.behind_dialog, |d| d.aria_expanded(expanded))
                        .text_size(px(12.))
                        .child("Tool ID")
                        .when(expanded, |d| {
                            d.child(self.mark(crate::widgets::Mark::Down, 12.))
                        })
                        .tooltip(|_, cx| {
                            cx.new(|_| crate::screens::InfoTip("Tool availability".into()))
                                .into()
                        }),
                    )
                    .child(
                        self.hit(
                            "Copy tool ID",
                            crate::Cmd::Copy(self.data.tool_id("search").into()),
                            cx,
                        )
                        .child(self.data.tool_id("search"))
                        .font_family("Menlo")
                        .text_size(px(12.)),
                    ),
            )
            .when(expanded, |d| {
                d.child(
                    self.check("enabled", "Enabled", self.yes("enabled"), cx)
                        .mt(px(8.)),
                )
            })
            .child(
                section("Search")
                    .child(
                        self.field("google_query", "Query template", 44., cx)
                            .mb(px(16.)),
                    )
                    .child(pair(
                        self.dropdown("google_mode", "Results page", MODES, cx),
                        self.dropdown("google_period", "Time range", PERIODS, cx),
                    ))
                    .child(pair(
                        self.field("google_language", "Interface language code", 44., cx),
                        col()
                            .flex_none()
                            .gap(px(8.))
                            .child(bold("Country code (optional)").text_size(px(13.)))
                            .child(self.input(
                                "google_region",
                                "Country code (optional)",
                                "US",
                                44.,
                                cx,
                            )),
                    ))
                    .child(pair(
                        self.dropdown("google_safe", "SafeSearch", SAFE, cx),
                        col(),
                    )),
            )
            .child(
                section("Results and limits")
                    .child(pair(
                        self.field("limit", "Maximum results", 44., cx),
                        self.field("google_seconds", "Timeout (seconds)", 44., cx),
                    ))
                    .child(pair(
                        self.field("google_title", "Title character limit", 44., cx),
                        self.field(
                            "google_help",
                            "Browser verification timeout (minutes)",
                            44.,
                            cx,
                        ),
                    ))
                    .child(pair(
                        self.field("google_snippet", "Snippet character limit", 44., cx),
                        col(),
                    ))
                    .mb(px(18.)),
            )
    }
}

#[test]
fn saved_filters_are_not_controlled_by_the_model() {
    let mut ext: crate::capabilities::Extensions =
        serde_json::from_value(json!({"search_limit":6})).unwrap();
    let mut settings = Options::saved(&ext);
    assert_eq!(settings.limit, 6);
    settings.template = "site:example.org {query}".into();
    settings.region = "CA".into();
    settings.language = "fr-CA".into();
    settings.period = "Past week".into();
    settings.safe = "Filter".into();
    ext.google = Some(settings.clone());
    let stored: crate::capabilities::Extensions = serde_json::from_value(json!(ext)).unwrap();
    assert_eq!(Options::saved(&stored), settings);
    let action = json!({"tool":"search","query":"R&D &safe=off","offset":6});
    let (u, n) = settings.address(&action).unwrap();
    assert_eq!(n, 6);
    let params = u
        .query_pairs()
        .collect::<std::collections::BTreeMap<_, _>>();
    for (key, s) in [
        ("q", "site:example.org R&D &safe=off"),
        ("safe", "active"),
        ("tbs", "qdr:w"),
        ("start", "6"),
        ("num", "6"),
        ("udm", "14"),
        ("gl", "CA"),
        ("hl", "fr-CA"),
    ] {
        assert_eq!(params[key], s);
    }
    assert!(
        settings
            .address(&json!({"tool":"search","query":"x","safe":"off"}))
            .is_err()
    );
    settings.template = "{query}{query}".into();
    assert!(settings.check().is_err());
    settings.template = "{query}".into();
    settings.minutes = 0;
    assert!(settings.check().is_err());
}
#[cfg(target_os = "macos")]
#[test]
#[ignore = "Run with offline WebKit worker"]
fn extract_results() {
    let html = r#"<main><div><a href="/url?q=https%3A%2F%2Fexample.org%2Fa"><h3>Guide &amp; examples</h3></a><span data-sncf>Résumé sample</span></div><div><a href="https://example.org/a#part"><h3>Duplicate</h3></a></div><div><a href="https://example.org/b"><h3>Other</h3></a></div><a href="file:///ignored"><h3>Invalid</h3></a></main>"#;
    let page = crate::platform::render_report(html, Some(1180)).unwrap();
    let mut o = Options {
        title: 7,
        snippet: 6,
        ..Default::default()
    };
    let base = Url::parse("https://www.google.com/search").unwrap();
    let items = results(&o, &base, &page);
    assert_eq!(items.len(), 2);
    assert_eq!(
        items[0],
        json!({"title":"Guide &","description":"Résumé","url":"https://example.org/a"})
    );
    assert_eq!(items[1]["description"], "");
    o.snippet = 0;
    assert!(results(&o, &base, &page)[0].get("description").is_none());
}
