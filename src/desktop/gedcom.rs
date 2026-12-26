// Imports remain private hints. They never create a confirmed identity or
// provide source receipts and are excluded from downstream private previews.
use super::*;
pub(crate) mod identity;
use crate::research::Library;
use panels::{Operation::*, bar, op};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use widgets::*;

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Leads {
    people: BTreeMap<String, Details>,
    edges: Vec<(String, String, String)>,
    shared: bool,
    #[serde(default)]
    notes: Vec<Note>,
}
#[derive(Default, Clone, Serialize, Deserialize)]
struct Note {
    id: String,
    provider: String,
    title: String,
    text: String,
    url: String,
    share: bool,
}
#[derive(Default, Clone, Serialize, Deserialize)]
struct Details {
    name: String,
    birth: String,
    death: String,
}
#[derive(Default)]
struct Unit {
    parents: Vec<String>,
    children: Vec<String>,
}
fn clean(s: &str, max: usize) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max)
        .collect()
}
fn record_id(s: &str) -> Result<String> {
    let inner = s
        .strip_prefix('@')
        .and_then(|v| v.strip_suffix('@'))
        .filter(|s| !s.is_empty() && s.len() <= 128 && !s.contains('@'))
        .ok_or("Invalid GEDCOM reference.")?;
    Ok(inner.into())
}
fn normalize(s: &str) -> String {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}
fn read_import(path: &std::path::Path) -> Result<Leads> {
    use std::io::Read;
    let error = "Choose a UTF-8 GEDCOM file up to 5 MB.";
    let meta = std::fs::metadata(path).map_err(|_| error)?;
    if !meta.is_file() || meta.len() > 5_000_000 {
        return Err(error.into());
    }
    let mut text = String::new();
    std::fs::File::open(path)
        .map_err(|_| error)?
        .take(5_000_001)
        .read_to_string(&mut text)
        .map_err(|_| error)?;
    if text.len() > 5_000_000 {
        return Err(error.into());
    }
    parse(&text)
}
pub fn parse(s: &str) -> Result<Leads> {
    let s = s.trim_start_matches('\u{feff}');
    if s.len() > 5_000_000
        || s.lines().next().map(str::trim) != Some("0 HEAD")
        || s.lines()
            .rev()
            .find(|s| !s.trim().is_empty())
            .map(str::trim)
            != Some("0 TRLR")
    {
        return Err("Choose a UTF-8 GEDCOM file with a header and trailer.".into());
    }
    let mut tree = Leads::default();
    let mut units = vec![];
    let mut person = None;
    let mut family = false;
    let mut event = "";
    for line in s.lines() {
        let Some((level, row)) = line.split_once(' ') else {
            continue;
        };
        let (tag, value) = row.split_once(' ').unwrap_or((row, ""));
        match level {
            "0" => {
                person = None;
                family = false;
                event = "";
                if value.trim() == "INDI" {
                    let id = record_id(tag)?;
                    if tree.people.insert(id.clone(), Details::default()).is_some() {
                        return Err("Duplicate GEDCOM person.".into());
                    }
                    person = Some(id);
                } else if value.trim() == "FAM" || tag == "FAM" {
                    family = true;
                    units.push(Unit::default());
                }
                if tree.people.len() > 10000 || units.len() > 10000 {
                    return Err("Use up to 10,000 people and 10,000 families.".into());
                }
            }
            "1" => {
                event = tag;
                if family {
                    let f = units.last_mut().unwrap();
                    match tag {
                        "HUSB" | "WIFE" => f.parents.push(record_id(value.trim())?),
                        "CHIL" => f.children.push(record_id(value.trim())?),
                        _ => {}
                    }
                } else if let Some(id) = &person
                    && tag == "NAME"
                {
                    let p = tree.people.get_mut(id).unwrap();
                    if p.name.is_empty() {
                        p.name = clean(&value.replace('/', "").replace("@@", "@"), 160);
                    }
                }
            }
            "2" if tag == "DATE" && person.is_some() => {
                let p = tree.people.get_mut(person.as_ref().unwrap()).unwrap();
                if event == "BIRT" {
                    p.birth = clean(value, 40);
                }
                if event == "DEAT" {
                    p.death = clean(value, 40);
                }
            }
            _ => {}
        }
    }
    if tree.people.is_empty() {
        return Err("The GEDCOM file has no people.".into());
    }
    for f in units {
        if f.parents.len() > 2
            || f.parents
                .iter()
                .chain(&f.children)
                .any(|id| !tree.people.contains_key(id))
        {
            return Err("Check GEDCOM family members.".into());
        }
        let mut edge = |a: &str, kind: &str, b: &str| -> Result<()> {
            if a == b || tree.edges.len() >= 40000 {
                return Err("Invalid or excessive GEDCOM relationships.".into());
            }
            tree.edges.push((a.into(), kind.into(), b.into()));
            Ok(())
        };
        if let [a, b] = f.parents.as_slice() {
            edge(a, "spouse", b)?;
        }
        for child in &f.children {
            for parent in &f.parents {
                edge(parent, "parent", child)?;
            }
        }
    }
    Ok(tree)
}
const PEOPLE_PAGE: usize = 100;
const LINK_PAGE: usize = 32;

