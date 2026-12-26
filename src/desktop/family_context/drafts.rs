//! Assemble candidates from existing scoped receipts. Never join identities by name.
use super::*;
use std::collections::BTreeMap;

pub struct Draft {
    agent: String,
    label: String,
    title: String,
    key: String,
    record: Value,
    sources: Vec<Value>,
}
fn same(r: &Value, other: &Value) -> bool {
    r["id"] == other["id"]
        || r["name"].is_string() && r["name"] == other["name"]
        || r["role"].is_string()
            && r["role"] == other["role"]
            && (r["subject"] == other["subject"] && r["object"] == other["object"]
                || r["role"] != "parent"
                    && r["object"] == other["subject"]
                    && r["subject"] == other["object"])
}
pub(crate) fn link(id: &str, r: &research::Relationship) -> Option<Value> {
    // The GPUI graph stores the role of 'from' relative to 'to'.
    let role = r.kind.trim().to_ascii_lowercase();
    let (a, role, b) = match role.trim_end_matches(" of").trim_end_matches("_of") {
        "parent" | "mother" | "father" => (&r.from, "parent", &r.to),
        "child" | "son" | "daughter" => (&r.to, "parent", &r.from),
        "sibling" | "sister" | "brother" => (&r.from, "sibling", &r.to),
        "spouse" | "wife" | "husband" => (&r.from, "spouse", &r.to),
        _ => return None,
    };
    Some(json!({"id":id,"subject":a,"role":role,"object":b}))
}
impl Store {
    fn candidates(&self, c: &ContextRecord) -> Result<Vec<Draft>> {
        let mut out = Vec::new();
        if !c.family() || c.archived {
            return Ok(out);
        }
        let mut existing = rows(&c.text)?;
        existing.extend(
            self.ext
                .family_reviews
                .iter()
                .filter(|r| r.pending(&c.id))
                .map(|r| r.record.clone()),
        );
        let approved = if c.kind == "relationships" {
            rows(&c.linked_people(&self.ext.contexts)?.text)?
        } else {
            vec![]
        };
        for a in self.agents.iter().filter(|a| {
            a.settings.kind == "Research"
                && contexts::permits(&a.settings.policy, &c.id, "propose")
                && c.grant_ok(&a.settings.policy)
        }) {
            let Some(lib) = self.ext.families.get(&a.id) else {
                continue;
            };
            let conflict = lib
                .citations
                .values()
                .filter(|p| p.stance == "contradicts" && p.decision != "dismissed")
                .map(|p| p.target.as_str())
                .collect::<BTreeSet<_>>();
            let options = self.options(&a.id);
            let mut refs: BTreeMap<&str, Vec<&Value>> = BTreeMap::new();
            for item in &options {
                let Some(k) = item["target"].as_str().or_else(|| item["id"].as_str()) else {
                    continue;
                };
                if !conflict.contains(k) {
                    refs.entry(k).or_default().push(item)
                }
            }
            let mut submit = |record: Value, title: String, items: Vec<&Value>| {
                if existing.iter().any(|other| same(&record, other))
                    || clean(&c.kind, &record).is_err()
                {
                    return;
                }
                let mut sites = BTreeSet::new();
                let sources = items
                    .into_iter()
                    .filter(|p| {
                        p["url"]
                            .as_str()
                            .and_then(|url| site(url).ok())
                            .is_some_and(|host| sites.insert(host))
                    })
                    .take(10)
                    .cloned()
                    .collect::<Vec<_>>();
                if sources.len() < 2 {
                    return;
                }
                let key = engine::version(&json!([c.id, a.id, record, sources]).to_string());
                out.push(Draft {
                    agent: a.id.clone(),
                    label: a.settings.name.clone(),
                    title,
                    key,
                    record,
                    sources,
                });
            };
            let links = lib.links.iter().filter(|(id, r)| {
                !r.confirmed
                    && !conflict.contains(id.as_str())
                    && [&r.from, &r.to]
                        .iter()
                        .all(|k| lib.people.contains_key(*k) && !conflict.contains(k.as_str()))
            });
            if c.kind == "people" {
                let mut proofs = refs.clone();
                for (id, r) in links {
                    if let Some(found) = refs.get(id.as_str()) {
                        for k in [&r.from, &r.to] {
                            proofs.entry(k).or_default().extend(found.iter().copied())
                        }
                    }
                }
                for (id, p) in &lib.people {
                    if !p.confirmed
                        && !conflict.contains(id.as_str())
                        && p.name.split_whitespace().count() >= 2
                    {
                        submit(
                            json!({"id":id,"name":p.name}),
                            p.name.clone(),
                            proofs.get(id.as_str()).cloned().unwrap_or_default(),
                        )
                    }
                }
            } else {
                for (id, r) in links {
                    if ![&r.from, &r.to].into_iter().all(|k| {
                        approved
                            .iter()
                            .any(|v| v["id"] == *k && v["name"] == lib.people[k].name)
                    }) {
                        continue;
                    }
                    let Some(obj) = link(id, r) else { continue };
                    let title = format!(
                        "{} · {} · {}",
                        lib.people[obj["subject"].as_str().unwrap()].name,
                        obj["role"].as_str().unwrap(),
                        lib.people[obj["object"].as_str().unwrap()].name
                    );
                    submit(
                        obj,
                        title,
                        refs.get(id.as_str()).cloned().unwrap_or_default(),
                    )
                }
            }
        }
        Ok(out)
    }
}

