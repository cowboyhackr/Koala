//! Reviewed people and relationships are separate from the private working graph.
use super::*;
pub mod drafts;
use context_records::{pre, rows};
use panels::{Operation::*, bar, op};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use widgets::*;

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    #[serde(rename = "versionId")]
    version: u64,
    #[serde(default)]
    offset: usize,
    quote: String,
    #[serde(default)]
    original: bool,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Review {
    id: String,
    context: String,
    agent: String,
    record: Value,
    evidence: Vec<Reference>,
    urls: Vec<String>,
    at: i64,
    decision: String,
    version: u64,
    people_version: u64,
}
impl Review {
    pub fn pending(&self, collection: &str) -> bool {
        self.context == collection && self.decision.is_empty()
    }
}
fn date(s: &str) -> Result<time::Date> {
    let full = if s.len() == 4 {
        format!("{s}-01-01")
    } else {
        s.to_string()
    };
    if !matches!(s.len(), 4 | 10) || !s.bytes().all(|c| c.is_ascii_digit() || c == b'-') {
        return Err("Use YYYY or YYYY-MM-DD.".into());
    }
    let format = time::format_description::parse_borrowed::<2>("[year]-[month]-[day]")
        .map_err(|e| e.to_string())?;
    time::Date::parse(&full, &format)
        .ok()
        .filter(|d| d.year() > 0)
        .ok_or_else(|| "Check the date.".into())
}
fn clean(kind: &str, r: &Value) -> Result<Value> {
    let id = context_records::row_id(r)?;
    if kind == "people" {
        let name = r["name"]
            .as_str()
            .map(str::trim)
            .filter(|s| {
                !s.is_empty()
                    && s.chars().count() <= 120
                    && s.chars().all(|c| c.is_alphabetic() || " .’'-".contains(c))
            })
            .ok_or("Check the name.")?;
        let mut data = json!({"id":id,"name":name});
        let mut birth = None;
        for k in ["birth", "death"] {
            if !r[k].is_null() {
                let value = date(r[k].as_str().ok_or("Check the date.")?)?;
                if birth.is_some_and(|d| value < d) {
                    return Err("Check the date order.".into());
                }
                birth = Some(value);
                data[k] = r[k].clone();
            }
        }
        Ok(data)
    } else {
        if kind != "relationships"
            || !["subject", "object"]
                .iter()
                .all(|k| r[*k].as_str().is_some_and(context_records::key))
            || r["object"] == r["subject"]
            || !matches!(r["role"].as_str(), Some("spouse" | "parent" | "sibling"))
        {
            return Err("Check the relationship.".into());
        }
        Ok(json!({"id":id,"subject":r["subject"],"role":r["role"],"object":r["object"]}))
    }
}
impl ContextRecord {
    pub fn family(&self) -> bool {
        matches!(self.kind.as_str(), "people" | "relationships")
    }
    pub fn check_family_rows(&self, items: &[Value]) -> Result<()> {
        if self.family() {
            if !self.agent.is_empty() || (self.kind == "relationships") == self.people.is_empty() {
                return Err("Use shared family contexts and link relationships to people.".into());
            }
            for item in items {
                if clean(&self.kind, item)? != *item {
                    return Err("Check the family record fields.".into());
                }
            }
        } else if !self.people.is_empty() {
            return Err("Only relationships can link a people context.".into());
        }
        Ok(())
    }
    pub fn linked_people<'a>(&self, all: &'a [ContextRecord]) -> Result<&'a ContextRecord> {
        all.iter()
            .find(|p| {
                p.kind == "people"
                    && p.id == self.people
                    && (!p.archived || self.archived)
                    && p.agent.is_empty()
            })
            .ok_or_else(|| "Select a shared people context.".into())
    }
    pub fn check_endpoints(&self, all: &[ContextRecord], items: &[Value]) -> Result<u64> {
        if self.kind != "relationships" {
            return Ok(0);
        }
        let people = self.linked_people(all)?;
        let saved = rows(&people.text)?;
        for r in items {
            if !["subject", "object"]
                .iter()
                .all(|k| saved.iter().any(|p| p["id"] == r[*k]))
            {
                return Err("Confirm both people first.".into());
            }
        }
        Ok(people.revision)
    }
    pub fn grant_ok(&self, p: &Policy) -> bool {
        !self.family()
            || (self.people.is_empty() || p.contexts.contains(&self.people))
                && p.context_rights
                    .get(&self.id)
                    .is_none_or(|rights| rights.iter().all(|r| r == "propose"))
    }
}
fn site(s: &str) -> Result<String> {
    let url = url::Url::parse(s).map_err(|_| "Check the evidence URL.")?;
    if !matches!(url.scheme(), "https" | "http")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("Choose a public evidence URL.".into());
    }
    let host = url
        .host_str()
        .ok_or("Check the evidence site.")?
        .trim_end_matches('.')
        .trim_start_matches("www.")
        .to_lowercase();
    if host.is_empty() {
        return Err("Check the evidence site.".into());
    }
    Ok(host)
}
fn independent(evidence: &[Reference], urls: &[String]) -> Result<()> {
    if !(2..=10).contains(&evidence.len())
        || evidence.len() != urls.len()
        || !evidence.iter().any(|r| r.original)
        || evidence
            .iter()
            .any(|r| r.version == 0 || r.quote.trim().chars().count() < 12 || r.quote.len() > 8000)
        || urls
            .iter()
            .map(|url| site(url))
            .collect::<Result<BTreeSet<_>>>()?
            .len()
            < 2
    {
        return Err("Use two independent sites, an original record and exact quotations of at least 12 characters.".into());
    }
    Ok(())
}
impl Store {
    fn pages_for<'a>(&'a self, owner: &'a str) -> impl Iterator<Item = &'a Value> {
        self.chats
            .iter()
            .filter(move |c| !owner.is_empty() && c.agent == owner)
            .flat_map(crawler::scoped_events)
            .flat_map(crawler::pages)
    }
    fn verify_sources(&self, agent: &str, refs: &[Reference]) -> Result<Vec<String>> {
        if !(2..=10).contains(&refs.len()) {
            return Err("Select 2 to 10 citations.".into());
        }
        let mut urls = vec![String::new(); refs.len()];
        for page in self.pages_for(agent) {
            let version = crawler::version_id(page);
            for (i, r) in refs
                .iter()
                .enumerate()
                .filter(|(_, r)| r.version == version)
            {
                let text = page["text"].as_str().unwrap_or_default();
                if r.offset <= text.len()
                    && text
                        .chars()
                        .skip(r.offset)
                        .take(64000)
                        .collect::<String>()
                        .contains(&r.quote)
                {
                    urls[i] = page["url"].as_str().unwrap_or_default().to_owned()
                }
            }
            if urls.iter().all(|v| !v.is_empty()) {
                break;
            }
        }
        if urls.iter().any(|v| v.is_empty()) {
            return Err("Quotation missing from this agent’s source version.".into());
        }
        independent(refs, &urls)?;
        Ok(urls)
    }
    pub fn check_dependents(&self, c: &ContextRecord, target: Option<&str>) -> Result<()> {
        if c.kind != "people" {
            return Ok(());
        }
        for relation in self
            .ext
            .contexts
            .iter()
            .filter(|r| (!r.archived || target.is_some()) && r.people == c.id)
        {
            if target.is_none()
                || rows(&relation.text)?
                    .iter()
                    .any(|r| target.is_some_and(|k| r["subject"] == k || r["object"] == k))
            {
                return Err(
                    "Remove dependent relationships first. Check archived contexts too.".into(),
                );
            }
        }
        Ok(())
    }
    pub(crate) fn approved_for_preview(
        &self,
        source: &str,
        context: &ContextRecord,
    ) -> Result<Vec<Value>> {
        let mut approved = std::collections::BTreeMap::new();
        for r in self.ext.family_reviews.iter().filter(|r| {
            r.context == context.id
                && r.decision == "approved"
                && r.agent == source
                && (2..=context.revision).contains(&r.version)
        }) {
            approved.insert(context_records::row_id(&r.record)?, &r.record);
        }
        let current = rows(&context.text)?;
        context.check_family_rows(&current)?;
        Ok(current
            .into_iter()
            .filter(|row| {
                row["id"]
                    .as_str()
                    .and_then(|id| approved.get(id))
                    .is_some_and(|saved| *saved == row)
            })
            .collect())
    }
    fn verify_family(
        &self,
        agent: &str,
        c: &ContextRecord,
        record: &Value,
        refs: &[Reference],
    ) -> Result<(Vec<String>, u64)> {
        let a = self
            .agents
            .iter()
            .find(|a| a.id == agent && a.settings.kind == "Research")
            .ok_or("Select a research agent.")?;
        if !c.family()
            || !c.visible_to(agent)
            || !c.grant_ok(&a.settings.policy)
            || !contexts::permits(&a.settings.policy, &c.id, "propose")
        {
            return Err("Grant this research agent access to propose records.".into());
        }
        if rows(&c.text)?.iter().any(|r| r["id"] == record["id"]) {
            return Err("Record ID already in use.".into());
        }
        let version = c.check_endpoints(&self.ext.contexts, std::slice::from_ref(record))?;
        Ok((self.verify_sources(agent, refs)?, version))
    }
    pub fn propose_family(&mut self, agent: &str, input: &Value) -> Result<Value> {
        let c = self
            .ext
            .contexts
            .iter()
            .find(|c| c.id == input["context"] && !c.archived)
            .ok_or("Choose a current context.")?;
        if !c.family()
            || input["revision"] != c.revision
            || input["action"] != "propose"
            || input.as_object().is_none_or(|o| {
                o.keys().any(|k| {
                    !matches!(
                        k.as_str(),
                        "tool" | "action" | "record" | "evidence" | "revision" | "context"
                    )
                })
            })
        {
            return Err("Propose a record with evidence for the current context revision.".into());
        }
        let record = clean(&c.kind, &input["record"])?;
        if self
            .ext
            .family_reviews
            .iter()
            .any(|r| r.pending(&c.id) && r.record["id"] == record["id"])
        {
            return Err("This record is awaiting review.".into());
        }
        let evidence: Vec<Reference> = serde_json::from_value(input["evidence"].clone())
            .map_err(|_| "Check the citation fields.")?;
        let (urls, people_version) = self.verify_family(agent, c, &record, &evidence)?;
        let key = id();
        self.ext.family_reviews.push(Review {
            id: key.clone(),
            context: c.id.clone(),
            agent: agent.into(),
            record,
            evidence,
            urls,
            at: now(),
            decision: String::new(),
            version: 0,
            people_version,
        });
        Ok(json!({"proposal":key,"context":c.id,"revision":c.revision,"status":"awaiting-review"}))
    }
    fn decide_family(
        &mut self,
        context: &str,
        proposal: &str,
        approve: bool,
        verified: bool,
    ) -> Result<()> {
        let i = self
            .ext
            .family_reviews
            .iter()
            .position(|r| r.id == proposal && r.pending(context))
            .ok_or("Proposal unavailable.")?;
        if !approve {
            self.ext.family_reviews[i].decision = "rejected".into();
            return Ok(());
        }
        if !verified {
            return Err("Verify the sources, identities, facts and conflicts.".into());
        }
        let r = &self.ext.family_reviews[i];
        let n = self
            .ext
            .contexts
            .iter()
            .position(|c| c.id == context && !c.archived)
            .ok_or("Context unavailable.")?;
        let c = &self.ext.contexts[n];
        let (urls, version) = self.verify_family(&r.agent, c, &r.record, &r.evidence)?;
        if version != r.people_version || urls != r.urls {
            return Err("The people or sources changed. Submit a new proposal.".into());
        }
        let mut data = rows(&c.text)?;
        data.push(clean(&c.kind, &r.record)?);
        let growth = crate::tree_preview::Growth::before_approval(self, &r.agent);
        let c = &mut self.ext.contexts[n];
        let rev = c.replace(Value::Array(data).to_string(), None)?;
        self.ext.history.push(rev);
        self.ext.family_reviews[i].version = c.revision;
        self.ext.family_reviews[i].decision = "approved".into();
        growth.finish(self);
        self.queue_context(context, "", None);
        Ok(())
    }
}