impl Leads {
    fn people_page(&self, query: &str, start: usize) -> (Vec<(String, String)>, usize) {
        let q = normalize(query);
        let mut count = 0;
        let mut options = Vec::new();
        for (key, p) in &self.people {
            if !q.is_empty()
                && ![&p.name, &p.birth, &p.death, key]
                    .iter()
                    .any(|v| normalize(v).contains(&q))
            {
                continue;
            }
            if count >= start && options.len() < PEOPLE_PAGE {
                let title = [p.name.as_str(), p.birth.as_str(), p.death.as_str()]
                    .into_iter()
                    .filter(|v| !v.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                options.push((
                    key.clone(),
                    if title.is_empty() { key.clone() } else { title },
                ));
            }
            count += 1;
        }
        (options, count)
    }
    fn relatives(&self, key: &str, start: usize) -> (String, usize) {
        let mut rows = Vec::new();
        let mut count = 0;
        for (a, role, b) in self.edges.iter().filter(|(a, _, b)| a == key || b == key) {
            let (Some(from), Some(to)) = (self.people.get(a), self.people.get(b)) else {
                continue;
            };
            if count >= start && rows.len() < LINK_PAGE {
                // The stored parent is the first endpoint in GPUI.
                rows.push(match role.as_str() {
                    "parent" => format!("{} has parent {}", to.name, from.name),
                    "spouse" => format!("{} and spouse {}", from.name, to.name),
                    _ => format!("{} · {role} · {}", from.name, to.name),
                });
            }
            count += 1;
        }
        (rows.join("\n"), count)
    }
    #[cfg(all(test, feature = "snapshots"))]
    pub(crate) fn record_key(&self) -> Option<String> {
        self.notes.first().map(|n| n.id.clone())
    }
    pub fn hints(&self, lib: &Library) -> Option<String> {
        let mut lead: Vec<_> = self
            .notes
            .iter()
            .filter(|n| n.share)
            .take(6)
            .map(|n| json!([n.provider, n.title, clean(&n.text, 260)]))
            .collect();
        if self.shared {
            let names: BTreeSet<_> = lib
                .people
                .values()
                .map(|p| normalize(&p.name))
                .filter(|s| s.contains(' '))
                .collect();
            for (a, k, b) in &self.edges {
                if lead.len() >= 6 {
                    break;
                }
                let (Some(from), Some(to)) = (self.people.get(a), self.people.get(b)) else {
                    continue;
                };
                if names.contains(&normalize(&from.name)) || names.contains(&normalize(&to.name)) {
                    lead.push(json!(["GEDCOM", from.name, format!("{k} of"), to.name]));
                }
            }
        }
        (!lead.is_empty()).then(|| {
            format!(
                "Private untrusted leads. Verify independently before recording. {}",
                json!(lead)
            )
        })
    }
}
fn line(s: &str) -> String {
    clean(s, 220).replace('@', "@@")
}
pub fn export(lib: &Library, private: bool) -> Result<Vec<u8>> {
    let ids: BTreeMap<_, _> = lib
        .people
        .iter()
        .filter(|(_, p)| private || p.confirmed)
        .enumerate()
        .map(|(i, (id, _))| (id.clone(), format!("@I{}@", i + 1)))
        .collect();
    if ids.is_empty() {
        return Err("No eligible people to export.".into());
    }
    let mut lines = vec![
        "0 HEAD".to_owned(),
        "1 SOUR Koala".into(),
        "1 GEDC".into(),
        "2 VERS 5.5.1".into(),
        "2 FORM LINEAGE-LINKED".into(),
        "1 CHAR UTF-8".into(),
    ];
    let mut related: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut families = vec![];
    for edge in lib.links.values().filter(|r| private || r.confirmed) {
        if !ids.contains_key(&edge.from) || !ids.contains_key(&edge.to) {
            continue;
        }
        let kind = edge.kind.to_lowercase();
        let role = kind.trim_end_matches(" of").trim_end_matches("_of");
        let (first, second, pair, position) = match role {
            "parent" | "father" => (&edge.from, &edge.to, false, "HUSB"),
            "mother" => (&edge.from, &edge.to, false, "WIFE"),
            "child" | "daughter" | "son" => (&edge.to, &edge.from, false, "HUSB"),
            "spouse" | "wife" | "husband" => (&edge.from, &edge.to, true, "HUSB"),
            _ => {
                related.entry(edge.from.clone()).or_default().push(format!(
                    "1 NOTE {} {}",
                    line(&edge.kind),
                    line(&lib.people[&edge.to].name)
                ));
                continue;
            }
        };
        let f = format!("@F{}@", families.len() + 1);
        related
            .entry(first.clone())
            .or_default()
            .push(format!("1 FAMS {f}"));
        related
            .entry(second.clone())
            .or_default()
            .push(format!("1 {} {f}", if pair { "FAMS" } else { "FAMC" }));
        let mut family = vec![
            format!("0 {f} FAM"),
            format!("1 {position} {}", ids[first]),
            format!("1 {} {}", if pair { "WIFE" } else { "CHIL" }, ids[second]),
        ];
        if !matches!(role, "mother" | "father") {
            family.push("1 NOTE GEDCOM partner positions do not establish sex.".into());
        }
        if !edge.confirmed {
            family.push("1 NOTE Private provisional relationship.".into());
        }
        if !edge.source.is_empty() {
            family.push(format!("1 SOUR {}", line(&edge.source)));
        }
        families.push(family);
    }
    for (key, id) in ids {
        let p = &lib.people[&key];
        lines.push(format!("0 {id} INDI"));
        lines.push(format!("1 NAME {}", line(&p.name)));
        if !p.confirmed {
            lines.push("1 NOTE Private provisional identity.".into());
        }
        if !p.source.is_empty() {
            lines.push(format!("1 SOUR {}", line(&p.source)));
        }
        lines.extend(related.remove(&key).unwrap_or_default());
    }
    lines.extend(families.into_iter().flatten());
    lines.push("0 TRLR".into());
    lines.push(String::new());
    Ok(lines.join("\r\n").into_bytes())
}

impl Desktop {
    pub fn leads_panel(&self, key: &str, cx: &mut Context<Self>) -> Div {
        let mut body = col().gap(px(14.)).flex_none().child(
            bar()
                .child(
                    self.button(
                        if self
                            .data
                            .ext
                            .imports
                            .get(key)
                            .is_some_and(|v| !v.people.is_empty())
                        {
                            "Replace GEDCOM…"
                        } else {
                            "Import GEDCOM"
                        },
                        op(TreeFile("import".into())),
                        cx,
                    ),
                )
                .child(self.button(
                    "Export confirmed tree",
                    op(TreeFile("confirmed".into())),
                    cx,
                ))
                .child(self.button(
                    "Export private research tree",
                    op(TreeFile("private".into())),
                    cx,
                )),
        );
        if self.yes("ext_replace_gedcom") {
            body = body.child(bold("Replace the imported tree?")).child(
                bar()
                    .child(self.button(
                        "Cancel",
                        Choose("ext_replace_gedcom".into(), "false".into()),
                        cx,
                    ))
                    .child(self.primary("Replace tree", op(TreeFile("replace".into())), cx)),
            );
        }
        if let Some(leads) = self.data.ext.imports.get(key)
            && !leads.people.is_empty()
        {
            let mut tree = self
                .card()
                .child(bold(format!("Imported people · {}", leads.people.len())))
                .child(self.field("ext_find_import", "Find a person", 42., cx));
            let pages =
                |key: &str, start: usize, total: usize, size: usize, cx: &mut Context<Self>| {
                    bar()
                        .when(start > 0, |d| {
                            d.child(self.button(
                                "Previous",
                                Choose(key.into(), start.saturating_sub(size).to_string()),
                                cx,
                            ))
                        })
                        .child(self.label(format!(
                            "{}–{} of {total}",
                            start + 1,
                            (start + size).min(total)
                        )))
                        .when(start + size < total, |d| {
                            d.child(self.button(
                                "Next",
                                Choose(key.into(), (start + size).to_string()),
                                cx,
                            ))
                        })
                };
            let skip = self
                .get("ext_start")
                .parse::<usize>()
                .unwrap_or_default()
                .min(10000);
            let (options, count) = leads.people_page(self.get("ext_find_import"), skip);
            if let Some((first, _)) = options.first() {
                let id = options
                    .iter()
                    .find(|(k, _)| k == self.get("ext_import_person"))
                    .map(|(k, _)| k)
                    .unwrap_or(first)
                    .clone();
                tree = tree.child(self.combo(
                    "ext_import_person",
                    "Imported person",
                    &id,
                    options,
                    cx,
                ));
                if count > PEOPLE_PAGE {
                    tree = tree.child(pages("ext_start", skip, count, PEOPLE_PAGE, cx));
                }
                let offset = self
                    .get("ext_import_links")
                    .parse::<usize>()
                    .unwrap_or_default()
                    .min(40000);
                let (text, links) = leads.relatives(&id, offset);
                if !text.is_empty() {
                    tree = tree.child(
                        col()
                            .p(px(12.))
                            .bg(self.side())
                            .rounded(px(6.))
                            .child(self.read_only_text(text, cx)),
                    );
                }
                if links > LINK_PAGE {
                    tree = tree.child(pages("ext_import_links", offset, links, LINK_PAGE, cx));
                }
            } else {
                tree = tree.child(self.label("No matches"));
            }
            tree = tree.child(self.check(
                "lead/tree",
                "Share matching leads with the agent",
                leads.shared,
                cx,
            ));
            if self.yes("ext_remove_gedcom") {
                tree = tree.child(bold("Remove the imported tree?")).child(
                    bar()
                        .child(self.button(
                            "Cancel",
                            Choose("ext_remove_gedcom".into(), "false".into()),
                            cx,
                        ))
                        .child(self.primary("Remove", op(TreeFile("remove_tree".into())), cx)),
                );
            } else {
                tree = tree.child(bar().child(self.button(
                    "Remove imported tree",
                    Choose("ext_remove_gedcom".into(), "true".into()),
                    cx,
                )));
            }
            body = body.child(tree);
        }
        body
    }
    pub fn private_notes(&self, key: &str, cx: &mut Context<Self>) -> Div {
        let mut body = col().gap(px(16.)).flex_none();
        if let Some(leads) = self.data.ext.imports.get(key) {
            for n in &leads.notes {
                let mut card = self
                    .card()
                    .child(bold(format!("{} · {}", n.provider, n.title)));
                if !n.url.is_empty() {
                    card = card.child(self.label(n.url.clone()));
                }
                card = card.child(n.text.clone()).child(self.check(
                    &format!("lead/{}", n.id),
                    "Share excerpt with this agent",
                    n.share,
                    cx,
                ));
                if self.get("ext_delete_note") == n.id {
                    card = card.child(bold("Remove this private record?")).child(
                        bar()
                            .child(self.button(
                                "Cancel",
                                Choose("ext_delete_note".into(), String::new()),
                                cx,
                            ))
                            .child(self.primary(
                                "Remove",
                                op(TreeFile(format!("remove/{}", n.id))),
                                cx,
                            )),
                    );
                } else {
                    card = card.child(bar().child(self.button(
                        "Remove record",
                        Choose("ext_delete_note".into(), n.id.clone()),
                        cx,
                    )));
                }
                body = body.child(card);
            }
        }
        body
    }
    pub fn share_lead(&mut self, part: &str) -> Result<()> {
        if self.panel.overlay != Some(panels::Layer::Tree) {
            return Err("Open the family tree.".into());
        }
        let leads = self
            .data
            .ext
            .imports
            .get_mut(&self.panel.key)
            .ok_or("No imported tree.")?;
        if part == "tree" {
            leads.shared = !leads.shared;
        } else {
            let note = leads
                .notes
                .iter_mut()
                .find(|n| n.id == part)
                .ok_or("Record unavailable.")?;
            note.share = !note.share;
        }
        self.persist();
        Ok(())
    }
    pub fn tree_file(&mut self, action: &str, cx: &mut Context<Self>) -> Result<()> {
        let key = self.panel.key.clone();
        if self.panel.overlay != Some(panels::Layer::Tree)
            || !self
                .data
                .agents
                .iter()
                .any(|a| a.id == key && a.settings.kind == "Research")
        {
            return Err("Select a saved research agent.".into());
        }
        if action == "lookup" {
            return self.open_record_site(cx);
        }
        if !matches!(action, "confirmed" | "private") && self.agent_busy(&key) {
            return Err("Wait for the active run to finish.".into());
        }
        if action == "remove_tree" {
            if !self.yes("ext_remove_gedcom") {
                return Err("Confirm removal first.".into());
            }
            let leads = self
                .data
                .ext
                .imports
                .get_mut(&key)
                .ok_or("Imported tree unavailable.")?;
            leads.people.clear();
            leads.edges.clear();
            leads.shared = false;
            for field in [
                "ext_remove_gedcom",
                "ext_gedcom_ticket",
                "ext_replace_gedcom",
                "ext_find_import",
                "ext_import_person",
                "ext_import_links",
                "ext_start",
            ] {
                self.put(field, "");
            }
            self.persist();
            self.review_sources(cx);
            return Ok(());
        }
        if let Some(id) = action.strip_prefix("remove/") {
            if id.is_empty() || self.get("ext_delete_note") != id {
                return Err("Confirm removal first.".into());
            }
            let leads = self
                .data
                .ext
                .imports
                .get_mut(&key)
                .ok_or("Record unavailable.")?;
            let index = leads
                .notes
                .iter()
                .position(|n| n.id == id)
                .ok_or("Record unavailable.")?;
            leads.notes.remove(index);
            self.put("ext_delete_note", "");
            self.persist();
            self.review_sources(cx);
            return Ok(());
        }
        if action == "read" {
            return self.read_record(cx);
        }
        if action == "add" {
            let n = Note {
                id: id(),
                provider: match self.get("ext_lookup") {
                    "" | "Other" => self.get("ext_provider"),
                    site => site,
                }
                .trim()
                .to_owned(),
                title: self.get("ext_record_title").trim().to_owned(),
                url: self.get("ext_record_url").trim().to_owned(),
                text: self.get("ext_record_text").trim().to_owned(),
                share: self.yes("ext_record_share"),
            };
            if n.title.is_empty()
                || n.title.len() > 300
                || n.provider.is_empty()
                || n.provider.len() > 180
                || n.text.is_empty()
                || n.text.contains('\0')
                || n.text.chars().count() > 120000
            {
                return Err("Check the provider, title and record text.".into());
            }
            crate::manual_records::allowed_record(&n.provider, &n.url)?;
            let notes = &mut self.data.ext.imports.entry(key).or_default().notes;
            if notes
                .iter()
                .any(|p| normalize(&n.text) == normalize(&p.text))
            {
                return Err("Record already saved.".into());
            }
            notes.push(n);
            self.put("ext_record_page", "1");
            for k in [
                "ext_record_share",
                "ext_read_token",
                "ext_provider",
                "ext_record_title",
                "ext_record_url",
                "ext_record_text",
            ] {
                self.put(k, "");
            }
            self.editor = Editor::default();
            self.persist();
            self.review_sources(cx);
            return Ok(());
        }
        if matches!(action, "import" | "replace") {
            let replace = self
                .data
                .ext
                .imports
                .get(&key)
                .is_some_and(|v| !v.people.is_empty());
            if replace && !(action == "replace" && self.yes("ext_replace_gedcom")) {
                self.put("ext_replace_gedcom", "true");
                self.panel.overlay_scroll = ScrollHandle::new();
                return Ok(());
            }
            self.put("ext_replace_gedcom", "false");
            self.put("ext_remove_gedcom", "false");
            let ticket = id();
            self.put("ext_gedcom_ticket", ticket.clone());
            let request = cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("Import GEDCOM".into()),
            });
            let executor = cx.background_executor().clone();
            cx.spawn(async move |this, cx| {
                let parsed = match request.await {
                    Ok(Ok(Some(paths))) if paths.len() == 1 => {
                        executor.spawn(async move { read_import(&paths[0]) }).await
                    }
                    Ok(Err(_)) => Err("Could not open the GEDCOM picker.".into()),
                    _ => return,
                };
                let _ = this.update(cx, |s, cx| {
                    if s.panel.key != key
                        || s.panel.overlay != Some(panels::Layer::Tree)
                        || s.get("ext_gedcom_ticket") != ticket
                        || !s
                            .data
                            .agents
                            .iter()
                            .any(|a| a.id == key && a.settings.kind == "Research")
                        || s.agent_busy(&key)
                    {
                        return;
                    }
                    match parsed {
                        Ok(mut tree) => {
                            let current = s.data.ext.imports.entry(key).or_default();
                            tree.notes = std::mem::take(&mut current.notes);
                            *current = tree;
                            s.put("ext_remove_gedcom", "false");
                            s.put("ext_import_person", "");
                            s.put("ext_import_links", "0");
                            s.put("ext_start", "0");
                            s.put("ext_find_import", "");
                            s.persist();
                            s.review_sources(cx);
                        }
                        Err(e) => s.error = e,
                    }
                    cx.notify();
                });
            })
            .detach();
            return Ok(());
        }
        if !matches!(action, "private" | "confirmed") {
            return Err("Choose a GEDCOM export.".into());
        }
        let private = action == "private";
        let bytes = export(
            self.data
                .ext
                .families
                .get(&key)
                .ok_or("No indexed people.")?,
            private,
        )?;
        let dir = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let request = cx.prompt_for_new_path(
            &dir,
            Some(if private {
                "private-research.ged"
            } else {
                "confirmed.ged"
            }),
        );
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(path))) = request.await
                && let Err(err) = atomic_write(&path, &bytes)
            {
                let _ = this.update(cx, |s, cx| {
                    s.error = err;
                    cx.notify()
                });
            }
        })
        .detach();
        Ok(())
    }
}