impl Desktop {
    pub fn prepare_drafts(&mut self) {
        self.panel.context_drafts.clear();
        if self.view != View::Contexts || self.panel.section != "Review" {
            return;
        }
        if let Some(c) = self
            .data
            .ext
            .contexts
            .iter()
            .find(|c| c.id == self.get("record_picker"))
        {
            match self.data.candidates(c) {
                Ok(drafts) => {
                    for d in &drafts {
                        if d.sources.len() == 2 {
                            for i in 0..2 {
                                let key = format!("record_include/{}/{i}", d.key);
                                if self.get(&key).is_empty() {
                                    self.put(&key, "true");
                                }
                            }
                        }
                    }
                    self.panel.context_drafts = drafts;
                }
                Err(reason) => self.error = reason,
            }
        }
    }
    pub fn submit_draft(&mut self, key: &str) -> Result<()> {
        let c = self
            .data
            .ext
            .contexts
            .iter()
            .find(|c| c.id == self.get("record_picker"))
            .ok_or("Select a context.")?;
        let draft = self
            .data
            .candidates(c)?
            .into_iter()
            .find(|d| d.key == key)
            .ok_or("Evidence changed. Open Review again.")?;
        let mut refs = vec![];
        for (i, item) in draft.sources.iter().enumerate() {
            let use_key = format!("record_include/{key}/{i}");
            let original = self.yes(&format!("record_original/{key}/{i}"));
            if self.yes(&use_key) {
                refs.push(json!({"quote":item["quote"],"versionId":item["versionId"],"offset":item["offset"],"original":original}))
            }
        }
        let proposal = json!({"action":"propose","revision":c.revision,"record":draft.record,"context":c.id,"evidence":refs});
        self.data.propose_family(&draft.agent, &proposal)?;
        Ok(())
    }
    pub fn draft_list(&self, mut section: Div, cx: &mut Context<Self>) -> Div {
        let mut owner = "";
        for d in &self.panel.context_drafts {
            if d.agent != owner {
                owner = &d.agent;
                section = section.child(
                    bold(format!("{} · Evidence review", d.label))
                        .my(px(6.))
                        .text_size(px(14.)),
                );
            }
            let k = format!("record_show/{}", d.key);
            let open = self.yes(&k);
            section = section.child(
                self.hit(d.title.clone(), Toggle(k), cx)
                    .when(!self.panel.behind_dialog, |d| d.aria_expanded(open))
                    .min_h(px(40.))
                    .gap(px(6.))
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(if open { "▾" } else { "▸" })
                    .child(div().min_w_0().child(d.title.clone())),
            );
            if !open {
                continue;
            }
            for (i, item) in d.sources.iter().enumerate() {
                let include = format!("record_include/{}/{i}", d.key);
                let original = format!("record_original/{}/{i}", d.key);
                let source = format!("{} · {}", d.title, item["url"].as_str().unwrap_or_default());
                section = section.child(
                    col()
                        .flex_none()
                        .gap(px(8.))
                        .child(
                            bold(item["title"].as_str().unwrap_or_default().to_owned())
                                .text_size(px(16.))
                                .my(px(4.)),
                        )
                        .child(
                            div()
                                .font_family("Menlo")
                                .text_size(px(12.))
                                .child(item["url"].as_str().unwrap_or_default().to_owned()),
                        )
                        .child(
                            div()
                                .border_l_2()
                                .border_color(self.line())
                                .pl(px(16.))
                                .line_height(px(19.))
                                .child(item["quote"].as_str().unwrap_or_default().to_owned()),
                        )
                        .child(
                            bar()
                                .gap(px(12.))
                                .child(self.access_check(&include, "Use source", &source, cx))
                                .child(self.access_check(
                                    &original,
                                    "Original record",
                                    &source,
                                    cx,
                                )),
                        ),
                );
            }
            section = section.child(bar().child(self.context_button(
                "Submit for approval",
                command(Action::Draft(d.key.clone())),
                cx,
            )));
        }
        section
    }
}

