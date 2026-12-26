// An authorized projection for the private website. Never serialize the
// research database, source text, free-form notes or model markup here.
use crate::{family::Plan, research::Library, store::*};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

const TEMPLATE: &str = include_str!("../../preview-tree.html");
const COMPACT: &str = "header{flex-wrap:wrap;gap:10px}main,aside,#canvas,.entry span{min-width:0}h1{white-space:normal}button{overflow-wrap:anywhere}small{color:#414b46}.entry{height:auto}#tools{flex-wrap:wrap;max-width:100%}.card{min-height:110px}";

// Shared contexts can establish the source/consumer relationship, but their
// raw rows never form part of a private builder's model request.
pub fn check_inputs(data: &Store, policy: &crate::capabilities::Policy) -> Result<()> {
    let [source] = policy.upstream.as_slice() else {
        return Err("Choose one Research output.".into());
    };
    let agent = data
        .agents
        .iter()
        .find(|a| a.id == *source && a.settings.kind == "Research")
        .ok_or("Choose an available Research output.")?;
    // Direct source-only grants predate typed contexts.
    if policy.contexts.is_empty() {
        return Ok(());
    }
    let paired = policy.contexts.len() == 2
        && data.ext.contexts.iter().any(|c| {
            c.kind == "relationships"
                && !c.archived
                && policy.contexts.contains(&c.id)
                && policy.contexts.contains(&c.people)
                && c.linked_people(&data.ext.contexts).is_ok()
        });
    if !paired
        || !policy.contexts.iter().all(|k| {
            policy.context_rights.get(k).is_some_and(Vec::is_empty)
                && crate::contexts::permits(&agent.settings.policy, k, "propose")
        })
    {
        return Err("Select read-only access to a linked people and relationships pair where the research agent can propose records.".into());
    }
    Ok(())
}
type Years = BTreeMap<String, BTreeSet<String>>;

// Only saved, version-matched birth_year claims for the same subject qualify.
// Never parse possible years from notes, aliases or arbitrary passages.
fn birth_years(data: &Store, source: &str, lib: &Library) -> Years {
    use crate::research_plan::{Records, graph_id, restore};
    let mut records = Records::new();
    for chat in data
        .chats
        .iter()
        .filter(|c| !source.is_empty() && c.agent == source)
    {
        for event in crate::crawler::scoped_events(chat) {
            restore(&mut records, event);
        }
    }
    let mut years = Years::new();
    for claim in records
        .values()
        .filter(|r| r["action"] == "claim" && r["property"] == "birth_year")
    {
        let Some(year) = claim["value"]
            .as_str()
            .filter(|v| v.len() == 4 && *v != "0000" && v.bytes().all(|b| b.is_ascii_digit()))
        else {
            continue;
        };
        let key = graph_id(&claim["subject"]);
        let id = graph_id(&claim["key"]);
        let Some(finding) = lib.findings.get(&id) else {
            continue;
        };
        if lib.people.contains_key(&key)
            && lib
                .versions
                .get(&id)
                .is_some_and(|v| !v.is_empty() && claim["version"] == *v)
            && claim["quote"] == finding.quote
            && claim["url"] == finding.source
            && crate::research_plan::contains(&finding.quote, year)
        {
            years.entry(key).or_default().insert(year.into());
        }
    }
    years
}
fn merge_approved(
    data: &Store,
    policy: &crate::capabilities::Policy,
    source: &str,
    lib: &mut Library,
    years: &mut Years,
) -> Result<()> {
    use crate::research::{Person, Relationship};
    let links = data
        .ext
        .contexts
        .iter()
        .find(|c| policy.contexts.contains(&c.id) && !c.archived && c.kind == "relationships")
        .ok_or("Choose linked contexts.")?;
    let people = links.linked_people(&data.ext.contexts)?;
    let mut approved = BTreeSet::new();
    for row in data.approved_for_preview(source, people)? {
        let id = crate::context_records::row_id(&row)?;
        let name = row["name"].as_str().ok_or("Check the approved name.")?;
        let person = lib.people.entry(id.into()).or_insert_with(|| Person {
            name: name.into(),
            detail: String::new(),
            quote: String::new(),
            source: String::new(),
            confirmed: true,
        });
        if name != person.name {
            return Err(
                "Review the identity with a conflicting name before building the preview.".into(),
            );
        }
        approved.insert(id.to_string());
        person.confirmed = true;
        if let Some(year) = row["birth"].as_str().and_then(|v| v.get(..4)) {
            years.entry(id.into()).or_default().insert(year.into());
        }
    }
    for row in data.approved_for_preview(source, links)? {
        let id = crate::context_records::row_id(&row)?;
        let (Some(from), Some(to), Some(kind)) = (
            row["subject"].as_str(),
            row["object"].as_str(),
            row["role"].as_str(),
        ) else {
            continue;
        };
        if !approved.contains(from) || !approved.contains(to) {
            continue;
        }
        let link = lib.links.entry(id.into()).or_insert_with(|| Relationship {
            from: from.into(),
            to: to.into(),
            kind: kind.into(),
            source: String::new(),
            quote: String::new(),
            confirmed: true,
        });
        if crate::family_context::drafts::link(id, link).as_ref() != Some(&row) {
            return Err("Review conflicting relationship IDs before building the preview.".into());
        }
        link.confirmed = true;
    }
    Ok(())
}
// Keys used to detect growth never go into the page or a model request.
// Public p0, p1, ... identifiers can shift when a record is removed.
#[derive(Default)]
struct Visible {
    people: BTreeSet<String>,
    links: BTreeSet<(String, String, String)>,
}
impl Visible {
    fn read(data: &Store, policy: &crate::capabilities::Policy) -> Self {
        let mut keys = Self::default();
        if project(data, policy, Some(&mut keys)).is_err() {
            return Self::default();
        }
        keys
    }
    fn grew_from(&self, old: &Self) -> bool {
        !self.people.is_subset(&old.people) || !self.links.is_subset(&old.links)
    }
}