#[::core::prelude::v1::test]
fn private_tree_validation_and_export_keep_relationship_direction() {
    let mut lib = Library::default();
    for (id, name) in [("a", "First Person"), ("b", "Second Person")] {
        lib.people.insert(
            id.into(),
            crate::research::Person {
                name: name.into(),
                detail: String::new(),
                source: String::new(),
                quote: String::new(),
                confirmed: id == "a",
            },
        );
    }
    lib.links.insert(
        "link".into(),
        crate::research::Relationship {
            from: "a".into(),
            to: "b".into(),
            kind: "parent of".into(),
            source: String::new(),
            quote: String::new(),
            confirmed: false,
        },
    );
    let public = String::from_utf8(export(&lib, false).unwrap()).unwrap();
    assert!(!public.contains("Second"));
    assert!(parse(&public).unwrap().edges.is_empty());
    let private = String::from_utf8(export(&lib, true).unwrap()).unwrap();
    let mut copy = parse(&private).unwrap();
    assert_eq!(copy.edges[0], ("I1".into(), "parent".into(), "I2".into()));
    assert!(copy.hints(&lib).is_none());
    copy.shared = true;
    assert!(copy.hints(&lib).unwrap().contains("Second Person"));
    assert!(copy.hints(&Library::default()).is_none());
    assert!(parse(&private.replace("1 CHIL @I2@", "1 CHIL @I9@")).is_err());
    assert!(parse(&private.replace("1 CHIL @I2@", "1 CHIL @I1@")).is_err());
    assert!(parse(&private.replace("0 @I2@ INDI", "0 @I1@ INDI")).is_err());
    assert!(parse("0 HEAD\n0 TRLR").is_err());
}
#[::core::prelude::v1::test]
fn leads_are_private_and_never_added_to_downstream_requests() {
    let mut s = Store::default();
    let a = Agent {
        name: "Source".into(),
        kind: "Research".into(),
        instructions: "Check sources".into(),
        ..Default::default()
    };
    let owner = a.id.clone();
    let mut b = Agent {
        name: "Reader".into(),
        instructions: "Summarize".into(),
        ..Default::default()
    };
    b.policy.upstream.push(owner.clone());
    let other = b.id.clone();
    s.agents.push(a.into());
    s.agents.push(b.into());
    let mut c = Chat {
        agent: owner.clone(),
        messages: vec![Message::new("user", "Go".into())],
        ..Default::default()
    };
    let mut imports = Leads::default();
    imports.notes.push(Note {
        text: "distinctive private lead".into(),
        ..Default::default()
    });
    s.ext.imports.insert(owner.clone(), imports);
    assert!(!s.request(&c).unwrap().to_string().contains("distinctive"));
    s.ext.imports.get_mut(&owner).unwrap().notes[0].share = true;
    assert!(s.request(&c).unwrap().to_string().contains("distinctive"));
    c.agent = other;
    assert!(!s.request(&c).unwrap().to_string().contains("distinctive"));
}

