use super::*;
use crate::research::Library;
use panels::{Operation::SearchLibrary, bar, op};
use std::collections::BTreeSet;
use widgets::*;

#[derive(Default)]
pub struct Index {
    passages: std::collections::HashMap<u64, Vec<serde_json::Value>>,
    records: research_plan::Records,
    coverage: Vec<serde_json::Value>,
    review: timeline::Review,
    docs: Vec<Source>,
    results: Vec<usize>,
    pub pending: Option<String>,
    candidates: usize,
}
// Copy only approved pages and saved plan updates. Do not queue whole chats,
// credentials, inspector requests or the rest of the application state.
#[derive(Default)]
struct Search {
    docs: Vec<serde_json::Value>,
    records: research_plan::Records,
    task: String,
    lib: Library,
}
// A reference still points to the exact document. Group URLs and copies
// for display only. Never change a stored URL or use the group for access.
#[derive(Default)]
struct Sources {
    addresses: HashMap<(String, Option<u64>), u64>,
    text: HashMap<blake3::Hash, u64>,
}
impl Sources {
    fn record(&mut self, url: &str, page: Option<u64>, body: &str, id: u64) -> Option<u64> {
        let location = url::Url::parse(url)
            .map(|mut u| {
                u.set_fragment(None);
                if u.query().is_some() {
                    let keep = u
                        .query_pairs()
                        .filter(|(key, _)| {
                            let k = key.to_ascii_lowercase();
                            !k.starts_with("utm_") && !matches!(k.as_str(), "fbclid" | "gclid")
                        })
                        .map(|(k, v)| (k.into_owned(), v.into_owned()))
                        .collect::<Vec<_>>();
                    u.set_query(None);
                    if !keep.is_empty() {
                        u.query_pairs_mut().extend_pairs(keep);
                    }
                }
                u.to_string()
            })
            .unwrap_or_else(|_| url.to_owned());
        let key = (location, page);
        let mut hasher = blake3::Hasher::new();
        for (i, word) in body.split_whitespace().enumerate() {
            if i != 0 {
                hasher.update(b" ");
            }
            hasher.update(word.to_lowercase().as_bytes());
        }
        let digest = hasher.finalize();
        let original = self
            .addresses
            .get(&key)
            .or_else(|| self.text.get(&digest))
            .copied()
            .unwrap_or(id);
        self.addresses.insert(key, original);
        self.text.insert(digest, original);
        (original != id).then_some(original)
    }
}
impl Search {
    fn collect(data: &Store, owner: &str) -> Self {
        let mut search = Self::default();
        if owner.is_empty() {
            return search;
        }
        for c in data.chats.iter().filter(|c| c.agent == owner) {
            let mut events = Vec::new();
            for e in crawler::scoped_events(c) {
                research_plan::restore(&mut search.records, e);
                if e.get("result").is_some() {
                    events.push(e)
                }
            }
            for v in events.into_iter().rev().flat_map(crawler::pages) {
                let mut doc = serde_json::Value::Object(Default::default());
                for k in ["title", "url", "text", "version", "page"] {
                    if let Some(value) = v.get(k) {
                        doc[k] = value.clone()
                    }
                }
                search.docs.push(doc);
            }
        }
        if let Some(a) = data.agents.iter().find(|a| a.id == owner) {
            search.task = format!("{}\n{}", a.settings.goal, a.settings.instructions);
        }
        search.lib = data.ext.families.get(owner).cloned().unwrap_or_default();
        search
    }
    fn build(self, query: &str) -> Index {
        let Self {
            docs,
            records,
            task,
            lib,
        } = self;
        let docs = docs
            .into_iter()
            .filter(crawler::readable)
            .collect::<Vec<_>>();
        let mut sources = Sources::default();
        let mut duplicates = HashMap::new();
        for doc in docs.iter().rev() {
            let number = crawler::version_id(doc);
            duplicates.insert(
                number,
                sources.record(
                    doc["url"].as_str().unwrap_or_default(),
                    doc["page"].as_u64(),
                    doc["text"].as_str().unwrap_or_default(),
                    number,
                ),
            );
        }
        let mut index = Index {
            review: timeline::Review::build(&records, &docs, &task),
            coverage: research_plan::coverage(&records),
            records,
            ..Default::default()
        };
        let terms = (!query.is_empty()).then(|| ranking::Query::new(query, &index.records));
        let q = query.to_lowercase();
        let mut seen = BTreeSet::new();

        let mut scores = HashMap::new();
        for mut r in docs {
            let url = r["url"].as_str().unwrap_or_default().to_owned();
            let text = r["text"].as_str().unwrap_or_default();
            let title = r["title"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or(&url)
                .to_owned();
            let version = r["version"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| engine::version(text));
            if !seen.insert((url.clone(), version.clone())) {
                continue;
            }

            let number = crawler::version_id(&r);
            let duplicate = duplicates.get(&number).copied().flatten();
            let mut citations = Vec::new();
            for (id, src, quote) in lib
                .people
                .iter()
                .map(|(k, p)| (k, &p.source, &p.quote))
                .chain(lib.links.iter().map(|(k, p)| (k, &p.source, &p.quote)))
                .chain(lib.findings.iter().map(|(k, p)| (k, &p.source, &p.quote)))
            {
                if src == &url && lib.versions.get(id) == Some(&version) && text.contains(quote) {
                    citations.push(quote.clone());
                }
            }

            for entry in index.records.values().filter(|v| {
                matches!(
                    v["action"].as_str(),
                    Some("claim" | "finding" | "relationship")
                ) && v["versionId"] == number
            }) {
                if let Some(quote) = entry["quote"]
                    .as_str()
                    .filter(|s| !s.is_empty() && text.contains(s))
                    && !citations.iter().any(|s| s == quote)
                {
                    citations.push(quote.to_owned())
                }
            }
            let mut rows = research_plan::source_candidates(&title, text);
            index.candidates += rows.len();
            let mut score = terms
                .as_ref()
                .map_or(0., |terms| terms.rank(&title, &mut rows));
            if !q.is_empty()
                && score == 0.
                && let Some(hit) = crawler::find(text, query, 0)
            {
                let offset = hit.saturating_sub(80);
                let quote = text.chars().skip(offset).take(360).collect::<String>();
                rows.insert(
                    0,
                    json!({"offset":offset,"quote":quote,"names":[],"dates":[],"links":[]}),
                );
                score = 0.1;
            }
            if q.is_empty()
                || score > 0.
                || title.to_lowercase().contains(&q)
                || url.to_lowercase().contains(&q)
                || text.to_lowercase().contains(&q)
            {
                scores.insert(index.docs.len(), score);
                index.results.push(index.docs.len());
            }
            index.passages.insert(number, rows);
            let serde_json::Value::String(text) = r["text"].take() else {
                continue;
            };
            index.docs.push(Source {
                title,
                number,
                url,
                text,
                version,
                citations,
                duplicate,
            });
        }
        if terms.is_some() {
            index
                .results
                .sort_by(|a, b| scores[b].total_cmp(&scores[a]))
        }
        index
    }
}
struct Source {
    title: String,
    number: u64,
    url: String,
    text: String,
    version: String,
    citations: Vec<String>,
    duplicate: Option<u64>,
}

impl Desktop {
    pub fn load_evidence(&mut self, owner: &str, query: String, cx: &mut Context<Self>) {
        let search = Search::collect(&self.data, owner);
        let token = store::id();
        let owner = owner.to_owned();
        self.panel.evidence_cache = Index {
            pending: Some(token.clone()),
            ..Default::default()
        };
        let task = cx
            .background_executor()
            .spawn(async move { search.build(&query) });
        cx.spawn(async move |this, cx| {
            let index = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.finish_evidence(&owner, &token, index) {
                    cx.notify()
                }
            });
        })
        .detach();
    }
    pub(super) fn finish_evidence(&mut self, owner: &str, token: &str, index: Index) -> bool {
        if self.panel.overlay != Some(panels::Layer::Library)
            || self.panel.key != owner
            || self.panel.evidence_cache.pending.as_deref() != Some(token)
        {
            return false;
        }
        self.panel.evidence_cache = index;
        self.panel.overlay_scroll = ScrollHandle::new();
        true
    }
}
fn extra_records<'a>(
    records: &'a research_plan::Records,
    lib: &'a Library,
) -> impl Iterator<Item = &'a serde_json::Value> {
    records.values().filter(|r| {
        let id = research_plan::graph_id(&r["key"]);
        match r["action"].as_str() {
            Some("person" | "entity") => !lib.people.contains_key(&id),
            Some("claim" | "finding") => !lib.findings.contains_key(&id),
            Some("relationship") => !lib.links.contains_key(&id),
            _ => true,
        }
    })
}
fn quality(url: &str, title: &str, kind: &str) -> String {
    let rating = match kind {
        "original" => 5,
        "transcription" => 4,
        "secondary" => 3,
        "compiled" => 2,
        "index" => 1,
        _ => 0,
    };
    if rating > 0 {
        return format!("{kind} · {rating}/5 · Research Plan classification");
    }
    let title = title.to_lowercase();
    let path = url.to_lowercase();
    let all = format!("{title} {path}");
    if title.contains("obituary")
        || title.contains("funeral notice")
        || path
            .split_once("/obituaries/")
            .is_some_and(|(_, rest)| !rest.starts_with(['?', '#', '/']) && !rest.is_empty())
    {
        "secondary · 3/5 · Obituary or funeral notice inferred from title or URL"
    } else if [
        "family tree",
        "ancestors.familysearch",
        "myheritage",
        "wikitree",
    ]
    .iter()
    .any(|s| all.contains(s))
    {
        "compiled · 2/5 · Compiled profile inferred from title or URL"
    } else if all.contains("/search/")
        || all.contains("obituaries")
        || all
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| w == "index")
    {
        "index · 1/5 · Index inferred from title or URL"
    } else {
        "unknown · 0/5 · No classification"
    }
    .into()
}
#[::core::prelude::v1::test]
fn explicit_classification_precedes_title_and_path_hints() {
    let url = "https://example.org/obituaries/record";
    assert!(quality(url, "Index", "").starts_with("secondary"));
    assert!(quality(url, "Index", "transcription").starts_with("transcription"));
    assert!(quality("https://example.org/", "Untitled", "").starts_with("unknown"));
}
fn excerpt(text: &str, query: &str) -> String {
    let start = if query.is_empty() {
        0
    } else {
        let lower = text.to_lowercase();
        let pos = lower.find(query).unwrap_or_default();
        lower[..pos].chars().count().saturating_sub(75)
    };
    let mut chars = text.chars().skip(start);
    let snippet = chars.by_ref().take(270).collect::<String>();
    format!(
        "{}{}{}",
        if start > 0 { "…" } else { "" },
        snippet,
        if chars.next().is_some() { "…" } else { "" }
    )
}
fn select(key: &str, n: usize) -> Cmd {
    Choose(key.into(), n.to_string())
}
impl Desktop {
    pub fn library_dialog(
        &self,
        owner: &str,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let empty = Library::default();
        let lib = self.data.ext.families.get(owner).unwrap_or(&empty);
        let handle = &self.panel.overlay_scroll;
        let narrow = width <= 600.;
        let pad = if narrow { 20. } else { 28. };
        let gap = if narrow { 20. } else { 24. };
        let head = row()
            .flex_none()
            .justify_between()
            .child(
                bold("Research database")
                    .text_size(px(if narrow { 20. } else { 21. }))
                    .line_height(px(26.)),
            )
            .child(
                self.library_button("Close", Close, cx)
                    .aria_label("Close Research database"),
            );
        let search = row()
            .flex_none()
            .gap(px(10.))
            .mt(px(gap))
            .mb(px(16.))
            .child(
                self.input("ext_query", "Search saved evidence", "", 44., cx)
                    .min_w_0()
                    .flex_1(),
            )
            .child(self.library_button("Search", op(SearchLibrary), cx));
        let list = self.get("ext_doc").is_empty();
        let content = col()
            .id("library-scroll")
            .overflow_y_scroll()
            .track_scroll(handle)
            .p(px(pad))
            .when(list || handle.max_offset().y > px(0.), |d| {
                d.pr(px(pad + 15.))
            })
            .child(head)
            .when(!self.error.is_empty(), |d| d.child(self.problem()))
            .child(search)
            .child(self.evidence_browser(lib, self.get("ext_filter"), cx));
        row()
            .absolute()
            .inset_0()
            .occlude()
            .justify_center()
            .bg(self.overlay_color())
            .child(
                col()
                    .relative()
                    .id("library-dialog")
                    .role(Role::Dialog)
                    .aria_label("Research database")
                    .w(px((width * 0.94).min(760.)))
                    .max_h(px(height * 0.88))
                    .border_1()
                    .border_color(self.line())
                    .rounded(px(if narrow { 13. } else { 16. }))
                    .bg(self.surface())
                    .shadow(self.dialog_shadow())
                    .child(content)
                    .child(self.scrollbar(handle, cx)),
            )
    }
    fn library_button(&self, label: &str, cmd: Cmd, cx: &mut Context<Self>) -> Stateful<Div> {
        self.button(label, cmd, cx)
            .h(px(44.))
            .px(px(16.))
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
    }
    fn evidence_browser(&self, lib: &Library, q: &str, cx: &mut Context<Self>) -> Div {
        let index = &self.panel.evidence_cache;
        if index.pending.is_some() {
            return div()
                .text_size(px(14.))
                .line_height(px(21.))
                .child("Loading…");
        }
        let docs = &index.docs;
        let mut panel = col().flex_none().text_size(px(14.)).line_height(px(21.));
        let field = |key: &str| self.get(key).parse::<usize>().unwrap_or_default();
        // A saved source stays selected when a newer version arrives during a run.
        if let Some(doc) = docs
            .iter()
            .find(|d| format!("{}:{}", d.version, d.url) == self.get("ext_doc"))
        {
            let offset = field("ext_passage").min(doc.text.chars().count().saturating_sub(1));
            let passage: String = doc.text.chars().skip(offset).take(12000).collect();
            panel = panel
                .child(bar().child(self.library_button(
                    "Back to results",
                    Choose("ext_doc".into(), String::new()),
                    cx,
                )))
                .child(bold(doc.title.to_owned()).line_height(px(17.)).mb(px(14.)))
                .child(
                    self.hit("Copy URL", Copy(doc.url.to_owned()), cx)
                        .mb(px(14.))
                        .child(div().min_w_0().child(doc.url.to_owned())),
                )
                .child(div().text_size(px(16.)).line_height(px(24.)).child(passage));
            if offset > 0 {
                panel = panel.child(bar().child(self.library_button(
                    "Previous passage",
                    select("ext_passage", offset.saturating_sub(12000)),
                    cx,
                )));
            }
            if doc.text.chars().count() > offset + 12000 {
                panel = panel.child(bar().child(self.library_button(
                    "Next passage",
                    select("ext_passage", offset + 12000),
                    cx,
                )));
            }
            return panel;
        }
        let cited = docs.iter().filter(|d| !d.citations.is_empty()).count();
        let results = &index.results;
        let count = index.candidates;
        panel = panel.child(div().mb(px(14.)).child(format!(
            "{cited} of {} {} cited · {count} candidate {}",
            docs.len(),
            if docs.len() == 1 {
                "version"
            } else {
                "versions"
            },
            if count == 1 { "passage" } else { "passages" }
        )));
        let mut groups: [Vec<String>; 5] = Default::default();
        let source_version = |id: &String, url: &String| {
            docs.iter()
                .find(|d| d.url == *url && Some(&d.version) == lib.versions.get(id))
                .map(|d| format!(" · v{}", d.number))
                .unwrap_or_default()
        };
        for (id, f) in &lib.findings {
            groups[0].push(format!(
                "{}{}\n“{}”",
                f.text,
                source_version(id, &f.source),
                f.quote
            ));
        }
        for p in lib.people.values() {
            groups[1].push(p.name.clone())
        }
        for (id, r) in &lib.links {
            if let (Some(a), Some(b)) = (lib.people.get(&r.from), lib.people.get(&r.to)) {
                groups[2].push(format!(
                    "{} · {} · {}{} · {}",
                    a.name,
                    r.kind,
                    b.name,
                    source_version(id, &r.source),
                    r.quote
                ));
            }
        }
        let read_field =
            |r: &serde_json::Value, k: &str| r[k].as_str().unwrap_or_default().to_owned();
        for row in &index.review.gaps {
            groups[3].push(format!(
                "{} · {} · Missing structured link · generation {}",
                read_field(row, "subject"),
                read_field(row, "property"),
                row["generation"]
            ));
        }
        for row in &index.review.leads {
            groups[3].push(format!(
                "{} · {} · Review lead · v{}",
                read_field(row, "name"),
                read_field(row, "dates"),
                row["versionId"]
            ));
        }
        for row in &index.review.questions {
            let detail = if row["taskYear"].is_string() {
                format!(
                    "{} (task) / {} (v{})",
                    read_field(row, "taskYear"),
                    read_field(row, "sourceYear"),
                    row["versionId"]
                )
            } else {
                row["candidates"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(serde_json::Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" / ")
            };
            groups[4].push(format!(
                "{} · {detail}\n{}",
                read_field(row, "text"),
                read_field(row, "nextStep")
            ));
        }
        for row in &index.coverage {
            let field = |k: &str| row[k].as_str().unwrap_or_default();
            groups[3].push(format!(
                "{} · {} · {}\n{}",
                field("subject"),
                field("property"),
                field("value"),
                field("review")
            ));
        }
        for doc in docs {
            groups[3].push(format!("{} · {} citations", doc.title, doc.citations.len()));
        }
        for r in extra_records(&index.records, lib) {
            let value = |k: &str| r[k].as_str().unwrap_or_default();
            match value("action") {
                "person" | "entity" => {
                    let name = if value("name").is_empty() {
                        value("text")
                    } else {
                        value("name")
                    };
                    groups[1].push(name.to_owned());
                }
                "claim" | "finding" | "relationship" => {
                    let Some(n) = r["versionId"].as_u64() else {
                        continue;
                    };
                    let quote = value("quote");
                    if quote.is_empty()
                        || !docs
                            .iter()
                            .any(|d| d.number == n && d.citations.iter().any(|s| s == quote))
                    {
                        continue;
                    }
                    if value("action") == "relationship" {
                        let label = |k: &str| {
                            index
                                .records
                                .get(value(k))
                                .and_then(|v| v["name"].as_str().or_else(|| v["text"].as_str()))
                                .unwrap_or_else(|| value(k))
                        };
                        groups[2].push(format!(
                            "{} · {} · {} · v{n}\n“{quote}”",
                            label("from"),
                            value("role"),
                            label("to")
                        ));
                    } else {
                        groups[0].push(format!("{} · v{n}\n“{quote}”", value("text")));
                    }
                }
                "question" if r["resolvedBy"].is_null() => {
                    let mut label = value("text").to_owned();
                    if !value("nextStep").is_empty() {
                        label.push_str(&format!(" · {}", value("nextStep")))
                    }
                    if let Some(alts) = r["alternatives"].as_object() {
                        for k in alts.values().filter_map(|v| v.as_str()) {
                            if let Some(record) = index.records.get(k) {
                                label.push_str(&format!(
                                    "\n{} · {}",
                                    record["value"]
                                        .as_str()
                                        .or_else(|| record["to"]
                                            .as_str()
                                            .and_then(|id| index.records.get(id))
                                            .and_then(|p| p["name"]
                                                .as_str()
                                                .or_else(|| p["text"].as_str())))
                                        .unwrap_or_default(),
                                    record["url"].as_str().unwrap_or_default()
                                ));
                            }
                        }
                    }
                    groups[4].push(label);
                }
                _ => {}
            }
        }
        for (label, mut entries) in [
            "Findings",
            "Entities",
            "Relationships",
            "Coverage",
            "Open questions",
        ]
        .into_iter()
        .zip(groups)
        {
            entries.retain(|s| q.is_empty() || s.to_lowercase().contains(q));
            let k = format!("ext_group/{label}");
            let open = self.yes(&k);
            panel = panel.child(
                self.hit(label, Toggle(k), cx)
                    .border_t_1()
                    .rounded(px(0.))
                    .border_color(self.line())
                    .h(px(66.))
                    .flex_none()
                    .gap(px(6.))
                    .aria_expanded(open)
                    .child(div().text_size(px(13.)).child(if open { "▼" } else { "▶" }))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("{label} · {}", entries.len())),
                    ),
            );
            if open {
                let mut records = col().flex_none().gap(px(14.)).pt(px(2.)).pb(px(26.));
                for s in entries {
                    records = records.child(div().line_height(px(21.)).child(s));
                }
                panel = panel.child(records);
                if label == "Coverage" {
                    panel = panel.child(bar().mb(px(12.)).child(self.library_button(
                        "Copy JSON",
                        Copy(serde_json::to_string_pretty(lib).unwrap_or_default()),
                        cx,
                    )));
                }
            }
        }
        panel = panel.child(
            bold(format!("Documents · {}", results.len()))
                .text_size(px(14.))
                .line_height(px(17.))
                .mb(px(12.)),
        );
        let page = field("ext_results").min(results.len().saturating_sub(1) / 12);
        for &i in results.iter().skip(page * 12).take(12) {
            let doc = &docs[i];
            let kind = index
                .records
                .values()
                .filter(|r| r["versionId"].as_u64() == Some(doc.number))
                .filter_map(|r| r["sourceType"].as_str())
                .find(|v| *v != "unknown")
                .unwrap_or_default();
            let mut meta = vec![format!("v{}", doc.number)];
            if let Some(n) = doc.duplicate {
                meta.push(format!("Same source as v{n}"))
            }
            meta.push(quality(&doc.url, &doc.title, kind));
            if !doc.citations.is_empty() {
                meta.push("Cited".into())
            }

            let title = doc.title.to_string();
            panel = panel.child(
                col()
                    .flex_none()
                    .border_t_1()
                    .border_color(self.line())
                    .pt(px(12.))
                    .gap(px(14.))
                    .pb(px(14.))
                    .child(
                        bar().child(
                            self.hit(
                                title.clone(),
                                Choose("ext_doc".into(), format!("{}:{}", doc.version, doc.url)),
                                cx,
                            )
                            .min_h(px(44.))
                            .max_w_full()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .px(px(16.))
                            .py(px(10.))
                            .border_1()
                            .border_color(self.control_line())
                            .child(title),
                        ),
                    )
                    .child(div().child(meta.join(" · "))),
            );
            if let Some(passages) = index.passages.get(&doc.number).filter(|v| !v.is_empty()) {
                let key = format!("ext_passages/{}", doc.number);
                let open = self
                    .form
                    .get(&key)
                    .map_or(!q.is_empty(), |_| self.yes(&key));
                panel = panel.child(
                    self.hit(
                        format!("Candidate passages {}", doc.number),
                        Choose(key, (!open).to_string()),
                        cx,
                    )
                    .gap(px(6.))
                    .aria_expanded(open)
                    .h(px(66.))
                    .rounded(px(0.))
                    .border_t_1()
                    .border_color(self.line())
                    .child(div().text_size(px(13.)).child(if open { "▼" } else { "▶" }))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("Candidate passages · {}", passages.len())),
                    ),
                );
                if open {
                    let page_key = format!("ext_candidates/{}", doc.number);
                    let start = field(&page_key);
                    for row in passages.iter().skip(start).take(10) {
                        let labels = ["names", "dates", "links"]
                            .into_iter()
                            .flat_map(|k| row[k].as_array().into_iter().flatten())
                            .filter_map(|v| v.as_str())
                            .collect::<Vec<_>>();
                        panel = panel
                            .child(
                                self.hit(
                                    format!(
                                        "Read passage {}–{} in {}",
                                        row["offset"],
                                        row["offset"].as_u64().unwrap_or_default().saturating_add(
                                            row["quote"]
                                                .as_str()
                                                .unwrap_or_default()
                                                .chars()
                                                .count()
                                                as u64
                                        ),
                                        doc.number
                                    ),
                                    Choose(
                                        "ext_quote".into(),
                                        format!("{}:{}:{}", row["offset"], doc.version, doc.url),
                                    ),
                                    cx,
                                )
                                .w_full()
                                .child(
                                    div().flex_1().min_w_0().child(
                                        row["quote"].as_str().unwrap_or_default().to_owned(),
                                    ),
                                ),
                            )
                            .child(self.label(labels.join(" · ")))
                            .children(
                                row["relationshipSuggestions"]
                                    .as_array()
                                    .into_iter()
                                    .flatten()
                                    .map(|pair| {
                                        let get =
                                            |key: &str| pair[key].as_str().unwrap_or_default();
                                        div().child(format!(
                                            "{} may be the {} of {}.",
                                            get("to"),
                                            get("role"),
                                            get("from")
                                        ))
                                    }),
                            );
                    }
                    if start > 0 {
                        panel = panel.child(self.button(
                            "Previous candidates",
                            select(&page_key, start.saturating_sub(10)),
                            cx,
                        ));
                    }
                    if start + 10 < passages.len() {
                        panel = panel.child(self.button(
                            "Next candidates",
                            select(&page_key, start + 10),
                            cx,
                        ));
                    }
                }
            } else if !q.is_empty() {
                panel = panel.child(div().child(excerpt(&doc.text, q)));
            }
        }
        let mut actions = bar();
        if page > 0 {
            actions = actions.child(self.button("Previous", select("ext_results", page - 1), cx))
        }
        if results.len() > (page + 1) * 12 {
            actions = actions.child(self.button("Next", select("ext_results", page + 1), cx))
        }
        panel.child(actions)
    }
}