#[derive(Default)]
pub struct Growth(Vec<(String, Visible)>);
impl Growth {
    pub fn before(data: &Store, source: &str) -> Self {
        if data.paused_until > now() {
            return Self::default();
        }
        Self::before_approval(data, source)
    }
    // Preserve pending human approvals across a pause. The scheduler checks
    // the pause and current grants before it consumes an update.
    pub fn before_approval(data: &Store, source: &str) -> Self {
        if source.is_empty() {
            return Self::default();
        }
        Self(
            data.agents
                .iter()
                .filter_map(|a| {
                    let p = &a.settings.policy;
                    (p.update_preview
                        && p.private_tree
                        && p.upstream.iter().any(|k| k == source)
                        && !data.ext.queue.contains(&a.id)
                        && check_inputs(data, p).is_ok())
                    .then(|| (a.id.clone(), Visible::read(data, p)))
                })
                .collect(),
        )
    }
    pub fn finish(self, data: &mut Store) {
        for (id, old) in self.0 {
            if !data.ext.queue.contains(&id)
                && data.agents.iter().any(|a| {
                    let p = &a.settings.policy;
                    a.id == id
                        && p.private_tree
                        && p.update_preview
                        && Visible::read(data, p).grew_from(&old)
                })
            {
                data.ext.queue.push(id);
            }
        }
    }
}
pub fn for_builder(data: &Store, policy: &crate::capabilities::Policy) -> Result<Value> {
    project(data, policy, None)
}
fn project(
    data: &Store,
    policy: &crate::capabilities::Policy,
    visible: Option<&mut Visible>,
) -> Result<Value> {
    check_inputs(data, policy)?;
    let source = &policy.upstream[0];
    let empty = Library::default();
    let lib = data.ext.families.get(source).unwrap_or(&empty);
    let mut years = birth_years(data, source, lib);
    let plan = data.ext.plans.get(source);
    if policy.contexts.is_empty() {
        return assemble(lib, plan, &years, visible);
    }
    let mut projection = lib.clone();
    merge_approved(data, policy, source, &mut projection, &mut years)?;
    assemble(&projection, plan, &years, visible)
}
#[cfg(test)]
pub(crate) fn snapshot(lib: &Library, plan: Option<&Plan>, years: &Years) -> Result<Value> {
    assemble(lib, plan, years, None)
}
fn assemble(
    lib: &Library,
    plan: Option<&Plan>,
    years: &Years,
    mut visible: Option<&mut Visible>,
) -> Result<Value> {
    let chosen = plan
        .filter(|p| p.has_root())
        .map(|p| {
            p.preview_root(lib, years)
                .ok_or("Check the research root and its saved links.")
        })
        .transpose()?;
    let disputed = |k: &str| years.get(k).is_some_and(|y| y.len() > 1);
    let conflicts = lib
        .citations
        .values()
        .filter(|c| c.stance == "contradicts" && c.decision != "dismissed")
        .map(|c| c.target.as_str())
        .collect::<BTreeSet<_>>();
    let mut graph = BTreeMap::<&str, Vec<(&str, i32)>>::new();
    let mut links = vec![];
    let ids = lib
        .people
        .keys()
        .filter(|id| {
            !conflicts.contains(id.as_str()) && (chosen == Some(id.as_str()) || !disputed(id))
        })
        .enumerate()
        .map(|(i, id)| (id.as_str(), format!("p{i}")))
        .collect::<BTreeMap<_, _>>();
    // Keep repeated evidence out of link counts. Child and parent have opposite directions.
    let mut edges = Vec::new();
    let mut keys = BTreeMap::new();
    let mut parents = BTreeMap::<_, BTreeSet<_>>::new();
    for (key, r) in &lib.links {
        let (from, to) = (r.from.as_str(), r.to.as_str());
        if from == to
            || conflicts.contains(key.as_str())
            || !ids.contains_key(from)
            || !ids.contains_key(to)
        {
            continue;
        }
        let kind = r.kind.trim().to_ascii_lowercase();
        let (role, delta) = match kind.trim_end_matches(" of").trim_end_matches("_of") {
            k @ ("parent" | "mother" | "father") => (k, 1),
            "child" | "son" | "daughter" => ("child", -1),
            "spouse" | "husband" | "wife" => ("spouse", 0),
            "brother" | "sister" | "sibling" => ("sibling", 0),
            "grandparent" => ("grandparent", 2),
            "grandchild" => ("grandchild", -2),
            k @ ("aunt" | "uncle") => (k, 1),
            k @ ("daughter-in-law" | "son-in-law" | "niece" | "nephew") => (k, -1),
            "parent-in-law" => ("parent-in-law", 1),
            "cousin" => ("cousin", 0),
            _ => continue,
        };
        let confirmed = r.confirmed && lib.people[from].confirmed && lib.people[to].confirmed;
        if matches!(role, "mother" | "father") {
            parents
                .entry((to, role.to_owned()))
                .or_default()
                .insert(from);
        }
        let key = match role {
            "mother" | "father" | "parent" => (from, to, "parent"),
            "child" => (to, from, "parent"),
            "spouse" | "sibling" if from > to => (to, from, role),
            _ => (from, to, role),
        };
        let i = *keys
            .entry((key.0, key.1, key.2.to_string()))
            .or_insert(edges.len());
        if i == edges.len() {
            edges.push((from, to, role.to_string(), delta, confirmed));
        } else {
            let edge = &mut edges[i];
            edge.4 |= confirmed;
            if matches!(role, "mother" | "father") && matches!(edge.2.as_str(), "child" | "parent")
            {
                *edge = (from, to, role.to_string(), delta, edge.4);
            }
        }
    }
    for (from, to, role, delta, confirmed) in edges {
        if parents
            .get(&(to, role.clone()))
            .is_some_and(|ids| ids.len() > 1)
        {
            continue;
        }
        graph.entry(from).or_default().push((to, -delta));
        graph.entry(to).or_default().push((from, delta));
        if let Some(keys) = visible.as_deref_mut() {
            let (a, b, kind) = match role.as_str() {
                "child" => (to, from, "parent"),
                "spouse" | "sibling" if from > to => (to, from, role.as_str()),
                _ => (from, to, role.as_str()),
            };
            keys.links
                .insert((a.to_owned(), kind.to_owned(), b.to_owned()));
            continue;
        }
        // In the website the role describes the target relative to the source.
        links.push(json!({"id":format!("e{}",links.len()),"from":ids[to],"to":ids[from],"role":role,"status":if confirmed{"confirmed"}else{"provisional"}}));
    }
    if graph.is_empty() {
        return Err("No family links are available for private preview.".into());
    }
    let root = if let Some(root) = chosen {
        if !ids.contains_key(root) {
            return Err("Check the research root and its saved links.".into());
        }
        root
    } else {
        graph
            .keys()
            .copied()
            .next()
            .ok_or("No family links are available for private preview.")?
    };
    if let Some(keys) = visible {
        keys.people.extend(ids.keys().map(|k| k.to_string()));
        return Ok(Value::Null);
    }
    let mut ranks = BTreeMap::new();
    for start in std::iter::once(root).chain(ids.keys().copied()) {
        let mut todo = VecDeque::from([(start, 0_i32)]);
        while let Some((key, level)) = todo.pop_front() {
            if ranks.contains_key(key) {
                continue;
            }
            ranks.insert(key, level);
            for (next, step) in graph.get(key).into_iter().flatten() {
                todo.push_back((*next, level + step));
            }
        }
    }
    let people = ranks
        .into_iter()
        .map(|(key, generation)| {
            let p = &lib.people[key];
            let status = if disputed(key) {
                "conflicting"
            } else if p.confirmed {
                "confirmed"
            } else {
                "provisional"
            };
            let mut entry =
                json!({"id":ids[key],"name":p.name,"status":status,"generation":generation});
            if let Some(year) = years
                .get(key)
                .filter(|v| v.len() == 1)
                .and_then(|v| v.first())
            {
                entry["year"] = json!(year);
            }
            entry
        })
        .collect::<Vec<_>>();
    Ok(json!({"root":ids[root],"people":people,"links":links}))
}
fn render(tree: &Value, theme: &str, compact: bool) -> Result<String> {
    let color = match theme {
        "forest" => "#174b3e",
        "indigo" => "#41477e",
        "clay" => "#88462e",
        _ => return Err("Choose forest, indigo or clay.".into()),
    };
    let html = TEMPLATE
        .replace("@@THEME@@", color)
        .replace("@@COMPACT@@", if compact { COMPACT } else { "" })
        .replace("@@TREE@@", &tree.to_string().replace('<', "\\u003c"));
    if html.len() > 1048576 {
        return Err("Private preview exceeds the 1 MB page limit.".into());
    }
    Ok(html)
}
// Only the renderer uses the upgraded copy. Never replace the archived page,
// fetch current records, modify delivery receipts or change the storage revision.
#[cfg(any(target_os = "macos", test))]
pub fn for_display(page: &Page) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    let archived = &page.html;
    if !page.private_tree || !page.assets.is_empty() || archived.len() > 1_048_576 {
        return Cow::Borrowed(archived);
    }
    let upgrade = || -> Option<String> {
        let (head, data) = archived.split_once(r#"<script type="application/json" id="data">"#)?;
        let (data, _) = data.split_once("</script>")?;
        let old_style = head.contains("<title>Family tree · Private preview</title>")
            && !head.contains("@media(max-height:320px)");
        let theme = [
            ("forest", "#175749", "#174b3e"),
            ("indigo", "#3f488c", "#41477e"),
            ("clay", "#92482d", "#88462e"),
        ]
        .into_iter()
        .find_map(|(theme, old, current)| {
            (head.contains(&format!("body{{--accent:{old};--line:#d7dbd4;"))
                || old_style && head.contains(&format!(":root{{--accent:{current}}}")))
            .then_some(theme)
        })?;
        if data.contains('<') {
            return None;
        }
        let tree: Value = serde_json::from_str(data).ok()?;
        let mut ids = BTreeSet::new();
        for person in tree["people"].as_array()? {
            let id = person["id"].as_str()?;
            if id.is_empty()
                || !ids.insert(id)
                || person["name"].as_str()?.trim().is_empty()
                || person["status"].as_str()?.is_empty()
                || !person["generation"].is_i64()
            {
                return None;
            }
        }
        if !ids.contains(tree["root"].as_str()?) {
            return None;
        }
        for link in tree["links"].as_array()? {
            if !ids.contains(link["from"].as_str()?)
                || !ids.contains(link["to"].as_str()?)
                || link["role"].as_str()?.is_empty()
                || link["status"].as_str()?.is_empty()
            {
                return None;
            }
        }
        render(&tree, theme, head.contains(COMPACT)).ok()
    };
    upgrade().map_or(Cow::Borrowed(archived), Cow::Owned)
}
#[test]
fn upgrade_keeps_the_private_snapshot_and_never_rewrites_saved_bytes() {
    let tree = json!({"root":"a","people":[{"id":"a","name":"Sample </script><script>unsafe()","generation":0,"status":"provisional"}],"links":[]});
    let old = format!(
        r#"<style>body{{--accent:#175749;--line:#d7dbd4;}}</style><script type="application/json" id="data">{}</script>"#,
        tree.to_string().replace('<', r"\u003c")
    );
    let mut page = Page {
        private_tree: true,
        html: old.clone(),
        ..Default::default()
    };
    let current = render(&tree, "forest", false).unwrap();
    assert_eq!(for_display(&page), current);
    assert!(!current.contains("<script>unsafe"));
    assert_eq!(page.html, old);
    page.private_tree = false;
    assert_eq!(for_display(&page), old);
    page.private_tree = true;
    page.html = old.replace(r#""root":"a""#, r#""root":"b""#);
    assert_eq!(for_display(&page), page.html);
    let compact = render(&tree, "clay", true).unwrap();
    let (head, tail) = compact.split_once("@media(max-height:320px)").unwrap();
    let (_, rest) = tail.split_once(COMPACT).unwrap();
    page.html = format!("{head}{COMPACT}{rest}");
    assert_eq!(for_display(&page), compact);
    page.html = compact;
    assert!(matches!(for_display(&page), std::borrow::Cow::Borrowed(_)));
}

pub fn page(s: &Scope, a: &Value, owner: &str, compact: bool) -> Result<(Value, Option<Page>)> {
    if a["tool"] != "save_page"
        || a["action"] != "familyPreview"
        || a.as_object().is_none_or(|o| o.len() != 3)
        || s.tools != ["save_page"]
        || owner.is_empty()
        || !s.grants.policy.private_tree
    {
        return Err("Private previews require only the familyPreview action and a theme.".into());
    }
    let (agent, tree) = s
        .grants
        .private_tree
        .as_ref()
        .filter(|(k, _)| k == owner)
        .ok_or("No authorized private family preview.")?;
    let html = render(tree, a["theme"].as_str().unwrap_or(""), compact)?;
    let title = "Family tree";
    let receipt = json!({"saved":title,"privatePreview":true,"people":tree["people"].as_array().map(Vec::len),"links":tree["links"].as_array().map(Vec::len)});
    Ok((
        receipt,
        Some(Page {
            assets: String::new(),
            private_tree: true,
            owner: agent.clone(),
            title: title.into(),
            id: id(),
            html,
        }),
    ))
}

pub fn needs_update(data: &Store, agent: &AgentRecord) -> bool {
    if !agent.settings.policy.private_tree {
        return true;
    }
    let Ok(current) = for_builder(data, &agent.settings.policy) else {
        return false;
    };
    let marker = format!(
        r#"<script type="application/json" id="data">{}</script>"#,
        current.to_string().replace('<', "\\u003c")
    );
    !data
        .pages
        .iter()
        .any(|p| p.private_tree && p.owner == agent.id && p.html.contains(&marker))
}

#[cfg(any(test, feature = "snapshots"))]
pub fn sample() -> (Store, Chat) {
    let mut s = Store::default();
    let research = Agent {
        name: "Archive".into(),
        kind: "Research".into(),
        instructions: "Record links".into(),
        ..Default::default()
    };
    let mut builder = Agent {
        name: "Preview".into(),
        kind: "Coding".into(),
        instructions: "Create a preview".into(),
        tools: vec!["save_page".into()],
        ..Default::default()
    };
    builder.policy.upstream.push(research.id.clone());
    builder.policy.private_tree = true;
    builder.policy.update_preview = true;
    s.ext
        .families
        .insert(research.id.clone(), crate::family::fixture());
    let c = Chat {
        id: id(),
        agent: builder.id.clone(),
        messages: vec![Message::new("user", "Build".into())],
        ..Default::default()
    };
    s.agents
        .extend([AgentRecord::from(research), AgentRecord::from(builder)]);
    (s, c)
}
#[test]
fn answering_a_preview_question_uses_prior_counts_without_rebuilding_or_revealing_records() {
    let (mut s, mut c) = sample();
    s.agents[1].settings.policy.require_page = true;
    s.agents[1].settings.goal = "Produce a page.".into();
    let first = s.scoped(&c).unwrap();
    assert!(!first.grants.followup && first.grants.policy.require_page);
    assert!(!first.grants.goal.is_empty());
    c.checkpoint = s.begin_run(&c, &first).unwrap();
    let (mut receipt, _) = page(
        &first,
        &json!({"tool":"save_page","action":"familyPreview","theme":"clay"}),
        &c.agent,
        false,
    )
    .unwrap();
    receipt["samples"] = json!(["Private sample text"]);
    c.events
        .push(json!({"action":{"tool":"save_page","action":"familyPreview"},"result":receipt}));
    c.events
        .push(json!({"agent":"other","action":{"tool":"save_page"},"result":{"people":99999}}));
    c.messages.push(Message::new("assistant", "Saved.".into()));
    c.messages
        .push(Message::new("user", "What are the totals?".into()));
    let scope = s.scoped(&c).unwrap();
    assert!(scope.grants.followup && scope.grants.goal.is_empty());
    assert_eq!(scope.tools, first.tools);
    let summary = s.followup_receipts(&c, &scope).unwrap();
    assert!(summary.contains(r#""people":4"#) && summary.contains(r#""links":3"#));
    assert!(!summary.contains("99999"));
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    let mut body = s.scoped_request(&c, &scope).unwrap();
    body["model"] = json!("fixture");
    let mock = std::thread::spawn(move || {
        crate::tests::answer_fixture(&listener, |request| {
            let prompt = request.to_string();
            assert!(
                prompt.contains("What are the totals?") && prompt.contains("Prior tool receipts")
            );
            for forbidden in [
                "Morgan",
                "Harper",
                "Private sample text",
                "Save the finished page",
                "Completion goal:",
            ] {
                assert!(!prompt.contains(forbidden));
            }
            "Four people and three links.".into()
        })
    });
    let (tx, rx) = async_channel::unbounded();
    let task = crate::engine::Task {
        server,
        body,
        owner: c.agent.clone(),
        connections: vec![],
        scope,
        paused: Default::default(),
    };
    task.run(&tx, crate::Cancel::default()).unwrap();
    mock.join().unwrap();
    let mut responses = 0;
    while let Ok(e) = rx.try_recv() {
        match e {
            crate::Event::Response(text, _) => {
                assert_eq!(text, "Four people and three links.");
                responses += 1
            }
            crate::Event::Tool(_, _) => panic!("Unexpected tool call"),
            _ => {}
        }
    }
    assert_eq!(responses, 1);
    s.agents[1].settings.instructions = "Changed".into();
    assert!(s.followup_receipts(&c, &s.scoped(&c).unwrap()).is_none());
}
#[cfg(feature = "snapshots")]
#[gpui::test]
fn triggered_previews_preserve_the_saved_schedule_and_record_the_source(
    cx: &mut gpui::TestAppContext,
) {
    let window = cx.add_window(crate::Desktop::new);
    window
        .update(cx, |d, _, cx| {
            let (mut s, c) = sample();
            s.agents[1].settings.scheduled = true;
            let source = s.agents[0].id.clone();
            let due = now() + 85;
            s.agents[1].next_run = Some(due);
            s.model.clear();
            d.data = s;
            // Stop at preflight. A missing model must leave the original deadline in place.
            assert!(
                d.attempt(&c.agent, false, None, crate::Trigger::Preview, cx)
                    .is_err()
            );
            assert_eq!(d.data.agents[1].next_run, Some(due));
            assert_eq!(d.data.chats[0].events[0]["previewTrigger"], source);
            assert!(d.data.chats[0].events.iter().any(|e| e["phase"] == "setup"));
            assert!(d.jobs.is_empty());
        })
        .unwrap();
}
#[test]
fn growth_tracks_source_ids_and_visible_links_for_each_opted_in_builder() {
    let (mut data, chat) = sample();
    data.paused_until = 0;
    let source = data.agents[0].id.clone();
    let mut other = data.agents[1].agent();
    other.id = "other".into();
    data.agents.push(other.clone().into());
    other.id = "manual".into();
    other.policy.update_preview = false;
    data.agents.push(other.into());
    let before = Growth::before(&data, &source);
    let lib = data.ext.families.get_mut(&source).unwrap();
    lib.people.get_mut("p3").unwrap().confirmed = true;
    lib.links.remove("e3");
    lib.people.remove("p4");
    before.finish(&mut data);
    assert!(data.ext.queue.is_empty());
    let before = Growth::before(&data, &source);
    let lib = data.ext.families.get_mut(&source).unwrap();
    let mut added = lib.people["p3"].clone();
    added.name = "Alex".into();
    lib.people.insert("a".into(), added);
    before.finish(&mut data);
    assert_eq!(data.ext.queue, [chat.agent.clone(), "other".into()]);
    data.ext.queue.remove(0);
    let before = Growth::before(&data, &source);
    let lib = data.ext.families.get_mut(&source).unwrap();
    let mut extra = lib.links["e2"].clone();
    extra.from = "a".into();
    lib.links.insert("new".into(), extra);
    before.finish(&mut data);
    assert_eq!(data.ext.queue, ["other".to_string(), chat.agent]);
    data.ext.queue.clear();
    let before = Growth::before(&data, &source);
    let lib = data.ext.families.get_mut(&source).unwrap();
    let mut reverse = lib.links["e2"].clone();
    std::mem::swap(&mut reverse.from, &mut reverse.to);
    reverse.kind = "child".into();
    lib.links.insert("before-e2".into(), reverse);
    before.finish(&mut data);
    assert!(data.ext.queue.is_empty());
}

#[test]
fn a_new_unlinked_person_updates_the_directory_without_creating_a_relationship() {
    let (mut data, c) = sample();
    let source = data.agents[0].id.clone();
    let scope = data.scoped(&c).unwrap();
    let (_, saved) = page(
        &scope,
        &json!({"tool":"save_page","action":"familyPreview","theme":"forest"}),
        &c.agent,
        false,
    )
    .unwrap();
    data.pages.push(saved.unwrap());
    assert!(!needs_update(&data, &data.agents[1]));
    let lib = data.ext.families.get_mut(&source).unwrap();
    let mut extra = lib.people["p3"].clone();
    extra.name = "Casey".into();
    extra.detail = "Private 1920 notes".into();
    lib.people.insert("unlinked".into(), extra);
    assert!(needs_update(&data, &data.agents[1]));
    let tree = for_builder(&data, &data.agents[1].settings.policy).unwrap();
    let person = tree["people"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "Casey")
        .unwrap();
    assert_eq!(person["status"], "provisional");
    assert!(person.get("year").is_none());
    assert_eq!(tree["links"].as_array().unwrap().len(), 3);
    assert!(
        tree["links"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["from"] != person["id"] && r["to"] != person["id"])
    );
    assert!(!data.request(&c).unwrap().to_string().contains("Casey"));
    data.ext.families.get_mut(&source).unwrap().links.clear();
    assert!(for_builder(&data, &data.agents[1].settings.policy).is_err());
}
#[test]
fn private_birth_years_require_a_saved_source_version_and_hide_conflicting_dates() {
    use crate::research_plan::graph_id;
    let (mut data, c) = sample();
    let source = data.agents[0].id.clone();
    let lib = data.ext.families.get_mut(&source).unwrap();
    let key = graph_id(&json!("subject"));
    let mut person = lib.people.remove("p1").unwrap();
    person.detail = "No dates here".into();
    lib.people.insert(key.clone(), person);
    for link in lib.links.values_mut() {
        if link.from == "p1" {
            link.from = key.clone()
        }
        if link.to == "p1" {
            link.to = key.clone()
        }
    }
    let mut events = Vec::new();
    for year in ["1906", "1907"] {
        let id = graph_id(&json!(year));
        let quote = format!("Morgan was born in {year}.");
        let version = crate::engine::version(&quote);
        let url = "https://example.org/ledger";
        lib.findings.insert(
            id.clone(),
            crate::research::Finding {
                text: "Private entry".into(),
                source: url.into(),
                quote: quote.clone(),
            },
        );
        lib.versions.insert(id, version.clone());
        events.push(json!({"agent":source,"action":{"tool":"research_plan"},"result":{"saved":true,"updates":[{"action":"claim","property":"birth_year","key":year,"subject":"subject","value":year,"quote":quote,"version":version,"url":url,"revision":1}]}}));
    }
    events[1]["agent"] = json!("another");
    data.chats.push(Chat {
        agent: source.clone(),
        events,
        ..Default::default()
    });
    let tree = for_builder(&data, &data.agents[1].settings.policy).unwrap();
    assert!(
        tree["people"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == "Morgan" && p["year"] == "1906")
    );
    assert!(!tree.to_string().contains("Private entry"));
    data.chats.last_mut().unwrap().events[1]["agent"] = json!(source);
    let root: Plan = serde_json::from_value(json!({"root":"Morgan","year":"1906"})).unwrap();
    data.ext.plans.insert(source.clone(), root);
    let tree = for_builder(&data, &data.agents[1].settings.policy).unwrap();
    let p = tree["people"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == tree["root"])
        .unwrap();
    assert_eq!(p["name"], "Morgan");
    assert_eq!(p["status"], "conflicting");
    assert!(p.get("year").is_none());
    assert!(!data.request(&c).unwrap().to_string().contains("1906"));
    data.ext
        .families
        .get_mut(&source)
        .unwrap()
        .versions
        .remove(&graph_id(&json!("1906")));
    assert!(for_builder(&data, &data.agents[1].settings.policy).is_err());
}
#[test]
fn repeated_and_reverse_evidence_count_once_and_competing_parents_stay_hidden() {
    let mut lib = crate::family::fixture();
    lib.links.get_mut("e1").unwrap().kind = "mother".into();
    let mut inverse = lib.links["e1"].clone();
    std::mem::swap(&mut inverse.from, &mut inverse.to);
    inverse.kind = "daughter of".into();
    lib.links.insert("extra".into(), inverse);
    let mut spouse = lib.links["e3"].clone();
    std::mem::swap(&mut spouse.from, &mut spouse.to);
    lib.links.insert("copy".into(), spouse);
    let tree = snapshot(&lib, None, &Years::new()).unwrap();
    assert_eq!(tree["links"].as_array().unwrap().len(), 3);
    assert_eq!(
        tree["links"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|l| l["role"] == "mother")
            .count(),
        1
    );
    let mut second = lib.links["e1"].clone();
    second.from = "p4".into();
    lib.links.insert("other".into(), second);
    let tree = snapshot(&lib, None, &Years::new()).unwrap();
    assert_eq!(tree["links"].as_array().unwrap().len(), 2);
    assert!(
        tree["links"]
            .as_array()
            .unwrap()
            .iter()
            .all(|l| l["role"] != "mother")
    );
}
#[test]
fn private_preview_never_accepts_markup_or_forwards_evidence() {
    let (mut s, c) = sample();
    let source = s.agents[0].id.clone();
    let lib = s.ext.families.get_mut(&source).unwrap();
    lib.people.get_mut("p3").unwrap().name = "Sample</script><script>bad()".into();
    lib.people.get_mut("p1").unwrap().detail = "private note".into();
    let scope = s.scoped(&c).unwrap();
    let body = s.request(&c).unwrap().to_string();
    assert!(
        body.contains("familyPreview")
            && !body.contains("Morgan")
            && !body.contains("private note")
    );
    let action = json!({"tool":"save_page","action":"familyPreview","theme":"forest"});
    let (receipt, built) = page(&scope, &action, &c.agent, false).unwrap();
    let built = built.unwrap();
    assert_eq!(receipt["people"], 4);
    assert_eq!(receipt["links"], 3);
    assert!(built.html.contains("provisional") && built.html.contains("Morgan"));
    assert!(
        !built.html.contains("private note")
            && !built.html.contains("example.org")
            && !built.html.contains("<script>bad()")
    );
    assert!(page(&scope, &action, "other", false).is_err());
    for key in [
        "html",
        "instructions",
        "connection",
        "path",
        "steps",
        "theme",
    ] {
        let mut bad = action.clone();
        bad[key] = json!("unauthorized");
        assert!(page(&scope, &bad, &c.agent, false).is_err());
    }
    assert!(needs_update(&s, &s.agents[1]));
    s.pages.push(built);
    assert!(!needs_update(&s, &s.agents[1]));
    let lib = s.ext.families.get_mut(&source).unwrap();
    lib.people.get_mut("p3").unwrap().confirmed = true;
    assert!(needs_update(&s, &s.agents[1]));
    s.agents[1].settings.tools.push("code".into());
    assert!(s.scoped(&c).is_err());
    s.agents[1].settings.tools.pop();
    s.agents[1].settings.policy.upstream.clear();
    assert!(s.scoped(&c).is_err());
}

#[cfg(all(test, target_os = "macos", feature = "snapshots"))]
#[test]
#[ignore = "Use the isolated website measurement binary."]
fn preview_actions() {
    let (s, c) = sample();
    let scope = s.scoped(&c).unwrap();
    let plan = json!([
        {"action":"assert","selector":"#counter","text":"4 people"},
        {"action":"click","selector":"#people"},
        {"action":"assert","selector":"#directory","text":"Harper"},
        {"action":"click","selector":"#tree"},
        {"action":"fill","selector":"#search","value":"Alex"},
        {"action":"assert","selector":"#results","text":"Alex"},
        {"action":"click","selector":"#results button"},
        {"action":"assert","selector":"#person","text":"Alex"},
        {"action":"click","selector":"#relations button"},
        {"action":"assert","selector":"#person","text":"Morgan"},
        {"action":"click","selector":"#plus"},
        {"action":"click","selector":"#fit"},
        {"action":"click","selector":"#home"},
        {"action":"assert","selector":"#search","value":""}
    ]);
    for theme in ["forest", "indigo", "clay"] {
        let (_, p) = page(
            &scope,
            &json!({"tool":"save_page","action":"familyPreview","theme":theme}),
            &c.agent,
            false,
        )
        .unwrap();
        let mut page = p.unwrap();
        if theme == "indigo" {
            let tree = &scope.grants.private_tree.as_ref().unwrap().1;
            page.html = format!(
                r#"<style>body{{--accent:#3f488c;--line:#d7dbd4;}}</style><script type="application/json" id="data">{}</script>"#,
                tree.to_string().replace('<', r"\u003c")
            );
        }
        let report = crate::platform::web_report(&for_display(&page), None, Some(&plan)).unwrap();
        assert!(crate::engine::layout_passed(&report), "{report}");
    }

    let selected: Plan = serde_json::from_value(json!({"root":"Morgan"})).unwrap();
    let dates = Years::from([("p1".into(), BTreeSet::from(["1905".into(), "1906".into()]))]);
    // Parent lines share branches. Use distinct collateral links for the one-path-per-link check.
    let mut family = crate::family::fixture();
    let link = family.links["e1"].clone();
    family.links.clear();
    for (i, name) in ["Alex", "Harper", "Jordan", "Lee", "Taylor", "Reese"]
        .iter()
        .enumerate()
    {
        let key = format!("p{}", i + 2);
        family.people.insert(
            key.clone(),
            crate::research::Person {
                name: name.to_string(),
                ..family.people["p2"].clone()
            },
        );
        family.links.insert(
            format!("edge{i}"),
            crate::research::Relationship {
                from: key,
                to: "p1".into(),
                kind: "aunt".into(),
                ..link.clone()
            },
        );
    }
    let disputed = snapshot(&family, Some(&selected), &dates).unwrap();
    let html = render(&disputed, "forest", false).unwrap();
    let script = json!([
        {"action":"assert","selector":"#status","text":"Conflicting dates"},
        {"action":"assert","selector":"#edges path","count":6},
        {"action":"fill","selector":"#search","value":"Unknown"},
        {"action":"assert","selector":"#results","text":"No matching people"}
    ]);
    let report = crate::platform::web_report(&html, None, Some(&script)).unwrap();
    assert!(crate::engine::layout_passed(&report), "{report}");

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    let mock = std::thread::spawn(move || {
        for step in 0..2 {
            crate::tests::answer_fixture(&listener, |request| {
                let prompt = request.to_string();
                assert!(!prompt.contains("Morgan") && !prompt.contains("Harper"));
                if step == 0 {
                    json!({"tool":"save_page","action":"familyPreview","theme":"forest"})
                        .to_string()
                } else {
                    assert!(prompt.contains("privatePreview") && !prompt.contains("samples"));
                    "Done".into()
                }
            });
        }
    });
    let (tx, rx) = async_channel::unbounded();
    let mut body = s.request(&c).unwrap();
    body["model"] = json!("fixture");
    let task = crate::engine::Task {
        server,
        body,
        owner: c.agent,
        connections: vec![],
        scope,
        paused: Default::default(),
    };
    task.run(&tx, crate::Cancel::default()).unwrap();
    mock.join().unwrap();
    let mut saved = 0;
    while let Ok(event) = rx.try_recv() {
        if let crate::Event::Tool(receipt, Some(page)) = event {
            assert!(page.private_tree && page.html.contains("Morgan"));
            assert_eq!(receipt["result"]["review"].as_array().unwrap().len(), 2);
            saved += 1;
        }
    }
    assert_eq!(saved, 1);
}