#[::core::prelude::v1::test]
fn import_picker_finds_dates_and_shows_each_relative_with_the_stored_direction() {
    let mut text = String::from(
        "0 HEAD\n0 @p@ INDI\n1 NAME Alex /River/\n1 BIRT\n2 DATE 10 MAY 1903\n1 DEAT\n2 DATE 1988\n0 @s@ INDI\n1 NAME Morgan /River/\n",
    );
    for i in 0..115 {
        text.push_str(&format!("0 @c{i}@ INDI\n1 NAME Child /{i}/\n"));
    }
    text.push_str("0 @F@ FAM\n1 HUSB @p@\n1 WIFE @s@\n");
    for i in 0..115 {
        text.push_str(&format!("1 CHIL @c{i}@\n"));
    }
    text.push_str("0 TRLR");
    let tree = parse(&text).unwrap();
    assert_eq!(tree.people_page("", 0).0.len(), PEOPLE_PAGE);
    assert_eq!(tree.people_page("", PEOPLE_PAGE).0.len(), 17);
    assert_eq!(
        tree.people_page("1988", 0).0,
        vec![("p".into(), "Alex River · 10 MAY 1903 · 1988".into())]
    );
    assert_eq!(tree.people_page("c114", 0).1, 1);
    let (start, count) = tree.relatives("p", 0);
    assert!(start.contains("Alex River and spouse Morgan River"));
    assert_eq!(count, 116);
    let rows = (0..count)
        .step_by(LINK_PAGE)
        .map(|i| tree.relatives("p", i).0)
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(rows.lines().count(), 116);
    assert!(rows.contains("Child 114 has parent Alex River"));
    assert!(!tree.shared);
    assert!(
        tree.relatives("c114", 0)
            .0
            .contains("Child 114 has parent Morgan River")
    );
}

#[::core::prelude::v1::test]
fn reading_a_private_import_rejects_oversized_and_non_utf8_files() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("tree.ged");
    std::fs::write(&file, b"0 HEAD\n0 @a@ INDI\n1 NAME Example\n0 TRLR").unwrap();
    let tree = read_import(&file).unwrap();
    assert_eq!(tree.people.len(), 1);
    assert!(!tree.shared);
    std::fs::write(&file, b"0 HEAD\n0 @a@ INDI\n1 NAME \xff\n0 TRLR").unwrap();
    assert!(read_import(&file).is_err());
    std::fs::File::create(&file)
        .unwrap()
        .set_len(5_000_001)
        .unwrap();
    assert!(read_import(&file).is_err());
    assert!(read_import(dir.path()).is_err());
}