impl Review {
    pub fn details(&self) -> Value {
        let evidence=self.evidence.iter().zip(&self.urls).map(|(r,url)|json!({"url":url,"versionId":r.version,"offset":r.offset,"quote":r.quote,"original":r.original})).collect::<Vec<_>>();
        json!({"id":self.id,"agent":self.agent,"context":self.context,"record":self.record,"evidence":evidence,"at":self.at.saturating_mul(1000)})
    }
    pub fn published(&self, key: &str, version: u64) -> bool {
        self.context == key && self.decision == "approved" && self.version == version
    }
}
pub fn import_reviews(
    all: &[ContextRecord],
    ids: &std::collections::HashMap<String, String>,
    proofs: &mut [Review],
) -> Result<()> {
    let mut versions = BTreeSet::new();
    for proof in proofs.iter_mut() {
        proof.context = ids
            .get(&proof.context)
            .ok_or("Unknown evidence context.")?
            .clone();
        let c = all
            .iter()
            .find(|c| c.id == proof.context && c.family())
            .ok_or("Missing family context.")?;
        if clean(&c.kind, &proof.record)? != proof.record
            || proof.agent.is_empty()
            || !matches!(proof.decision.as_str(), "" | "rejected" | "approved")
            || proof.version > c.revision
            || (proof.version > 0) != (proof.decision == "approved")
            || proof.version > 0 && !versions.insert((c.id.clone(), proof.version))
        {
            return Err("Invalid family proof.".into());
        }
        independent(&proof.evidence, &proof.urls)?;
        proof.id = id();
    }
    for c in all.iter().filter(|c| c.family()) {
        let items = rows(&c.text)?;
        if !c.archived {
            c.check_endpoints(all, &items)?;
        } else if c.kind == "relationships" {
            c.linked_people(all)?;
        }
        for item in items {
            if !proofs
                .iter()
                .any(|p| p.context == c.id && p.decision == "approved" && p.record == item)
            {
                return Err("Missing approval in family backup.".into());
            }
        }
    }
    Ok(())
}
#[derive(Clone, Debug)]
pub enum Action {
    Browse,
    Select(usize),
    More,
    Submit,
    Decide(String, bool),
    Draft(String),
}
fn command(a: Action) -> Cmd {
    op(FamilyReview(a))
}
impl Store {
    fn options(&self, owner: &str) -> Vec<Value> {
        let Some(lib) = self.ext.families.get(owner) else {
            return vec![];
        };
        let mut index = std::collections::BTreeMap::<&str, Vec<&Value>>::new();
        for page in self.pages_for(owner) {
            if let Some(url) = page["url"].as_str() {
                index.entry(url).or_default().push(page)
            }
        }
        let mut records = Vec::new();
        let mut emit = |id: &str, source: &str, quote: &str, mut record: Value| {
            if quote.trim().chars().count() < 12 || quote.len() > 8000 {
                return;
            }
            let Some((page, pos)) = index.get(source).and_then(|pages| {
                pages.iter().find_map(|p| {
                    let text = p["text"].as_str()?;
                    let pos = text.find(quote)?;
                    Some((*p, text[..pos].chars().count()))
                })
            }) else {
                return;
            };
            record["id"] = json!(id);
            record["title"] = page["title"].clone();
            record["url"] = json!(source);
            record["quote"] = json!(quote);
            record["offset"] = json!(pos);
            record["versionId"] = json!(crawler::version_id(page));
            records.push(record);
        };
        for (id, p) in &lib.people {
            emit(id, &p.source, &p.quote, json!({"name":p.name}))
        }
        for (id, p) in &lib.links {
            emit(
                id,
                &p.source,
                &p.quote,
                json!({"subject":p.from,"object":p.to,"role":p.kind}),
            )
        }
        for (id, p) in &lib.citations {
            if p.stance == "supports" && p.decision != "dismissed" {
                emit(id, &p.source, &p.quote, json!({"target":p.target}))
            }
        }
        for (id, p) in &lib.findings {
            emit(id, &p.source, &p.quote, json!({"finding":p.text}))
        }
        records
    }
}
impl Desktop {
    pub fn reset_citations(&mut self) {
        self.form.remove("record_choices");
        self.form.remove("record_count");
        let initial = json!([{"versionId":0,"quote":"","original":true},{"versionId":0,"quote":"","original":false}]);
        self.put(
            "record_proof",
            serde_json::to_string_pretty(&initial).unwrap(),
        );
    }
    pub fn load_research_fields(&mut self, c: &ContextRecord) {
        if !c.family() {
            return;
        }
        let example = if c.kind == "people" {
            json!({"id":"","name":""})
        } else {
            json!({"id":"","subject":"","role":"parent","object":""})
        };
        self.put(
            "record_entry",
            serde_json::to_string_pretty(&example).unwrap(),
        );
        let agent = self
            .data
            .agents
            .iter()
            .filter(|a| a.settings.kind == "Research")
            .min_by_key(|a| !contexts::permits(&a.settings.policy, &c.id, "propose"));
        if let Some(a) = agent {
            self.put("record_research", a.id.clone())
        }
        self.reset_citations();
    }
    pub fn family_review(&mut self, action: Action) -> Result<()> {
        let key = self.get("record_picker").to_owned();
        let c = self
            .data
            .ext
            .contexts
            .iter()
            .find(|c| c.id == key && !c.archived)
            .ok_or("Context unavailable.")?;
        if self.view != View::Contexts || (!c.family() && c.agent.is_empty()) {
            return Err("Select a research context.".into());
        }
        let owner = if c.family() {
            self.get("record_research")
        } else {
            &c.agent
        }
        .to_owned();
        match action {
            Action::Draft(hash) => self.submit_draft(&hash)?,
            Action::Browse => {
                if owner.is_empty() {
                    return Err("Choose a research agent.".into());
                }
                let list = self.data.options(&owner);
                if list.is_empty() {
                    return Err("No research with saved quotations.".into());
                }
                self.put("record_count", "20");
                self.put("record_choices", Value::Array(list).to_string());
                return Ok(());
            }
            Action::More => {
                let n = self.get("record_count").parse::<usize>().unwrap_or(20);
                self.put("record_count", n.saturating_add(20).to_string());
                return Ok(());
            }
            Action::Select(i) => {
                let candidates: Vec<Value> = serde_json::from_str(self.get("record_choices"))
                    .map_err(|_| "Select research again.")?;
                let item = candidates.get(i).ok_or("Research record unavailable.")?;
                if !self.data.options(&owner).contains(item) {
                    return Err("Research changed. Select research again.".into());
                }
                if c.family() {
                    let mut refs: Vec<Reference> = serde_json::from_str(self.get("record_proof"))
                        .map_err(|_| "Check the citations.")?;
                    let r = refs
                        .iter_mut()
                        .find(|r| r.version == 0)
                        .ok_or("Add an empty citation.")?;
                    *r = Reference {
                        version: item["versionId"].as_u64().unwrap_or_default(),
                        offset: item["offset"].as_u64().unwrap_or_default() as usize,
                        quote: item["quote"].as_str().unwrap_or_default().into(),
                        original: false,
                    };
                    if c.kind == "people"
                        && item["name"].is_string()
                        && serde_json::from_str::<Value>(self.get("record_entry"))
                            .is_ok_and(|v| v["name"] == "" && v["id"] == "")
                    {
                        self.put(
                            "record_entry",
                            serde_json::to_string_pretty(&json!({"id":"","name":item["name"]}))
                                .unwrap(),
                        );
                    }
                    self.put("record_proof", serde_json::to_string_pretty(&refs).unwrap());
                } else {
                    self.put(
                        "record_entry",
                        serde_json::to_string_pretty(
                            &json!({"id":format!("import-{}",id()),"source":item}),
                        )
                        .unwrap(),
                    );
                }
                self.form.remove("record_choices");
                return Ok(());
            }
            Action::Submit => {
                let record: Value = serde_json::from_str(self.get("record_entry"))
                    .map_err(|_| "Check the record JSON.")?;
                let proof: Value = serde_json::from_str(self.get("record_proof"))
                    .map_err(|_| "Check the citation JSON.")?;
                let revision = self
                    .get("record_version")
                    .parse::<u64>()
                    .map_err(|_| "Choose the context again.")?;
                self.data.propose_family(&owner,&json!({"context":key,"action":"propose","record":record,"evidence":proof,"revision":revision}))?;
                self.panel.section = "Review".into();
            }
            Action::Decide(proposal, approve) => {
                self.data.decide_family(
                    &key,
                    &proposal,
                    approve,
                    self.yes(&format!("record_verify/{proposal}")),
                )?;
            }
        }
        self.load_context(&key);
        self.panel.sheet_scroll = ScrollHandle::new();
        self.persist();
        Ok(())
    }

