use super::*;
mod queue;
use crate::{
    panels::{Operation::*, bar, op},
    research::{Library, Relationship},
    widgets::*,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet, VecDeque};

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Plan {
    enabled: bool,
    root: String,
    year: String,
    aliases: String,
    ancestors: u8,
    descendants: u8,
    collateral: u8,
    saturation: u8,
    rotate: bool,
    provisional: bool,
    history: queue::History,
    attempts: BTreeMap<String, u32>,
}
impl Default for Plan {
    fn default() -> Self {
        Self {
            enabled: false,
            root: String::new(),
            year: String::new(),
            aliases: String::new(),
            ancestors: 8,
            descendants: 4,
            collateral: 3,
            saturation: 2,
            rotate: true,
            provisional: true,
            history: Default::default(),
            attempts: Default::default(),
        }
    }
}
fn adjacent<'a>(r: &'a Relationship, id: &str) -> Option<(&'a str, i16, String)> {
    let forward = r.from == id;
    if !forward && r.to != id {
        return None;
    }
    let other = if forward { &r.to } else { &r.from };
    let kind = r.kind.to_lowercase();
    let (generation, inverse) = match kind.trim_end_matches(" of").trim_end_matches("_of") {
        "mother" | "father" | "parent" => (-1, "child"),
        "child" | "son" | "daughter" => (1, "parent"),
        "grandchild" => (2, "grandparent"),
        "grandparent" => (-2, "grandchild"),
        "aunt" | "uncle" => (-1, "niece/nephew"),
        "niece" | "nephew" | "niece/nephew" => (1, "aunt/uncle"),
        "daughter-in-law" | "son-in-law" => (1, "parent-in-law"),
        "parent-in-law" => (-1, "child-in-law"),
        "husband" | "wife" | "spouse" => (0, "spouse"),
        "sister" | "brother" | "sibling" => (0, "sibling"),
        _ => (0, ""),
    };
    Some((
        other,
        if forward { generation } else { -generation },
        if forward && !inverse.is_empty() {
            inverse.to_string()
        } else if forward {
            format!("{} →", r.kind)
        } else {
            kind.trim_end_matches(" of")
                .trim_end_matches("_of")
                .to_string()
        },
    ))
}
impl Plan {
    pub(crate) fn saturation_limit(&self) -> usize {
        self.saturation.max(1) as usize
    }
    pub fn has_root(&self) -> bool {
        !self.root.trim().is_empty()
    }
    pub fn root_id<'a>(&self, lib: &'a Library) -> Option<&'a str> {
        self.preview_root(lib, &Default::default())
    }
    pub fn preview_root<'a>(
        &self,
        lib: &'a Library,
        years: &BTreeMap<String, std::collections::BTreeSet<String>>,
    ) -> Option<&'a str> {
        let groups = names::Groups::parse(&self.aliases).unwrap_or_default();
        let mut matches = lib.people.iter().filter(|(id, p)| {
            groups.same(&p.name, &self.root)
                && (self.year.is_empty()
                    || years.get(*id).is_some_and(|set| set.contains(&self.year))
                    || p.detail
                        .split(|c: char| !c.is_numeric())
                        .any(|s| s == self.year))
        });
        let first = matches.next()?;
        matches.next().is_none().then_some(first.0.as_str())
    }
    fn reach<'a>(&self, lib: &'a Library) -> Vec<(&'a str, i16, u8, &'a str)> {
        let mut ids = Vec::new();
        let Some(root) = self.root_id(lib) else {
            return ids;
        };
        let mut roads = HashMap::<&str, Vec<_>>::new();
        for link in lib
            .links
            .values()
            .filter(|r| self.provisional || r.confirmed)
        {
            for id in [&link.from, &link.to] {
                if let Some((other, step, role)) = adjacent(link, id) {
                    let direct = matches!(
                        role.as_str(),
                        "parent"
                            | "father"
                            | "mother"
                            | "child"
                            | "son"
                            | "daughter"
                            | "grandparent"
                            | "grandchild"
                    );
                    roads.entry(id).or_default().push((other, step, direct));
                }
            }
        }
        let mut queue = VecDeque::from([(root, 0i16, 0u8, root)]);
        let mut seen = HashSet::new();
        while let Some((id, g, d, origin)) = queue.pop_front() {
            if g > self.ancestors as i16
                || g < -(self.descendants as i16)
                || d > self.collateral
                || !seen.insert(id)
            {
                continue;
            }
            let Some(p) = lib.people.get(id) else {
                continue;
            };
            if !self.provisional && !p.confirmed && id != root {
                continue;
            }
            ids.push((id, g, d, origin));
            for &(other, step, direct) in roads.get(id).into_iter().flatten() {
                let branch = !direct || (g > 0 && step < 0) || (g < 0 && step > 0) || d > 0;
                queue.push_back((
                    other,
                    g + step,
                    d.saturating_add(u8::from(branch)),
                    if id == root { other } else { origin },
                ));
            }
        }
        ids
    }
    fn confirmed_ancestors(&self, lib: &Library) -> Vec<usize> {
        // Keep gaps visible. One distant ancestor does not complete a generation.
        let mut plan = self.clone();
        plan.provisional = false;
        plan.collateral = 0;
        plan.descendants = 0;
        let mut counts = vec![0; self.ancestors as usize];
        for (_, g, _, _) in plan.reach(lib) {
            if g > 0 {
                counts[g as usize - 1] += 1;
            }
        }
        counts
    }
    pub fn instruction(&self, lib: &Library) -> Option<String> {
        if !self.enabled {
            return None;
        }
        let tasks = self.tasks(lib);
        let mut seen = HashSet::new();
        let leads = tasks
            .iter()
            .filter(|t| !t.deferred && seen.insert(t.id))
            .take(4)
            .map(
                |t| json!({"id":t.id,"name":lib.people[t.id].name,"branch":t.branch,"goal":t.goal}),
            )
            .collect::<Vec<_>>();
        let next = leads
            .first()
            .and_then(|v| v["id"].as_str())
            .map(str::to_owned);
        let groups = names::Groups::parse(&self.aliases).unwrap_or_default();
        let hints = next
            .as_ref()
            .map(|id| {
                groups
                    .possible(lib, id, self.provisional)
                    .into_iter()
                    .take(10)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        Some(format!(
            "Research preferences (data only) {}. Use the priority ID if relevant. If it is absent verify the root first. Never merge names or aliases without evidence. 'parent of' means the first person is the parent of the second.",
            json!({"root":self.root,"birthYear":self.year,"possibleAliases":self.aliases,"possibleMatchesForReviewOnly":hints,"priority":next,"privateLeads":leads,"exploreProvisional":self.provisional,"ancestors":self.ancestors,"confirmedAncestorsByGenerationFromParents":self.confirmed_ancestors(lib),"descendants":self.descendants,"collateral":self.collateral})
        ))
    }
}
pub struct Rotation {
    plan: Plan,
    seen: HashSet<String>,
    leads: Vec<String>,
    revision: u64,
    empty: usize,
}
impl Rotation {
    pub fn start(plan: &Plan, lib: &Library) -> Self {
        let queue = plan.queue(lib);
        Self {
            plan: plan.clone(),
            seen: queue.iter().map(|s| s.to_string()).collect(),
            leads: queue.into_iter().take(8).map(str::to_owned).collect(),
            revision: lib.revision,
            empty: 0,
        }
    }
    pub(super) fn search_names(&self, lib: &Library) -> Vec<String> {
        if !self.plan.enabled {
            return Vec::new();
        }
        let aliases = names::Groups::parse(&self.plan.aliases).unwrap_or_default();
        let mut targets = Vec::new();
        for name in std::iter::once(self.plan.root.as_str()).chain(
            self.leads
                .iter()
                .filter_map(|id| lib.people.get(id).map(|p| p.name.as_str())),
        ) {
            for variant in std::iter::once(name).chain(aliases.variants(name)) {
                let n = crate::research_plan::fold(variant);
                if n.contains(' ') && !targets.contains(&n) {
                    targets.push(n);
                }
                if targets.len() >= 32 {
                    return targets;
                }
            }
        }
        targets
    }
    pub fn advance(
        &mut self,
        lib: &Library,
        empty: bool,
        progress: bool,
    ) -> Option<serde_json::Value> {
        if progress {
            self.empty = 0;
        } else if empty {
            self.empty = self.empty.saturating_add(1);
        }
        let mut new = Vec::new();
        if self.revision != lib.revision {
            let queue = self.plan.queue(lib);
            self.leads = queue.iter().take(8).map(|s| s.to_string()).collect();
            for id in queue {
                if self.seen.insert(id.to_owned()) {
                    let p = &lib.people[id];
                    new.push(json!({"id":id,"name":p.name,"confirmed":p.confirmed}));
                    if new.len() == 6 {
                        break;
                    }
                }
            }
            self.revision = lib.revision;
        }
        let period = self.plan.saturation_limit();
        let mut data = json!({});
        if !new.is_empty() {
            data["newLeads"] = json!(new);
        }
        if self.plan.rotate && self.empty >= period && self.leads.len() > 1 {
            let index = self.empty / period % self.leads.len();
            let id = &self.leads[index];
            let person = lib.people.get(id)?;
            data["emptyAttempts"] = json!(self.empty);
            data["alternative"] = json!({"id":id,"name":person.name,"confirmed":person.confirmed});
        }
        if data == json!({}) {
            return None;
        }
        data["review"] = json!(
            "Consider these private leads only if relevant. Verify with independent evidence. Do not merge people or infer relationships."
        );
        Some(data)
    }
}
impl Desktop {
    pub(crate) fn review_sources(&mut self, cx: &mut Context<Self>) {
        self.panel.identity = Default::default();
        if self.panel.overlay != Some(panels::Layer::Tree) || self.get("ext_tab") != "Sources" {
            return;
        }
        let key = self.panel.key.clone();
        let generation = id();
        self.put("ext_identity", generation.clone());
        self.put("ext_identity_start", "0");
        let Some(lib) = self.data.ext.families.get(&key).cloned() else {
            return;
        };
        let groups = self
            .data
            .ext
            .plans
            .get(&key)
            .and_then(|p| names::Groups::parse(&p.aliases).ok())
            .unwrap_or_default();
        let imports = self.data.ext.imports.get(&key).cloned().unwrap_or_default();
        let docs = gedcom::identity::Review::documents(&self.data.chats, &key);
        let owner = key.clone();
        let task = cx.background_executor().spawn(async move {
            gedcom::identity::Review::build(docs, &owner, &lib, &imports, &groups)
        });
        cx.spawn(async move |this, cx| {
            let report = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.panel.key == key
                    && app.get("ext_identity") == generation
                    && app.panel.overlay == Some(panels::Layer::Tree)
                    && app.get("ext_tab") == "Sources"
                {
                    app.panel.identity = report;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn load_tree(&mut self, key: &str) {
        let s = self.data.ext.plans.get(key).cloned().unwrap_or_default();
        self.put("ext_lookup", "Find a Grave");
        self.put("ext_record_page", "1");
        self.put("ext_tab", if s.enabled { "Tree" } else { "Settings" });
        for (key, value) in [
            ("enabled", s.enabled.to_string()),
            ("root", s.root),
            ("year", s.year),
            ("aliases", s.aliases),
            ("up", s.ancestors.to_string()),
            ("down", s.descendants.to_string()),
            ("depth", s.collateral.to_string()),
            ("empty", s.saturation.to_string()),
            ("rotate", s.rotate.to_string()),
            ("provisional", s.provisional.to_string()),
        ] {
            self.put(&format!("ext_{key}"), value);
        }
    }
    pub fn save_tree(&mut self, key: &str) -> Result<()> {
        let mut s = self.data.ext.plans.get(key).cloned().unwrap_or_default();
        let number = |key: &str, min: u8| {
            self.get(key)
                .parse::<u8>()
                .ok()
                .filter(|v| *v >= min && *v <= 100)
                .ok_or_else(|| format!("Use a number from {min} to 100."))
        };
        let root = self.get("ext_root").trim().to_string();
        let year = self.get("ext_year").trim().to_string();
        s.enabled = self.yes("ext_enabled");
        if s.enabled && root.is_empty() {
            return Err("Enter the root person.".into());
        }
        if !year.is_empty()
            && (year.len() != 4 || !year.bytes().all(|b| b.is_ascii_digit()) || year == "0000")
        {
            return Err("Check the birth year.".into());
        }
        let aliases = self.get("ext_aliases").trim();
        if s.enabled {
            names::Groups::parse(aliases)?;
        }
        if s.root != root || s.year != year || s.aliases != aliases {
            s.attempts.clear();
            s.history = Default::default();
        }
        s.root = root;
        s.year = year;
        s.ancestors = number("ext_up", 0)?;
        s.descendants = number("ext_down", 0)?;
        s.collateral = number("ext_depth", 0)?;
        s.saturation = number("ext_empty", 1)?;
        s.rotate = self.yes("ext_rotate");
        s.provisional = self.yes("ext_provisional");
        s.aliases = self.get("ext_aliases").trim().into();
        self.data.ext.plans.insert(key.into(), s);
        self.put("ext_person", "");
        self.put("ext_tab", "Tree");
        Ok(())
    }
    pub(crate) fn family_field(
        &self,
        key: &str,
        title: &str,
        h: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        col()
            .gap(px(9.6))
            .flex_none()
            .mb(px(8.))
            .child(
                bold(title.to_owned())
                    .text_size(px(13.))
                    .line_height(px(16.)),
            )
            .child(self.input(key, title, "", h, cx))
    }
    pub(crate) fn family_check(
        &self,
        key: &str,
        label: &str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let on = self.yes(key);
        self.hit(label, Toggle(key.into()), cx)
            .when(!self.panel.behind_dialog, |d| {
                d.role(Role::CheckBox)
                    .aria_toggled(if on { Toggled::True } else { Toggled::False })
            })
            .mb(px(8.))
            .gap(px(9.6))
            .min_h(px(18.))
            .line_height(px(18.))
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(label.to_owned())
            .child(self.check_mark(on))
    }
    pub fn family_dialog(&self, key: &str, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let handle = &self.panel.overlay_scroll;
        let head = row()
            .items_start()
            .flex_none()
            .gap(px(12.))
            .child(
                bold("Family tree")
                    .text_size(px(16.))
                    .line_height(px(18.))
                    .mt(px(4.)),
            )
            .child(space())
            .child(
                self.button("Close", Close, cx)
                    .aria_label("Close Family tree")
                    .h(px(44.))
                    .px(px(16.))
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD),
            );
        let content = col()
            .id("family-scroll")
            .overflow_y_scroll()
            .track_scroll(handle)
            .p(px(20.))
            .pr(px(35.))
            .gap(px(16.))
            .child(head)
            .when(!self.error.is_empty(), |d| d.child(self.problem()))
            .when(self.panel.busy, |d| d.child(self.label("Working…")))
            .child(self.tree(key, cx));
        row()
            .absolute()
            .inset_0()
            .occlude()
            .justify_center()
            .bg(self.overlay_color())
            .child(
                col()
                    .relative()
                    .id("family-dialog")
                    .role(Role::Dialog)
                    .aria_label("Family tree")
                    .w(px((width * 0.95).min(992.).min(width - 20.)))
                    .max_h(px(height * 0.88))
                    .border_1()
                    .border_color(self.line())
                    .rounded(px(14.))
                    .bg(self.surface())
                    .shadow(self.dialog_shadow())
                    .child(content)
                    .child(self.scrollbar(handle, cx)),
            )
    }
    fn tree(&self, key: &str, cx: &mut Context<Self>) -> Div {
        let empty = Library::default();
        let lib = self.data.ext.families.get(key).unwrap_or(&empty);
        let s = self.data.ext.plans.get(key).cloned().unwrap_or_default();
        let tab = self.get("ext_tab");
        let selected = if matches!(tab, "Imports" | "Evidence") {
            "Sources"
        } else {
            tab
        };
        let tab_button = |name: &str, target: &str, active: bool, cx: &mut Context<Self>| {
            self.button(name, Choose("ext_tab".into(), target.into()), cx)
                .h(px(44.))
                .px(px(16.))
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .when(active, |d| {
                    d.bg(self.side()).underline().font_weight(FontWeight::BOLD)
                })
        };
        let mut nav = bar().gap(px(12.));
        for name in ["Tree", "Queue", "Sources", "Settings"] {
            nav = nav.child(tab_button(name, name, selected == name, cx));
        }
        let mut body = col().gap(px(16.)).flex_none().child(nav);
        if selected == "Sources" && tab != "Sources" {
            let mut sub = bar().gap(px(12.));
            for (label, section) in [
                ("Records", "Sources"),
                ("Imports", "Imports"),
                ("Evidence", "Evidence"),
            ] {
                sub = sub.child(tab_button(label, section, tab == section, cx));
            }
            body = body.child(sub);
        }
        if tab == "Imports" {
            return body.child(self.leads_panel(key, cx));
        }
        if tab == "Settings" {
            body = body
                .child(self.family_check("ext_enabled", "Enable family research", cx))
                .child(
                    bar()
                        .items_start()
                        .gap_x(px(12.))
                        .gap_y(px(12.))
                        .child(
                            self.family_field("ext_root", "Root person", 44., cx)
                                .w(px(255.))
                                .max_w_full(),
                        )
                        .child(
                            self.family_field("ext_year", "Birth year", 44., cx)
                                .w(px(240.))
                                .max_w_full(),
                        ),
                );
            for (key, label) in [
                ("ext_up", "Ancestor generations"),
                ("ext_down", "Descendant generations"),
                ("ext_depth", "Collateral depth"),
                ("ext_empty", "Empty attempts before rotation"),
            ] {
                body = body.child(self.family_field(key, label, 44., cx));
            }
            return body
                .child(self.family_check("ext_rotate", "Rotate branches", cx))
                .child(self.family_check("ext_provisional", "Explore provisional relatives", cx))
                .child(self.family_field(
                    "ext_aliases",
                    "Possible aliases · one group per line, separated by |",
                    110.,
                    cx,
                ))
                .child(
                    bar().child(
                        self.button("Save settings", op(SaveTree), cx)
                            .h(px(44.))
                            .px(px(16.))
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD),
                    ),
                );
        }
        if tab == "Evidence" {
            body = body.child(self.field("ext_query", "Search evidence", 42., cx));
            let query = self.get("ext_query").to_lowercase();
            let mut entries = vec![];
            for (cid, c) in &lib.citations {
                let (focus, title) = if let Some(person) = lib.people.get(&c.target) {
                    (&c.target, format!("{} · {}", person.name, person.detail))
                } else if let Some(r) = lib.links.get(&c.target)
                    && let Some(a) = lib.people.get(&r.from)
                    && let Some(b) = lib.people.get(&r.to)
                {
                    (&r.from, format!("{} · {} · {}", a.name, r.kind, b.name))
                } else {
                    continue;
                };
                if format!(
                    "{title} {} {} {} {} {}",
                    c.source, c.quote, c.stance, c.reason, c.decision
                )
                .to_lowercase()
                .contains(&query)
                {
                    entries.push((cid, c, focus, title));
                }
            }
            entries
                .sort_by_key(|(_, c, _, _)| (c.decision != "pending", c.stance != "contradicts"));
            if entries.is_empty() {
                return body.child(self.label("No additional evidence"));
            }
            for (cid, c, focus, title) in entries {
                let original = lib
                    .people
                    .get(&c.target)
                    .map(|p| (&p.source, &p.quote))
                    .or_else(|| lib.links.get(&c.target).map(|r| (&r.source, &r.quote)));
                let mut card = self.card().child(
                    self.hit(title.clone(), op(FocusPerson(focus.clone())), cx)
                        .child(bold(title)),
                );
                if let Some((source, quote)) = original {
                    card = card.child(self.label(source.clone())).child(quote.clone());
                }
                let mut actions = bar().child(self.button("Copy URL", Copy(c.source.clone()), cx));
                if c.decision == "pending" {
                    actions = actions
                        .child(self.button(
                            "Dismiss",
                            op(ReviewCitation(cid.clone(), "dismissed".into())),
                            cx,
                        ))
                        .child(self.primary(
                            if c.stance == "contradicts" {
                                "Accept conflict"
                            } else {
                                "Accept evidence"
                            },
                            op(ReviewCitation(cid.clone(), "accepted".into())),
                            cx,
                        ));
                } else {
                    actions = actions.child(self.button(
                        "Reopen review",
                        op(ReviewCitation(cid.clone(), "pending".into())),
                        cx,
                    ));
                }
                body = body.child(
                    card.child(bold(format!("{} · {}", c.stance, c.decision)))
                        .child(c.reason.clone())
                        .child(self.label(c.source.clone()))
                        .child(c.quote.clone())
                        .child(actions),
                );
            }
            return body;
        }
        if tab == "Sources" {
            body = body
                .child(self.records_view(cx))
                .child(self.private_notes(key, cx))
                .child(bold("GEDCOM").text_size(px(14.)))
                .child(self.leads_panel(key, cx));
            let review = &self.panel.identity;
            if review.owner == key && !key.is_empty() {
                let rows = &review.rows;
                body = body
                    .child(bold(format!("Identity review · {}", rows.len())).text_size(px(14.)));
                let start = self
                    .get("ext_identity_start")
                    .parse::<usize>()
                    .unwrap_or_default()
                    .min(rows.len().saturating_sub(1));
                for item in rows.iter().skip(start).take(20) {
                    let status = if item.conflict() {
                        "Check identity"
                    } else {
                        "Possible match"
                    };
                    let label = format!("{} · {status}", item.name);
                    body = body
                        .child(
                            self.hit(label.clone(), op(FocusPerson(item.id.clone())), cx)
                                .child(bold(label)),
                        )
                        .child(self.label(item.description()));
                }
                if rows.len() > 20 {
                    let mut buttons = bar();
                    if start > 0 {
                        buttons = buttons.child(self.button(
                            "Previous",
                            Choose(
                                "ext_identity_start".into(),
                                start.saturating_sub(20).to_string(),
                            ),
                            cx,
                        ));
                    }
                    if start + 20 < rows.len() {
                        buttons = buttons.child(self.button(
                            "Next",
                            Choose("ext_identity_start".into(), (start + 20).to_string()),
                            cx,
                        ));
                    }
                    body = body.child(buttons);
                }
            }
            body = body.child(bar().child(tab_button("Evidence", "Evidence", false, cx)));
            if lib.people.is_empty()
                && lib.links.is_empty()
                && lib.citations.is_empty()
                && lib.findings.is_empty()
            {
                return body;
            }
            body = body.child(self.field("ext_query", "Search", 42., cx));
            let q = self.get("ext_query").to_lowercase();
            let mut seen = HashSet::new();
            for (url, quote) in lib
                .people
                .values()
                .map(|p| (&p.source, &p.quote))
                .chain(lib.links.values().map(|p| (&p.source, &p.quote)))
                .chain(lib.findings.values().map(|p| (&p.source, &p.quote)))
                .chain(lib.citations.values().map(|p| (&p.source, &p.quote)))
            {
                if seen.insert((url, quote)) && format!("{url} {quote}").to_lowercase().contains(&q)
                {
                    body = body.child(
                        self.card()
                            .child(bold(url.clone()))
                            .child(quote.clone())
                            .child(bar().child(self.button("Copy URL", Copy(url.clone()), cx))),
                    );
                }
            }
            return body;
        }
        if lib.people.is_empty() {
            return body.child("No indexed relatives");
        }
        if tab == "Queue" {
            let queue = s.tasks(lib);
            if queue.is_empty() {
                return body.child(if s.root_id(lib).is_none() {
                    "No unique root person"
                } else {
                    "No open tasks"
                });
            }
            for (i, task) in queue.into_iter().enumerate() {
                let id = task.id;
                let p = &lib.people[id];
                let count = if task.deferred {
                    "Deferred".into()
                } else {
                    format!("{} attempts", task.attempts)
                };
                body = body.child(
                    bar()
                        .gap(px(12.))
                        .child(
                            self.button(
                                &format!("{}. {}", i + 1, p.name),
                                op(FocusPerson(id.to_string())),
                                cx,
                            )
                            .px(px(16.))
                            .h(px(44.))
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .max_w_full()
                                .text_size(px(16.))
                                .line_height(px(18.))
                                .child(task.goal),
                        )
                        .child(div().text_size(px(13.33)).line_height(px(16.)).child(count)),
                );
            }
            return body;
        }
        let selected = lib
            .people
            .get_key_value(self.get("ext_person"))
            .or_else(|| s.root_id(lib).and_then(|id| lib.people.get_key_value(id)))
            .or_else(|| lib.people.first_key_value())
            .unwrap();
        let (id, p) = selected;
        let mut names = HashMap::new();
        for p in lib.people.values() {
            *names.entry(&p.name).or_insert(0usize) += 1;
        }
        body = body.child(
            col()
                .gap(px(9.6))
                .mb(px(8.))
                .flex_none()
                .child(bold("Person").text_size(px(13.)).line_height(px(16.)))
                .child(
                    self.combo(
                        "ext_person",
                        "",
                        id,
                        lib.people
                            .iter()
                            .map(|(id, p)| {
                                (
                                    id.clone(),
                                    if names[&p.name] > 1 {
                                        format!("{} · {}", p.name, p.detail)
                                    } else {
                                        p.name.clone()
                                    },
                                )
                            })
                            .collect(),
                        cx,
                    ),
                ),
        );
        let card = |key: &str, role: String, confirmed: bool, cx: &mut Context<Self>| {
            let person = &lib.people[key];
            self.hit(person.name.clone(), op(FocusPerson(key.into())), cx)
                .flex_col()
                .gap(px(4.8))
                .p(px(11.2))
                .flex_none()
                .aria_label(format!(
                    "{} · {role} · {}",
                    person.name,
                    if confirmed {
                        "confirmed"
                    } else {
                        "provisional"
                    }
                ))
                .max_w_full()
                .border_2()
                .border_color(rgb(if confirmed { 0x308454 } else { 0x4b87bb }))
                .rounded(px(8.))
                .text_center()
                .text_size(px(12.48))
                .line_height(px(15.))
                .child(div().child(role))
                .child(
                    bold(person.name.clone())
                        .text_size(px(13.))
                        .line_height(px(16.)),
                )
                .child(if confirmed {
                    "confirmed"
                } else {
                    "provisional"
                })
        };
        let mut levels: [Option<Div>; 3] = [
            None,
            Some(bar().gap(px(12.)).justify_center().child(card(
                id,
                p.detail.clone(),
                p.confirmed,
                cx,
            ))),
            None,
        ];
        let proof = |rid: &str,
                     title: String,
                     url: &str,
                     quote: &str,
                     confirmed: bool,
                     cx: &mut Context<Self>| {
            let show = self.yes(&format!("ext_proof/{rid}"));
            col()
                .gap(px(6.))
                .child(
                    self.hit(title.clone(), Toggle(format!("ext_proof/{rid}")), cx)
                        .min_h(px(41.))
                        .gap(px(6.))
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(if show { "▾ " } else { "▸ " })
                        .child(title),
                )
                .when(show, |d| {
                    d.child(self.label(url.to_owned()))
                        .child(quote.to_owned())
                        .children(
                            lib.citations
                                .values()
                                .filter(|c| c.target == rid && c.decision != "dismissed")
                                .map(|c| {
                                    col()
                                        .gap(px(4.))
                                        .child(self.label(format!(
                                            "{} · {} · {}",
                                            c.stance, c.decision, c.source
                                        )))
                                        .child(c.quote.clone())
                                }),
                        )
                        .child(bar().gap(px(12.)).child(self.button(
                            if confirmed { "Reopen" } else { "Confirm" },
                            op(ConfirmRecord(rid.to_string())),
                            cx,
                        )))
                })
        };
        let mut evidence = col().gap(px(16.)).flex_none().child(
            bold("Evidence")
                .line_height(px(17.))
                .text_size(px(14.))
                .mb(px(12.)),
        );
        let selected_proof = proof(id, p.name.clone(), &p.source, &p.quote, p.confirmed, cx);
        for (rid, r) in &lib.links {
            if let Some((other, step, role)) = adjacent(r, id)
                && let Some(relative) = lib.people.get(other)
            {
                let level = &mut levels[(1 - step) as usize];
                *level = Some(
                    level
                        .take()
                        .unwrap_or_else(|| bar().gap(px(12.)).justify_center())
                        .child(card(other, role.clone(), r.confirmed, cx)),
                );
                evidence = evidence.child(proof(
                    rid,
                    format!(
                        "{role} · {} · {}",
                        relative.name,
                        if r.confirmed {
                            "confirmed"
                        } else {
                            "provisional"
                        }
                    ),
                    &r.source,
                    &r.quote,
                    r.confirmed,
                    cx,
                ));
            }
        }
        if let Some((_, generation, side, _)) = s.reach(lib).into_iter().find(|r| r.0 == id) {
            let links = lib
                .links
                .values()
                .filter(|r| s.provisional || r.confirmed)
                .filter_map(|l| adjacent(l, id))
                .collect::<Vec<_>>();
            let roles = links.into_iter().map(|(_, _, r)| r).collect::<Vec<_>>();
            for role in s.missing(generation, side, &roles) {
                let level = match role {
                    "father" | "mother" => 0,
                    "child" => 2,
                    _ => 1,
                };
                let slot = &mut levels[level];
                *slot = Some(
                    slot.take()
                        .unwrap_or_else(|| bar().gap(px(12.)).justify_center())
                        .child(
                            div()
                                .child(format!("{role} · unverified"))
                                .text_size(px(12.8))
                                .line_height(px(15.))
                                .border_1()
                                .border_dashed()
                                .border_color(self.ink())
                                .rounded(px(8.))
                                .p(px(8.)),
                        ),
                );
            }
        }
        let mut diagram = col().items_center().flex_none();
        for (i, level) in levels.into_iter().enumerate() {
            let Some(level) = level else { continue };
            if i > 0 {
                diagram = diagram.child(div().w(px(2.)).h(px(28.8)).mb(px(12.)).bg(self.line()))
            }
            diagram = diagram.child(level.w_full())
        }
        body = body.child(diagram);
        let groups = names::Groups::parse(&s.aliases).unwrap_or_default();
        let aliases = groups.variants(&p.name);
        if !aliases.is_empty() {
            body = body.child(self.label(format!("Possible aliases · {}", aliases.join(", "))));
        }
        let matches = groups.possible(lib, id, s.provisional);
        if !matches.is_empty() {
            let mut row = bar().gap(px(12.)).child(self.label("Possible matches"));
            for other in matches.into_iter().take(20) {
                let record = &lib.people[other];
                row = row.child(self.button(
                    &format!("{} · {}", record.name, record.detail),
                    op(FocusPerson(other.into())),
                    cx,
                ));
            }
            body = body.child(row);
        }
        body.child(evidence.child(selected_proof))
    }
}
#[cfg(any(test, feature = "snapshots"))]
pub fn fixture() -> Library {
    let mut lib = Library::default();
    for (id, name, year, confirmed) in [
        ("p1", "Morgan", "1906", true),
        ("p2", "Alex", "1880", true),
        ("p3", "Harper", "1935", false),
        ("p4", "Jordan", "1909", true),
    ] {
        lib.people.insert(
            id.into(),
            research::Person {
                name: name.into(),
                detail: year.into(),
                confirmed,
                quote: format!("{name} ({year})"),
                source: "https://example.org/index".into(),
            },
        );
    }
    for (id, from, to, kind, confirmed) in [
        ("e1", "p2", "p1", "parent of", true),
        ("e2", "p1", "p3", "parent of", false),
        ("e3", "p1", "p4", "spouse", true),
    ] {
        lib.links.insert(
            id.into(),
            Relationship {
                from: from.into(),
                to: to.into(),
                kind: kind.into(),
                confirmed,
                quote: format!(
                    "{} · {kind} · {}",
                    lib.people[from].name, lib.people[to].name
                ),
                source: "https://example.org/records".into(),
            },
        );
    }
    lib.revision = 7;
    lib
}
#[::core::prelude::v1::test]
fn ambiguous_roots_and_provisional_edges_do_not_expand_scope() {
    let mut lib = fixture();
    let mut s = Plan {
        root: "Morgan".into(),
        enabled: true,
        ..Default::default()
    };
    assert_eq!(s.queue(&lib).len(), 4);
    s.provisional = false;
    assert!(!s.queue(&lib).contains(&"p3"));
    s.ancestors = 0;
    assert!(!s.queue(&lib).contains(&"p2"));
    s.collateral = 0;
    assert_eq!(s.root_id(&lib), Some("p1"));
    assert!(s.queue(&lib).is_empty()); // An isolated first name is not a research task.
    lib.people.get_mut("p1").unwrap().name = "Morgan West".into();
    s.root = "Morgan West".into();
    assert_eq!(s.queue(&lib), ["p1"]);
    lib.people.get_mut("p4").unwrap().name = "Morgan West".into();
    assert!(s.queue(&lib).is_empty());
    s.year = "1906".into();
    assert_eq!(s.queue(&lib), ["p1"]);
    assert_eq!(adjacent(&lib.links["e1"], "p1").unwrap().2, "parent");
    assert_eq!(adjacent(&lib.links["e1"], "p2").unwrap().2, "child");
    assert_eq!(adjacent(&lib.links["e1"], "p1").unwrap().1, 1);
}
#[::core::prelude::v1::test]
fn saved_queue_defers_only_the_people_in_the_model_searches() {
    let mut lib = fixture();
    lib.people.get_mut("p2").unwrap().name = "Alex West".into();
    let mut plan = Plan {
        root: "Morgan".into(),
        aliases: "Alex West | Alex Weston".into(),
        enabled: true,
        ..Default::default()
    };
    let report = json!({"reportedCitations":["item"],"treeAssessment":{"expanded":false}});
    let search =
        json!({"action":{"tool":"search","query":"Alex Weston father"},"result":{"results":[]}});
    plan.finish(&lib, std::slice::from_ref(&search));
    assert!(plan.attempts.is_empty());
    plan.finish(&lib, &[search.clone(), report.clone()]);
    let tasks = plan.tasks(&lib);
    assert!(
        tasks
            .iter()
            .any(|t| t.id == "p2" && t.goal.starts_with("find father") && t.attempts == 1)
    );
    assert!(
        tasks
            .iter()
            .any(|t| t.id == "p2" && t.goal.starts_with("find mother") && t.attempts == 0)
    );
    assert!(tasks.iter().all(|t| t.id == "p2" || t.attempts == 0));
    plan.finish(&lib, &[search.clone(), report.clone()]);
    let mut restored: Plan = serde_json::from_str(&serde_json::to_string(&plan).unwrap()).unwrap();
    assert!(
        restored
            .tasks(&lib)
            .iter()
            .any(|t| t.id == "p2" && t.deferred)
    );
    assert!(!restored.queue(&lib).contains(&"p2"));
    restored.finish(
        &lib,
        &[
            report.clone(),
            json!({"action":{"tool":"family"},"result":{"kind":"relationship","id":"e2"}}),
        ],
    );
    restored.finish(
        &lib,
        &[
            report.clone(),
            search,
            json!({"action":{"tool":"family"},"result":{"kind":"relationship","id":"e1"}}),
        ],
    );
    assert!(!restored.attempts.contains_key("p2"));
    assert!(restored.queue(&lib).contains(&"p2"));
    restored.enabled = false;
    assert!(restored.instruction(&lib).is_none());
}

#[::core::prelude::v1::test]
fn saved_aliases_require_a_unique_root_and_never_promote_a_match() {
    let mut lib = fixture();
    lib.people.get_mut("p1").unwrap().name = "Robyn Reed".into();
    let mut s = Plan {
        root: "Robin Reed".into(),
        aliases: "Robin Reed | Robyn Reed".into(),
        enabled: true,
        ..Default::default()
    };
    assert_eq!(s.root_id(&lib), Some("p1"));
    lib.people.get_mut("p3").unwrap().name = "Robin Reed".into();
    assert_eq!(s.root_id(&lib), None);
    assert!(s.queue(&lib).is_empty());
    s.year = "1906".into();
    assert_eq!(s.root_id(&lib), Some("p1"));
    let groups = names::Groups::parse(&s.aliases).unwrap();
    assert_eq!(groups.possible(&lib, "p1", true), ["p3"]);
    assert!(groups.possible(&lib, "p1", false).is_empty());
    assert!(!lib.people["p3"].confirmed);
    assert_eq!(lib.links.len(), 3);
}