#[::core::prelude::v1::test]
fn versions_citations_and_duplicates_remain_scoped() {
    let g = capabilities::Grants::default();
    let url = "https://example.org/index";
    let old = "Index 1 · Available in 1999";
    let new = "Index 2 · Available in 1999";
    let read =
        |u: &str, t: &str| json!({"action":{"tool":"open_page"},"result":{"url":u,"text":t}});
    g.family.replace(Some(Library::default()));
    let mut action = json!({"tool":"save_finding","source":url,"finding":"Index available in 1999","quote":"Available in 1999"});
    assert!(research::record(&g, &action).is_err());
    g.sources
        .borrow_mut()
        .push(read(url, old)["result"].clone());
    let receipt = research::record(&g, &action).unwrap();
    assert_eq!(
        research::record(&g, &action).unwrap()["existing"],
        receipt["id"]
    );
    action["quote"] = json!("Available in 2000");
    assert!(research::record(&g, &action).is_err());
    let library = g.family.take().unwrap();
    let chats = vec![
        Chat {
            agent: "one".into(),
            events: vec![
                read(url, old),
                read(url, old),
                read(url, new),
                read("https://example.org/copy", old),
                json!({"request":{},"scope":"legacy"}),
                read(
                    "https://example.org/archived",
                    "A record from a legacy request",
                ),
                json!({"request":{},"scope":"agent","agent":"two"}),
                read("https://example.org/other", "Another agent"),
                json!({"request":{},"scope":"agent","agent":"one"}),
                json!({"scope":"legacy","action":{"tool":"open_page"},"result":{"url":url,"text":"Archived receipt"}}),
            ],
            ..Default::default()
        },
        Chat {
            agent: "two".into(),
            events: vec![read(url, "A private second agent record")],
            ..Default::default()
        },
    ];
    let mut data = Store {
        chats,
        ..Default::default()
    };
    data.ext.families.insert("one".into(), library);
    let index = Search::collect(&data, "one").build("");
    let docs = &index.docs;
    assert_eq!(docs.len(), 3);
    assert_eq!(docs[2].citations, ["Available in 1999"]);
    assert_eq!(docs[2].duplicate, None);
    assert_eq!(docs[0].duplicate, Some(docs[2].number));
    assert_eq!(docs[1].duplicate, Some(docs[2].number));
    assert!(docs[0].citations.is_empty() && docs[1].citations.is_empty());
    assert!(Search::collect(&data, "").build("").docs.is_empty());
    assert_eq!(index.passages.len(), 3);
    assert_eq!(index.results.len(), 3);
    assert!(
        Search::collect(&data, "one")
            .build("archived")
            .results
            .is_empty()
    );
    assert!(
        !Search::collect(&data, "one")
            .build("Available")
            .results
            .is_empty()
    );
}