    pub fn record_sources(&self, c: &ContextRecord, cx: &mut Context<Self>) -> Div {
        let mut section = col().flex_none().gap(px(24.));
        if c.family() {
            section = section
                .child(
                    self.combo(
                        "record_research",
                        "Research agent",
                        self.get("record_research"),
                        self.data
                            .agents
                            .iter()
                            .filter(|a| a.settings.kind == "Research")
                            .map(|a| (a.id.clone(), a.settings.name.clone()))
                            .collect(),
                        cx,
                    ),
                )
                .child(self.field("record_proof", "Citations", 154., cx));
        }
        section = section.child(
            bar()
                .gap(px(12.))
                .child(self.context_button("Select research", command(Action::Browse), cx))
                .when(c.family(), |d| {
                    d.child(self.context_button("Propose", command(Action::Submit), cx))
                }),
        );
        if let Ok(records) = serde_json::from_str::<Vec<Value>>(self.get("record_choices")) {
            let n = self.get("record_count").parse::<usize>().unwrap_or(20);
            for (i, item) in records.iter().take(n).enumerate() {
                section = section
                    .child(pre(item))
                    .child(bar().child(self.context_button(
                        "Select",
                        command(Action::Select(i)),
                        cx,
                    )));
            }
            if n < records.len() {
                section = section.child(bar().child(self.context_button(
                    "More",
                    command(Action::More),
                    cx,
                )))
            }
        }
        section
    }
    pub fn family_proposals(&self, c: &ContextRecord, cx: &mut Context<Self>) -> Div {
        let mut section = col().flex_none().gap(px(16.));
        section = self.draft_list(section, cx);
        let mut count = self.panel.context_drafts.len();
        for r in self
            .data
            .ext
            .family_reviews
            .iter()
            .filter(|r| r.pending(&c.id))
        {
            let k = format!("record_verify/{}", r.id);
            count += 1;
            section=section.child(pre(&r.details()).mt(px(8.)))
                .child(self.check(&k,"I verified independent sources, an original record, identities and each fact. No conflicts remain.",self.yes(&k),cx))
                .child(bar().gap(px(12.))
                    .child(self.context_button("Approve",command(Action::Decide(r.id.clone(),true)),cx))
                    .child(self.context_button("Reject",command(Action::Decide(r.id.clone(),false)),cx)));
        }
        if count == 0 {
            section = section.child(div().py(px(14.)).text_size(px(14.)).child(
                if c.kind == "people" {
                    "No proposals with evidence from two sites."
                } else {
                    "No proposals. Confirm both people before submitting a relationship."
                },
            ));
        }
        section
    }
}

