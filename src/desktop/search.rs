use super::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use services::public_url;
use std::collections::HashSet;
use url::Url;

#[derive(Clone, Serialize, Deserialize)]
pub struct Engine {
    pub name: String,
    pub url: String,
}
pub fn defaults() -> Vec<Engine> {
    [
        ("DuckDuckGo","https://html.duckduckgo.com/html/?q={query}"),
        ("Brave","https://search.brave.com/search?q={query}"),
        ("Chronicling America",archives::PAPERS),
        ("Open Archives","https://api.openarchieven.nl/1.1/records/search.json?lang=en&number_show=15&name={query}"),
        ("Wikidata","https://www.wikidata.org/w/api.php?action=wbsearchentities&language=en&format=json&limit=15&search={query}"),
        ("1950 Census",archives::CENSUS),
    ].into_iter().map(|(name,url)|Engine{name:name.into(),url:url.into()}).collect()
}
impl Engine {
    fn address(&self, query: &str) -> Result<Url> {
        let template = public_url(&self.url)?;
        if self.url.len() > 2048
            || self.url.matches("{query}").count() != 1
            || !template
                .query_pairs()
                .any(|(_, value)| value.contains("{query}"))
        {
            return Err("Include {query} once in a search parameter.".into());
        }
        let escaped = url::form_urlencoded::byte_serialize(query.as_bytes()).collect::<String>();
        public_url(&self.url.replace("{query}", &escaped))
    }
}
pub fn validate(list: &[Engine]) -> Result<()> {
    let mut names = HashSet::new();
    for e in list {
        if e.name.trim().is_empty()
            || e.name.chars().any(char::is_control)
            || e.name.len() > 80
            || !names.insert(e.name.to_lowercase())
        {
            return Err("Enter a separate name for each engine.".into());
        }
        e.address("test")?;
    }
    Ok(())
}
fn records(url: &Url, body: &str, limit: usize) -> Result<Vec<Value>> {
    let host = url.host_str().unwrap_or_default();
    let archives = host == "api.openarchieven.nl";
    let wiki = host == "www.wikidata.org" && url.path() == "/w/api.php";
    if !archives && !wiki {
        let (text, links) = services::links(url, body, true, limit);
        if links.is_empty()
            && [
                "captcha",
                "verify you are human",
                "unusual traffic",
                "anomaly-modal",
            ]
            .iter()
            .any(|word| text.to_lowercase().contains(word) || body.contains(word))
        {
            return Err("The search provider requires verification.".into());
        }
        return Ok(links);
    }
    let data: Value = serde_json::from_str(body).map_err(|_| "Invalid provider response.")?;
    if archives && data["response"]["number_found"] == 0 {
        return Ok(Vec::new());
    }
    let rows = if archives {
        &data["response"]["docs"]
    } else {
        &data["search"]
    };
    let mut seen = HashSet::new();
    let mut results = Vec::new();
    for item in rows.as_array().ok_or("No readable provider records.")? {
        let field = |k: &str| item[k].as_str().unwrap_or("").trim();
        let (link, title, desc) = if archives {
            let Ok(link) = public_url(field("url")) else {
                continue;
            };
            if link.host_str() != Some("www.openarchieven.nl") {
                continue;
            }
            let year = &item["eventdate"]["year"];
            let year = year
                .as_str()
                .map(str::to_string)
                .or_else(|| year.as_u64().map(|n| n.to_string()))
                .unwrap_or_default();
            (
                link.to_string(),
                field("personname"),
                [
                    field("eventtype"),
                    &year,
                    field("relationtype"),
                    field("eventplace"),
                    field("archive"),
                ]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" · "),
            )
        } else {
            let id = field("id");
            if !id.strip_prefix('Q').is_some_and(|n| {
                !n.is_empty() && n.len() < 24 && n.bytes().all(|b| b.is_ascii_digit())
            }) {
                continue;
            }
            (
                format!("https://www.wikidata.org/wiki/{id}"),
                field("label"),
                field("description").to_owned(),
            )
        };
        if title.is_empty() || !seen.insert(link.clone()) {
            continue;
        }
        results.push(json!({"title":title.chars().take(240).collect::<String>(),"url":link,"description":desc.chars().take(320).collect::<String>()}));
        if results.len() == limit {
            break;
        }
    }
    Ok(results)
}
pub fn lookup(
    g: &capabilities::Grants,
    action: &Value,
    fetch: impl FnMut(&str) -> Result<String>,
) -> Result<Value> {
    let query = action["query"].as_str().unwrap_or_default().trim();
    if query.is_empty()
        || query.len() > 2000
        || query.chars().any(char::is_control)
        || action.as_object().is_none_or(|obj| {
            obj.keys()
                .any(|k| !matches!(k.as_str(), "engine" | "tool" | "query"))
        })
    {
        return Err("Select an engine and enter a search query.".into());
    }
    if g.engines.is_empty() {
        return Err("Add an engine in the Search Engine tool settings.".into());
    }
    let name = action["engine"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let engine = g
        .engines
        .iter()
        .find(|e| e.name.to_lowercase() == name)
        .ok_or("Choose a saved engine.")?;
    let url = engine.address(query)?;
    let limit = g.engine_limit.clamp(1, 30);
    let items = g.search_health.request(Some(&engine.name), || {
        Ok(match engine.url.as_str() {
            archives::CENSUS => archives::census(query, limit, fetch)?,
            archives::PAPERS => archives::papers(
                &{
                    let mut load = fetch;
                    load(url.as_str())?
                },
                limit,
            )?,
            _ => {
                let mut load = fetch;
                records(&url, &load(url.as_str())?, limit)?
            }
        })
    })?;
    g.search_matches(&items);
    Ok(json!({"engine":engine.name,"query":query,"results":items}))
}
impl Desktop {
    pub fn engine_table(&self, height: f32, cx: &mut Context<Self>) -> Div {
        use widgets::{Mark, bold, col, row};
        let count = self
            .get("engine_count")
            .parse::<usize>()
            .unwrap_or_default();
        let scroll = &self.panel.grant_scroll[1];
        let rows: Vec<_> = (0..count)
            .filter(|i| !self.yes(&format!("remove_engine/{i}")))
            .collect();
        let header = if self.panel.mobile { 43. } else { 27. };
        let max_height = (height * 0.42 - header).max(55.);
        let gutter = if rows.len() as f32 * 55. > max_height {
            15.
        } else {
            0.
        };
        let edge = || {
            row()
                .w_full()
                .flex_none()
                .pr(px(gutter))
                .border_b_1()
                .border_color(self.line())
        };
        let name = || div().w(relative(0.28)).min_w_0().flex_none().px(px(4.));
        let address = || div().min_w_0().flex_1().px(px(4.));
        let mut list = col()
            .id("engines")
            .track_scroll(scroll)
            .overflow_y_scroll()
            .flex_none()
            .max_h(px(max_height));
        for (row_index, i) in rows.iter().copied().enumerate() {
            let key = format!("engine_name/{i}");
            let url = format!("engine_url/{i}");
            let label = self.get(&key);
            let position = row_index + 1;
            let remove = if label.trim().is_empty() {
                format!("Remove engine {position}")
            } else {
                format!("Remove {label}")
            };
            list = list.child(
                edge()
                    .h(px(55.))
                    .child(name().child(self.input(
                        &key,
                        &format!("Engine name {position}"),
                        "",
                        44.,
                        cx,
                    )))
                    .child(address().child(self.input(
                        &url,
                        &format!("Search URL {position}"),
                        "https://example.com/search?q={query}",
                        44.,
                        cx,
                    )))
                    .child(
                        self.hit(remove, Toggle(format!("remove_engine/{i}")), cx)
                            .size(px(40.))
                            .mr(px(4.))
                            .flex_none()
                            .justify_center()
                            .child(self.mark(Mark::Trash, 20.)),
                    ),
            );
        }
        col()
            .flex_none()
            .min_w_0()
            .mt(px(8.))
            .child(
                bold("Search engines")
                    .text_size(px(14.))
                    .line_height(px(18.)),
            )
            .child(
                edge()
                    .h(px(header))
                    .text_size(px(13.))
                    .line_height(px(16.))
                    .child(name().child(bold("Engine name").line_clamp(2)))
                    .child(address().child(bold("Search URL").truncate()))
                    .child(div().w(px(44.)).flex_none()),
            )
            .child(
                col()
                    .relative()
                    .flex_none()
                    .child(list)
                    .child(self.scrollbar(scroll, cx).w(px(15.))),
            )
            .child(
                row().mt(px(12.)).child(
                    self.button(
                        "Add engine",
                        Choose("engine_count".into(), (count + 1).to_string()),
                        cx,
                    )
                    .h(px(44.))
                    .text_size(px(13.)),
                ),
            )
    }
    pub fn remove_engine(&mut self, key: &str) -> Result<()> {
        let count = self
            .get("engine_count")
            .parse::<usize>()
            .unwrap_or_default();
        let row = key
            .strip_prefix("remove_engine/")
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|i| {
                *i < count
                    && !self.yes(key)
                    && self.modal == Some(Modal::Tool)
                    && self.editing == "search_engine"
            })
            .ok_or("The engine list changed.")?;
        self.put(key, "true");
        let next = (row + 1..count)
            .chain((0..row).rev())
            .find(|n| !self.yes(&format!("remove_engine/{n}")));
        if let Some(n) = next {
            self.focus_field(&format!("engine_name/{n}"));
        } else {
            self.focus_field("#add-engine");
            self.panel.dialog_scroll.scroll_to_bottom();
        }
        Ok(())
    }
    pub fn edit_engines(&mut self) {
        self.panel.grant_scroll[1] = ScrollHandle::new();
        let engines = self.data.ext.engines.clone().unwrap_or_else(defaults);
        self.put(
            "limit",
            self.data.ext.engine_limit.unwrap_or(15).to_string(),
        );
        self.put("engine_count", engines.len().to_string());
        for (i, e) in engines.into_iter().enumerate() {
            self.put(&format!("engine_name/{i}"), e.name);
            self.put(&format!("engine_url/{i}"), e.url);
        }
    }
    pub fn engines(&self) -> Vec<Engine> {
        (0..self
            .get("engine_count")
            .parse::<usize>()
            .unwrap_or_default())
            .filter(|i| !self.yes(&format!("remove_engine/{i}")))
            .map(|i| Engine {
                name: self.get(&format!("engine_name/{i}")).trim().into(),
                url: self.get(&format!("engine_url/{i}")).trim().into(),
            })
            .collect()
    }
}
#[::core::prelude::v1::test]
fn saved_engines_encode_queries_and_limit_discovery() {
    let mut g = capabilities::Grants {
        engines: defaults(),
        engine_limit: 12,
        ..Default::default()
    };
    assert!(validate(&g.engines).is_ok());
    let mut action = json!({"engine":"DuckDuckGo","query":"trees & water#lake"});
    let found=lookup(&g,&action,|url|{
        assert_eq!(Url::parse(url).unwrap().query_pairs().collect::<Vec<_>>(),vec![("q".into(),"trees & water#lake".into())]);
        Ok(r#"<a href="/l/?uddg=https%3A%2F%2Fexample.org%2Fread">Read</a><a href="https://127.0.0.1/a">Private</a><a href="/preferences">Settings</a>"#.into())
    }).unwrap();
    assert_eq!(found["results"].as_array().unwrap().len(), 1);
    assert_eq!(*g.discovered.borrow(), ["https://example.org/read"]);
    action["engine"] = json!("not saved");
    assert!(lookup(&g, &action, |_| panic!()).is_err());
    action["engine"] = json!("Wikidata");
    let result = lookup(&g, &action, |_| {
        Ok(
            json!({"search":[{"id":"Q4","label":"Title"},{"id":"Q4#link","label":"Other"}]})
                .to_string(),
        )
    })
    .unwrap();
    assert_eq!(result["results"].as_array().unwrap().len(), 1);
    action["engine"] = json!("Open Archives");
    let result=lookup(&g,&action,|_|Ok(json!({"response":{"docs":[{"url":"https://www.openarchieven.nl/a","personname":"A","eventdate":{"year":1876}},{"url":"https://example.org/","personname":"Wrong origin"}]}}).to_string())).unwrap();
    assert_eq!(result["results"][0]["description"], "1876");
    assert_eq!(result["results"].as_array().unwrap().len(), 1);
    g.engines.push(g.engines[0].clone());
    assert!(validate(&g.engines).is_err());
    for url in [
        "https://{query}.example.org/",
        "https://example.org/?a=ok",
        "https://example.org/?q={query}&t={query}",
        "http://example.org/?q={query}",
    ] {
        assert!(
            validate(&[Engine {
                name: "e".into(),
                url: url.into()
            }])
            .is_err()
        )
    }
}

#[::core::prelude::v1::test]
fn engine_results_pair_snippets_with_titles_and_skip_ads_and_navigation() {
    let mut g = capabilities::Grants {
        engines: vec![Engine {
            name: "Études".into(),
            url: "https://example.org/?key={query}".into(),
        }],
        engine_limit: 2,
        ..Default::default()
    };
    let action = json!({"engine":" études ","query":"reports"});
    let body = r#"<nav><a href="/login">Account</a></nav>
    <script>const s = '<a class="result__a" href="/script">Script</a>';</script>
    <div class="b_ad"><h2><a href="/ad">Paid</a></h2></div>
    <div class="result result--ad"><a class="result__a" href="/paid">Ad</a></div>
    <div class="result"><a class="result__a" href="https://duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.org%2Fa">Guide &amp; examples</a>
    <a class="result__snippet" href="/a">First <em>report</em></a></div>
    <a href="/legal">Policies</a>
    <li class="b_algo"><h2><a href="/a">Duplicate</a></h2><p>Different text</p></li>
    <div class="snippet"><a class="snippet-title" href="/b">Site <h3>Second title</h3></a>
    <span class="snippet-description">Second snippet</span></div>
    <main><article><a href="/c">Last title</a><p>Last result</p></article></main>"#;
    let result = lookup(&g, &action, |_| Ok(body.into())).unwrap();
    assert_eq!(
        result["results"],
        json!([
       {"title":"Guide & examples","url":"https://example.org/a","description":"First report"},
       {"title":"Second title","url":"https://example.org/b","description":"Second snippet"}])
    );
    assert_eq!(
        *g.discovered.borrow(),
        ["https://example.org/a", "https://example.org/b"]
    );
    g.engines.clear();
    assert!(
        lookup(&g, &action, |_| panic!())
            .unwrap_err()
            .contains("Add an engine")
    );
}

#[::core::prelude::v1::test]
fn search_settings_are_disclosed_only_to_authorized_projects() {
    let mut data = Store::default();
    data.projects.push(Project {
        id: "a".into(),
        tools: vec!["search_engine".into()],
        ..Default::default()
    });
    data.projects.push(Project {
        id: "b".into(),
        ..Default::default()
    });
    data.ext.engines = Some(vec![]);
    let mut c = Chat {
        project: "a".into(),
        ..Default::default()
    };
    let instructions = |s: &Store, c: &Chat| s.scoped(c).unwrap().instructions.join(" ");
    assert!(instructions(&data, &c).contains("no saved engines"));
    data.ext.engines = Some(vec![Engine {
        name: "Journal, local".into(),
        url: "https://example.org/?q={query}".into(),
    }]);
    assert!(instructions(&data, &c).contains("only that engine"));
    let schema = capabilities::tool_schema("search_engine", &data.scoped(&c).unwrap());
    assert!(
        schema["engine"]
            .as_str()
            .unwrap()
            .contains("Journal, local")
    );
    c.project = "b".into();
    assert!(!instructions(&data, &c).contains("only that engine"));
    assert!(
        !data
            .request(&c)
            .unwrap()
            .to_string()
            .contains("Journal, local")
    );
}