#[cfg(any(test, feature = "snapshots"))]
pub fn example() -> Store {
    let (mut s, _) = super::fixture();
    let mut lib = research::Library::default();
    for (i, title) in ["Registration ledger", "Museum archive"]
        .into_iter()
        .enumerate()
    {
        let page = &mut s.chats[0].events[i]["result"];
        page["title"] = json!(title);
        let source = page["url"].as_str().unwrap().to_string();
        let quote = page["text"].as_str().unwrap().to_string();
        if i == 0 {
            lib.people.insert(
                "one".into(),
                research::Person {
                    name: "Morgan Reed".into(),
                    detail: String::new(),
                    source,
                    quote,
                    confirmed: false,
                },
            );
        } else {
            lib.citations.insert(
                "second".into(),
                research::Citation {
                    target: "one".into(),
                    source,
                    quote,
                    stance: "supports".into(),
                    reason: "Name in register".into(),
                    decision: "".into(),
                },
            );
        }
    }
    s.ext.families.insert("archive".into(), lib);
    s
}
#[cfg(feature = "snapshots")]
impl Desktop {
    pub fn show_evidence_example(&mut self) {
        let mut s = example();
        s.theme = self.data.theme.clone();
        self.data = s;
        self.go(View::Contexts);
        self.panel.section = "Review".into();
        self.prepare_drafts();
        let k = self.panel.context_drafts[0].key.clone();
        self.put(&format!("record_show/{k}"), "true");
    }
}
#[cfg(test)]
mod tests {
    use super::{example, json, link, research};
    #[test]
    fn drafts_require_two_hosts_and_both_exact_reviewed_identities() {
        let mut s = example();
        assert_eq!(s.candidates(&s.ext.contexts[0]).unwrap().len(), 1);
        let lib = s.ext.families.get_mut("archive").unwrap();
        lib.citations.get_mut("second").unwrap().stance = "contradicts".into();
        assert!(s.candidates(&s.ext.contexts[0]).unwrap().is_empty());
        let lib = s.ext.families.get_mut("archive").unwrap();
        let p = lib.people["one"].clone();
        lib.people.insert(
            "two".into(),
            research::Person {
                name: "Taylor Reed".into(),
                ..p.clone()
            },
        );
        let edge = research::Relationship {
            from: "one".into(),
            to: "two".into(),
            kind: "child of".into(),
            source: p.source,
            quote: p.quote,
            confirmed: false,
        };
        assert_eq!(link("edge", &edge).unwrap()["subject"], "two");
        lib.links.insert("edge".into(), edge);
        let proof = lib.citations.get_mut("second").unwrap();
        proof.stance = "supports".into();
        proof.target = "edge".into();
        let mut people =
            json!([{"id":"one","name":"Morgan Reed"},{"id":"namesake","name":"Taylor Reed"}]);
        s.ext.contexts[0].text = people.to_string();
        assert!(s.candidates(&s.ext.contexts[1]).unwrap().is_empty());
        people[1]["id"] = json!("two");
        s.ext.contexts[0].text = people.to_string();
        let draft = s.candidates(&s.ext.contexts[1]).unwrap();
        assert_eq!(draft.len(), 1);
        assert_eq!(
            draft[0].record,
            json!({"id":"edge","role":"parent","subject":"two","object":"one"})
        );
        s.ext.contexts[1].text = json!([draft[0].record]).to_string();
        assert!(s.candidates(&s.ext.contexts[1]).unwrap().is_empty());
    }
    #[cfg(feature = "snapshots")]
    #[gpui::test]
    fn submitting_a_draft_revalidates_its_owner_and_never_approves_it(
        cx: &mut gpui::TestAppContext,
    ) {
        use super::{Action, Desktop};
        let window = cx.add_window(Desktop::new);
        window
            .update(cx, |d, _, _| {
                d.show_evidence_example();
                let k = d.panel.context_drafts[0].key.clone();
                assert!(d.submit_draft(&k).is_err());
                d.put(&format!("record_original/{k}/0"), "true");
                d.put(&format!("record_include/{k}/1"), "false");
                assert!(d.submit_draft(&k).is_err());
                d.put(&format!("record_include/{k}/1"), "true");
                d.data.agents[0]
                    .settings
                    .policy
                    .context_rights
                    .insert("people".into(), vec![]);
                assert!(d.submit_draft(&k).is_err());
                d.data.agents[0].settings.policy.context_rights.clear();
                d.family_review(Action::Draft(k)).unwrap();
                assert_eq!(d.data.ext.contexts[0].text, "[]");
                assert!(d.data.ext.family_reviews[0].pending("people"));
                assert!(d.panel.context_drafts.is_empty());
            })
            .unwrap();
    }
}