#[cfg(any(test, feature = "snapshots"))]
pub fn fixture() -> (Store, Value) {
    let mut s = Store::default();
    let mut a = Agent {
        id: "archive".into(),
        name: "Archive".into(),
        instructions: "Review the saved documents.".into(),
        kind: "Research".into(),
        tools: vec!["context_record".into()],
        ..Default::default()
    };
    a.policy.contexts = vec!["people".into(), "links".into()];
    a.policy.record_limit = 8000;
    s.new_chat(String::new(), a.id.clone());
    s.agents.push(a.into());
    for (key, kind, people) in [
        ("people", "people", ""),
        ("links", "relationships", "people"),
    ] {
        s.ext.contexts.push(ContextRecord {
            id: key.into(),
            name: key.into(),
            kind: kind.into(),
            people: people.into(),
            text: "[]".into(),
            revision: 1,
            saved: 1700000000,
            ..Default::default()
        });
    }
    let mut refs = vec![];
    for (n, url) in [
        "https://records.example.org/volume",
        "https://museum.example.net/archive",
        "https://www.records.example.org/index",
    ]
    .iter()
    .enumerate()
    {
        let text = format!("Morgan Reed in volume {}", n + 1);
        let page = json!({"url":url,"text":text});
        refs.push(json!({"versionId":crawler::version_id(&page),"quote":text,"original":n==0}));
        s.chats[0]
            .events
            .push(json!({"action":{"tool":"open_page"},"result":page}));
    }
    (
        s,
        json!({"action":"propose","tool":"context_record","context":"people","revision":1,"record":{"id":"person-1","name":"Morgan Reed"},"evidence":refs}),
    )
}
#[cfg(test)]
mod tests {
    use super::{Store, Value, clean, contexts, fixture, json, rows};
    #[test]
    fn roles_and_dates_must_describe_a_valid_record() {
        for d in ["2001-02-29", "2025-14-01", "2025-11-00", "0000"] {
            assert!(clean("people", &json!({"id":"a","name":"Taylor","birth":d})).is_err());
        }
        let v = json!({"id":"person","name":"Taylor Lee","birth":"2000-02-29","death":"2060"});
        assert_eq!(clean("people", &v).unwrap(), v);
        assert!(
            clean(
                "relationships",
                &json!({"id":"rel","role":"parent","subject":"one","object":"one"})
            )
            .is_err()
        );
    }
    #[test]
    fn family_approval_rechecks_sources_ownership_and_current_permissions() {
        let (mut s, mut input) = fixture();
        let run = s.current.clone();
        let extra = input["evidence"].as_array_mut().unwrap().pop().unwrap();
        let mut wrong = input.clone();
        wrong["evidence"][1] = extra;
        assert!(s.context_action(&run, &wrong).is_err());
        wrong = input.clone();
        wrong["evidence"][1]["quote"] = json!("A different quotation.");
        assert!(s.context_action(&run, &wrong).is_err());
        wrong = input.clone();
        wrong["evidence"][0]["original"] = json!(false);
        assert!(s.context_action(&run, &wrong).is_err());
        wrong = input.clone();
        wrong["action"] = json!("append");
        assert!(s.context_action(&run, &wrong).is_err());
        s.chats[0].events[0]["agent"] = json!("another");
        assert!(s.context_action(&run, &input).is_err());
        s.chats[0].events[0]["agent"] = json!("archive");
        let proposal = s.context_action(&run, &input).unwrap();
        assert!(s.context_action(&run, &input).is_err());
        let key = proposal["proposal"].as_str().unwrap();
        assert!(s.context_action(&run,&json!({"tool":"context_record","context":"people","revision":1,"action":"approve","id":key})).is_err());
        let scope = s.scoped(&s.chats[0]).unwrap();
        assert!(contexts::direct(&scope, &input).unwrap());
        assert!(
            contexts::direct(
                &scope,
                &json!({"context":"people","revision":1,"action":"delete","id":"person-1"})
            )
            .is_err()
        );
        assert!(s.decide_family("people", key, true, false).is_err());
        let saved = s.chats[0].events.remove(1);
        assert!(s.decide_family("people", key, true, true).is_err());
        s.chats[0].events.insert(1, saved);
        s.agents[0]
            .settings
            .policy
            .context_rights
            .insert("people".into(), vec![]);
        assert!(s.decide_family("people", key, true, true).is_err());
        s.agents[0].settings.policy.context_rights.clear();
        assert_eq!(s.ext.contexts[0].text, "[]");
        assert!(contexts::propose(&s.scoped(&s.chats[0]).unwrap().grants, &input).is_err());
        s.decide_family("people", key, true, true).unwrap();
        assert!(s.decide_family("people", key, true, true).is_err());
        assert_eq!(rows(&s.ext.contexts[0].text).unwrap().len(), 1);
    }
    #[test]
    fn only_approved_matching_records_can_update_a_linked_preview() {
        let (mut s, mut input) = fixture();
        let (builder, c) = crate::tree_preview::sample();
        let mut builder = builder.agents[1].clone();
        let p = &mut builder.settings.policy;
        p.upstream = vec!["archive".into()];
        p.contexts = vec!["people".into(), "links".into()];
        p.context_rights = p
            .contexts
            .iter()
            .map(|id| (id.clone(), Vec::new()))
            .collect();
        s.agents.push(builder);
        input["evidence"].as_array_mut().unwrap().pop();
        let mut link = input.clone();
        link["context"] = json!("links");
        link["record"] = json!({"id":"rel","subject":"one","role":"parent","object":"two"});
        let run = s.current.clone();
        for (id, name) in [("one", "Morgan Reed"), ("two", "Jordan Reed")] {
            input["record"] =
                json!({"id":id,"name":name,"birth":if id=="one"{"1905-10-03"}else{"1932"}});
            input["revision"] = json!(s.ext.contexts[0].revision);
            let result = s.context_action(&run, &input).unwrap();
            s.decide_family("people", result["proposal"].as_str().unwrap(), true, true)
                .unwrap();
        }
        let result = s.context_action(&run, &link).unwrap();
        assert!(s.request(&c).is_err());
        s.decide_family("links", result["proposal"].as_str().unwrap(), true, true)
            .unwrap();
        assert_eq!(s.ext.queue, vec![c.agent.clone()]);
        let scope = s.scoped(&c).unwrap();
        let tree = &scope.grants.private_tree.as_ref().unwrap().1;
        assert_eq!(tree["people"][0]["year"], "1905");
        assert_eq!(tree["people"][1]["status"], "confirmed");
        assert_eq!(tree["links"][0]["status"], "confirmed");
        assert_eq!(tree["links"][0]["to"], tree["people"][0]["id"]);
        assert!(!tree.to_string().contains("1905-10"));
        assert!(!s.request(&c).unwrap().to_string().contains("Morgan"));
        assert!(
            s.ext
                .families
                .get("archive")
                .is_none_or(|l| l.people.is_empty())
        );
        s.ext.family_reviews[0].agent = "someone-else".into();
        assert!(s.scoped(&c).is_err());
        s.ext.family_reviews[0].agent = "archive".into();
        s.ext.contexts[0].text = s.ext.contexts[0].text.replace("Morgan", "New");
        assert!(s.scoped(&c).is_err());
    }
    #[test]
    fn family_links_cannot_outlive_people_or_bypass_review_on_restore() {
        let (mut s, mut input) = fixture();
        input["evidence"].as_array_mut().unwrap().pop();
        let mut relation = input.clone();
        relation["context"] = json!("links");
        relation["record"] = json!({"id":"link","subject":"a","object":"b","role":"spouse"});
        let run = s.current.clone();
        assert!(s.context_action(&run, &relation).is_err());
        for (id, name) in [("a", "Morgan Reed"), ("b", "Jordan Reed")] {
            input["record"] = json!({"id":id,"name":name});
            input["revision"] = json!(s.ext.contexts[0].revision);
            let p = s.context_action(&run, &input).unwrap();
            s.decide_family("people", p["proposal"].as_str().unwrap(), true, true)
                .unwrap();
        }
        let p = s.context_action(&run, &relation).unwrap();
        s.decide_family("links", p["proposal"].as_str().unwrap(), true, true)
            .unwrap();
        assert!(s.check_dependents(&s.ext.contexts[0], Some("b")).is_err());
        assert!(s.check_dependents(&s.ext.contexts[0], None).is_err());
        let mut a = s.agents[0].agent();
        a.policy.contexts.remove(0);
        assert!(a.policy.check(&a, &s).is_err());
        a.policy.contexts.push("people".into());
        a.policy
            .context_rights
            .insert("people".into(), vec!["approve".into()]);
        assert!(a.policy.check(&a, &s).is_err());
        let mut backup = json!({"contexts":s.ext.contexts,"proofs":s.ext.family_reviews,"history":s.ext.history});
        let mut copy = Store::default();
        copy.import_contexts(backup.to_string().as_bytes()).unwrap();
        assert_ne!(copy.ext.contexts[0].id, "people");
        assert_eq!(copy.ext.contexts[1].people, copy.ext.contexts[0].id);
        assert!(copy.ext.family_reviews[2].published(&copy.ext.contexts[1].id, 2));
        backup["proofs"] = Value::Array(vec![]);
        assert!(copy.import_contexts(backup.to_string().as_bytes()).is_err());
        assert_eq!(copy.ext.contexts.len(), 2);
    }
}