#[::core::prelude::v1::test]
fn history_collapses_only_an_entity_with_its_own_graph_id() {
    let mut lib = crate::family::fixture();
    let entries = ["first", "second"]
        .into_iter()
        .map(|key| {
            (
                key.to_string(),
                json!({"action":"entity","key":key,"name":"Morgan"}),
            )
        })
        .collect();
    assert_eq!(extra_records(&entries, &lib).count(), 2);
    let person = lib.people.remove("p1").unwrap();
    lib.people
        .insert(research_plan::graph_id(&json!("first")), person);
    assert_eq!(
        extra_records(&entries, &lib).next().unwrap()["key"],
        "second"
    );
    assert_eq!(extra_records(&entries, &lib).count(), 1);
}

#[::core::prelude::v1::test]
fn group_revisions_and_normalized_copies_but_preserve_page_ids_and_citation_links() {
    let mut sources = Sources::default();
    let a = "https://example.org/doc?file=1&UTM_source=sample#start";
    let b = "https://example.org/doc?gclid=x&file=1";
    assert_eq!(sources.record(a, Some(2), "Title  Records", 11), None);
    assert_eq!(sources.record(b, Some(2), "New", 12), Some(11));
    assert_eq!(sources.record(b, Some(3), "Contents", 13), None);
    assert_eq!(
        sources.record("https://example.net/copy", None, "  title\nrecords", 14),
        Some(11)
    );
    assert_eq!(
        sources.record("https://example.org/doc?file=2", Some(2), "Part two", 15),
        None
    );
    let index = Search {
        docs: vec![
            json!({"url":a,"text":"Simple item xyz1234."}),
            json!({"url":b,"title":"Client Challenge","text":"xyz1234."}),
        ],
        ..Default::default()
    }
    .build("xyz1234.");
    assert_eq!(index.docs.len(), 1);
    assert_eq!(index.results, vec![0]);
    let doc = &index.docs[0];
    assert_eq!(doc.url, a);
    assert!(
        index.passages[&doc.number][0]["quote"]
            .as_str()
            .unwrap()
            .contains("xyz1234.")
    );
}
