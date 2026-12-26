// A public-document session is local to one request. WebKit lays out an
// offline document. Only the permission-checked HTTPS reader can do IO.
use crate::{capabilities::Grants, engine, platform, services, store::*};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use url::Url;
#[path = "browser_resources.rs"]
pub(crate) mod resources;

#[derive(Default)]
pub struct Session {
    bundle: resources::Bundle,
    url: Option<Url>,
    help: Option<Url>,
    root: Option<String>,
    source: String,
    reviewed: bool,
    interactions: Option<Vec<Value>>,
    toggles: Vec<u16>,
    dom: Value,
    inputs: BTreeMap<u64, BTreeMap<String, (u64, String)>>,
    zoom: u32,
    top: i64,
}
fn int(a: &Value, k: &str, default: i64, min: i64, max: i64) -> Result<i64> {
    match a.get(k) {
        None if (min..=max).contains(&default) => Ok(default),
        Some(v) if v.as_i64().is_some_and(|x| (min..=max).contains(&x)) => Ok(v.as_i64().unwrap()),
        _ => Err(format!("Check {k}.")),
    }
}
pub(crate) fn public(base: &Url, address: &str) -> Result<Url> {
    let mut url = base.join(address).map_err(|_| "Invalid link.")?;
    url.set_fragment(None);
    if url.origin() != base.origin()
        || url.as_str().len() > 4096
        || url.query_pairs().any(|(key, _)| {
            let k = key.to_ascii_lowercase();
            matches!(k.as_str(), "key" | "code" | "auth")
                || [
                    "password",
                    "token",
                    "secret",
                    "authorization",
                    "signature",
                    "credential",
                    "api_key",
                    "session",
                    "cookie",
                ]
                .iter()
                .any(|p| k.contains(p))
        })
    {
        return Err("Use a public same-site link without credentials.".into());
    }
    services::public_url(url.as_str())
}
fn allowed(a: &Value) -> Result<&str> {
    let verb = a["action"].as_str().ok_or("Choose a browser action.")?;
    let fields: &[&str] = match verb {
        "open" => &["url", "refresh", "javascript"],
        "load" => &["url"],
        "fill" => &["ref", "value"],
        "click" => &["ref"],
        "inspect" => &["offset", "controlOffset", "choiceOffset"],
        "zoom" => &["percent"],
        "scroll" => &["delta"],
        "capture" => &[],
        _ => {
            return Err("Choose open, load, inspect, fill, click, scroll, zoom or capture.".into());
        }
    };
    if a.as_object()
        .unwrap()
        .keys()
        .any(|k| !matches!(k.as_str(), "tool" | "action") && !fields.contains(&k.as_str()))
    {
        return Err("Invalid fields for the browser action.".into());
    }
    Ok(verb)
}
// A resize can hide or replace controls. Keep entered values only when the
// references, names, labels and options remain the same in the new layout.
fn same_controls(before: &Value, after: &Value) -> bool {
    let (Some(a), Some(b)) = (before["controls"].as_array(), after["controls"].as_array()) else {
        return false;
    };
    a.len() == b.len()
        && a.iter().zip(b).all(|(left, right)| {
            [
                "ref",
                "name",
                "form",
                "kind",
                "identity",
                "type",
                "label",
                "action",
                "href",
                "options",
                "index",
                "expanded",
                "pageField",
                "pageValue",
            ]
            .iter()
            .all(|key| left[*key] == right[*key])
        })
}
// Only the selected, visible submitter can supply a page parameter.
// Never serialize hidden controls, cookies or the complete source form.
fn page_button(button: &Value) -> Result<(&str, &str)> {
    const INVALID: &str = "Invalid page control.";
    let field = button["pageField"].as_str().ok_or(INVALID)?;
    let value = button["pageValue"].as_str().ok_or(INVALID)?;
    if !matches!(
        field.to_ascii_lowercase().as_str(),
        "p" | "page"
            | "pagenumber"
            | "page_number"
            | "pageindex"
            | "page_index"
            | "offset"
            | "start"
    ) || !(1..=8).contains(&value.len())
        || !value.bytes().all(|v| v.is_ascii_digit())
    {
        return Err(INVALID.into());
    }
    Ok((field, value))
}
fn field_value<'a>(control: &'a Value, value: &'a str) -> Result<&'a str> {
    if control["kind"] == "select" {
        let mut matches = control["options"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|v| v["label"] == value || v["value"] == value)
            .filter_map(|v| v["value"].as_str());
        let selected = matches.next().ok_or("Choose a listed option.")?;
        if matches.any(|v| v != selected) {
            return Err("Choose a unique filter value.".into());
        }
        return Ok(selected);
    }
    if !value.is_empty() {
        if control["type"] == "number" && !value.parse::<f64>().is_ok_and(f64::is_finite) {
            return Err("Enter a number.".into());
        }
        if control["type"] == "date"
            && time::Date::parse(
                value,
                &time::format_description::parse_borrowed::<2>("[year]-[month]-[day]").unwrap(),
            )
            .is_err()
        {
            return Err("Use a calendar date in YYYY-MM-DD format.".into());
        }
    }
    Ok(value)
}
impl Session {
    pub fn viewport(&self) -> Result<(Vec<u8>, Value)> {
        let url = self
            .url
            .as_ref()
            .ok_or("Open a page with Research Browser first.")?;
        if self.reviewed {
            return Err("Open a research page before reading the screen.".into());
        }
        if !(50..=300).contains(&self.zoom) || self.dom["gated"] == true {
            return Err("Open a public research page first.".into());
        }
        let width = 144000 / self.zoom;
        let fields: Vec<_> = self
            .inputs
            .iter()
            .flat_map(|(form, values)| {
                values.iter().map(move |(name, (reference, value))| {
                    json!({
                        "ref":reference,"form":form,"name":name,"value":value
                    })
                })
            })
            .collect();
        let (result, entered) = if let Some(events) = &self.interactions {
            (
                platform::interactive_report(
                    &self.source,
                    width,
                    events,
                    Some(self.top),
                    Some(&self.bundle),
                )?,
                events.iter().filter(|e| e["action"] == "fill").count(),
            )
        } else {
            (
                platform::research_report(
                    &self.source,
                    width,
                    &self.toggles,
                    Some((self.top, &fields)),
                )?,
                fields.len(),
            )
        };
        if result["restoredFields"].as_u64() != Some(entered as u64) {
            return Err("Search controls changed. Inspect the page again.".into());
        }
        let bytes = self.verify_viewport(&result)?;
        Ok((
            bytes,
            json!({"url":url.as_str(),"title":self.dom["title"],"zoom":self.zoom,"scrollTop":self.top,"enteredFields":entered}),
        ))
    }
    fn verify_viewport(&self, result: &Value) -> Result<Vec<u8>> {
        use base64::{Engine, engine::general_purpose::STANDARD};
        if result["gated"] == true
            || result["scrollTop"] != self.top
            || result["title"] != self.dom["title"]
            || result["text"] != self.dom["text"]
            || result["width"] != self.dom["width"]
            || result["height"] != self.dom["height"]
            || !same_controls(&self.dom, result)
        {
            return Err("Page changed or restricted. Inspect the page again.".into());
        }
        let bytes = STANDARD
            .decode(
                result["viewportPNG"]
                    .as_str()
                    .ok_or("Research page image unavailable.")?,
            )
            .map_err(|_| "Invalid research viewport.")?;
        if bytes.len() > 16_777_216 || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err("Invalid research viewport.".into());
        }
        Ok(bytes)
    }
    fn open(
        &mut self,
        mut url: Url,
        javascript: bool,
        load: &mut impl FnMut(&mut Url) -> Result<String>,
        render: &mut impl FnMut(&str, u32, &[u16]) -> Result<Value>,
    ) -> Result<()> {
        *self = Self {
            root: self.root.take(),
            ..Default::default()
        };
        let mut source = load(&mut url).inspect_err(|e| {
            if e == "This site requires manual access. No source was captured." {
                self.help = Some(url.clone());
            }
        })?;
        if source.len() > 1_048_576 || source.contains('\0') {
            return Err("Choose an HTML page up to 1 MB.".into());
        }
        // Render an inline frame as its own inert document, at most once.
        // Keep the wrapper URL as the base for relative controls and citations.
        let mut dom = render(&source, 1440, &[])?;
        for depth in 0..=1 {
            let text = dom["text"].as_str().unwrap_or_default();
            // A plain script requirement is different from a challenge or login.
            // Always check the rendered result again in interactive_report.
            let needs_script = javascript
                && matches!(
                    text.trim_end_matches('.')
                        .trim()
                        .to_ascii_lowercase()
                        .as_str(),
                    "javascript is required" | "please enable javascript" | "enable javascript"
                );
            if dom["gated"] == true
                || crate::crawler::challenge(
                    dom["title"].as_str().unwrap_or_default(),
                    if needs_script { "" } else { text },
                )
            {
                self.help = Some(url);
                return Err("This site requires manual access. No source was captured.".into());
            }
            let Some(Value::String(child)) =
                dom.as_object_mut().and_then(|o| o.remove("inlineDocument"))
            else {
                break;
            };
            if depth == 1 || child.trim().is_empty() {
                break;
            }
            if child.len() > 1_048_576 || child.contains('\0') {
                return Err("Choose an HTML page up to 1 MB.".into());
            }
            dom = render(&child, 1440, &[])?;
            source = child;
        }
        // Static inspection above must reject access challenges before
        // executing any inline code. Only the model can request this mode.
        if javascript {
            self.bundle.base = url[url::Position::BeforePath..].to_owned();
            self.bundle.prepare(&mut source, &mut dom);
            let result = platform::interactive_report(&source, 1440, &[], None, Some(&self.bundle));
            dom = result.inspect_err(|_| self.help = Some(url.clone()))?;
            self.interactions = Some(vec![]);
        }
        // A search page may have only inputs and an icon submitter. Its
        // controls are useful, but an empty document is never evidence.
        let navigable = (javascript && dom["resources"].as_array().is_some_and(|r| !r.is_empty()))
            || dom["controls"].as_array().is_some_and(|controls| {
                if javascript && !controls.is_empty() {
                    return true;
                }
                controls.iter().any(|el| match el["kind"].as_str() {
                    Some("link") => el["href"]
                        .as_str()
                        .is_some_and(|href| public(&url, href).is_ok_and(|target| target != url)),
                    Some("button") => {
                        el["action"]
                            .as_str()
                            .is_some_and(|href| public(&url, href).is_ok())
                            && (page_button(el).is_ok()
                                || controls.iter().any(|v| {
                                    v["form"] == el["form"]
                                        && matches!(v["kind"].as_str(), Some("field" | "select"))
                                }))
                    }
                    _ => false,
                })
            });
        if (dom["text"].as_str().is_none_or(|s| s.trim().is_empty())
            && dom["inlineImage"] != true
            && !navigable)
            || !dom["controls"].is_array()
        {
            self.help = Some(url);
            return Err("No readable page.".into());
        }
        self.source = source;
        self.top = dom["scrollTop"].as_i64().unwrap_or_default();
        self.dom = dom;
        self.url = Some(url);
        self.zoom = 100;
        Ok(())
    }
    fn interact(&mut self, step: Value) -> Result<()> {
        let mut events = self
            .interactions
            .take()
            .ok_or("Open an interactive page first.")?;
        events.push(step);
        match platform::interactive_report(
            &self.source,
            144000 / self.zoom,
            &events,
            None,
            Some(&self.bundle),
        ) {
            Ok(dom) => {
                self.top = dom["scrollTop"].as_i64().unwrap_or_default();
                self.dom = dom;
                self.interactions = Some(events);
                Ok(())
            }
            Err(error) => {
                *self = Self {
                    help: self.url.take(),
                    root: self.root.take(),
                    ..Default::default()
                };
                Err(error)
            }
        }
    }
    fn step(
        &mut self,
        g: &Grants,
        a: &Value,
        mut load: impl FnMut(&mut Url) -> Result<String>,
        mut render: impl FnMut(&str, u32, &[u16]) -> Result<Value>,
    ) -> Result<Value> {
        let action = allowed(a)?;
        let mut jump = None;
        if action == "open" {
            let raw = a["url"].as_str().ok_or("Supply a public URL.")?;
            if !g
                .policy
                .sources
                .iter()
                .chain(g.discovered.borrow().iter())
                .any(|s| s == raw)
            {
                return Err("Source URL not authorized.".into());
            }
            let url = public(&services::public_url(raw)?, raw)?;
            if a.get("refresh").is_some_and(|v| !v.is_boolean()) {
                return Err("Use true or false for refresh.".into());
            }
            if a.get("javascript").is_some_and(|v| !v.is_boolean()) {
                return Err("Use true or false for javascript.".into());
            }
            let javascript = a["javascript"] == true;
            if !javascript
                && a["refresh"] != true
                && let Some(saved) = crate::crawler::saved_read(g, url.as_str(), now())
            {
                *self = Self::default();
                return Ok(saved);
            }
            self.root = Some(raw.into());
            self.open(url, javascript, &mut load, &mut render)?;
        } else {
            let reviewed_link = self.reviewed
                && action == "click"
                && a["ref"]
                    .as_u64()
                    .filter(|n| (1..=100).contains(n))
                    .is_some_and(|n| self.dom["controls"][n as usize - 1]["kind"] == "link");
            if self.reviewed && !reviewed_link && !matches!(action, "inspect" | "capture") {
                return Err(
                    "The shared text has no live controls. Use inspect or open a public page."
                        .into(),
                );
            }
            let base = self
                .url
                .as_ref()
                .ok_or("Open a research page first.")?
                .clone();
            match action {
                "zoom" => {
                    let zoom = int(a, "percent", 0, 50, 300)? as u32;
                    let dom = if let Some(events) = &self.interactions {
                        platform::interactive_report(
                            &self.source,
                            144000 / zoom,
                            events,
                            None,
                            Some(&self.bundle),
                        )?
                    } else {
                        render(&self.source, 144000 / zoom, &self.toggles)?
                    };
                    if dom["gated"] == true || !dom["controls"].is_array() {
                        return Err("The resized page is not accessible.".into());
                    }
                    if !same_controls(&self.dom, &dom) {
                        self.inputs.clear();
                    }
                    self.top = dom["scrollTop"].as_i64().unwrap_or_default();
                    self.dom = dom;
                    self.zoom = zoom;
                }
                "scroll" => {
                    let delta = int(a, "delta", 4000, -3000, 3000)?;
                    if self.interactions.is_some() {
                        self.interact(json!({"action":"scroll","delta":delta}))?;
                    } else {
                        self.top = (self.top + delta)
                            .clamp(0, (self.dom["height"].as_i64().unwrap_or(0) - 900).max(0));
                    }
                }
                "click" | "fill" => {
                    let n = int(a, "ref", 0, 1, 100)?;
                    let el = &self.dom["controls"][(n - 1) as usize];
                    if el["ref"] != n {
                        return Err("Unknown control. Inspect this document.".into());
                    }
                    match (action, el["kind"].as_str()) {
                        ("click", Some("button")) | ("fill", Some("field" | "select"))
                            if self.interactions.is_some() =>
                        {
                            let identity = el["identity"]
                                .as_str()
                                .filter(|v| !v.is_empty())
                                .ok_or("Invalid interactive control.")?;
                            let mut step = json!({"ref":n,"action":action,"identity":identity});
                            if action == "fill" {
                                let value = a["value"]
                                    .as_str()
                                    .filter(|s| {
                                        s.chars().count() <= 500 && !s.chars().any(char::is_control)
                                    })
                                    .ok_or("Supply a short public search value.")?;
                                let selected = field_value(el, value)?;
                                step["value"] = json!(selected);
                                if el["kind"] == "select" {
                                    let option = el["options"]
                                        .as_array()
                                        .and_then(|options| {
                                            options.iter().find(|v| v["value"] == selected)
                                        })
                                        .ok_or("Choose a listed option.")?;
                                    step["choice"] = option["label"].clone();
                                }
                            }
                            self.interact(step)?;
                        }
                        ("click", Some("disclosure")) => {
                            if self.toggles.len() >= 100 {
                                return Err("Reopen the page to continue.".into());
                            }
                            let index = int(el, "index", -1, 0, u16::MAX as i64)? as u16;
                            let mut toggles = self.toggles.clone();
                            toggles.push(index);
                            let dom = render(&self.source, 144000 / self.zoom, &toggles)?;
                            if dom["gated"] == true || !dom["controls"].is_array() {
                                return Err("This section requires manual access.".into());
                            }
                            // A section can reveal a different set of form fields.
                            self.inputs.clear();
                            self.top = self
                                .top
                                .min((dom["height"].as_i64().unwrap_or_default() - 900).max(0));
                            self.dom = dom;
                            self.toggles = toggles;
                        }
                        ("click", Some("anchor")) => {
                            let top = int(el, "top", -1, 0, i32::MAX as i64)?;
                            let offset = int(el, "offset", -1, 0, 199999)? as usize;
                            self.top = top.min(
                                self.dom["height"]
                                    .as_i64()
                                    .unwrap_or(0)
                                    .saturating_sub(900)
                                    .max(0),
                            );
                            jump = Some(offset);
                        }
                        ("click", Some("link")) => {
                            let next =
                                public(&base, el["href"].as_str().ok_or("Unavailable link.")?)?;
                            self.open(next, false, &mut load, &mut render)?;
                        }
                        ("fill", Some("field" | "select")) => {
                            let value = a["value"]
                                .as_str()
                                .filter(|s| {
                                    s.chars().count() <= 500 && !s.chars().any(char::is_control)
                                })
                                .ok_or("Supply a short public search value.")?;
                            let value = field_value(el, value)?;
                            let name = el["name"].as_str().ok_or("Missing field name.")?;
                            self.inputs
                                .entry(el["form"].as_u64().ok_or("Missing form.")?)
                                .or_default()
                                .insert(name.into(), (n as u64, value.into()));
                        }
                        ("click", Some("button")) => {
                            let mut inputs = self
                                .inputs
                                .get(&el["form"].as_u64().ok_or("Missing form.")?)
                                .cloned()
                                .unwrap_or_default();
                            if el.get("pageField").is_some() || el.get("pageValue").is_some() {
                                let (field, value) = page_button(el)?;
                                if inputs
                                    .insert(field.into(), (n as u64, value.into()))
                                    .is_some()
                                {
                                    return Err("Ambiguous page selection.".into());
                                }
                            }
                            if inputs.is_empty() {
                                return Err("Fill a search field first.".into());
                            }
                            let mut next =
                                public(&base, el["action"].as_str().ok_or("Missing search URL.")?)?;
                            next.set_query(None);
                            next.query_pairs_mut().extend_pairs(
                                inputs.into_iter().map(|(name, (_, value))| (name, value)),
                            );
                            self.open(
                                public(&base, next.as_str())?,
                                false,
                                &mut load,
                                &mut render,
                            )?;
                        }
                        _ => return Err("Control does not support that action.".into()),
                    }
                }
                _ => {}
            }
        }
        let url = self.url.as_ref().unwrap().as_str();
        let text = self.dom["text"].as_str().unwrap_or_default();
        if action == "capture" {
            if text.trim().is_empty() {
                return Err("No page text. Use Document Reader screen for an image.".into());
            }
            let record = json!({"url":url,"title":self.dom["title"],"text":text,"version":engine::version(text),"checked":now(),"method":"browser"});
            let mut docs = g.sources.borrow_mut();
            if !docs
                .iter()
                .any(|d| d["url"] == record["url"] && d["text"] == record["text"])
            {
                docs.push(record.clone());
            }
            return Ok(record);
        }
        let offset = jump.unwrap_or(int(a, "offset", 0, 0, 200000)? as usize);
        let start = int(a, "controlOffset", 0, 0, 99)? as usize;
        let controls = self.dom["controls"].as_array().unwrap();
        let choice_start = int(a, "choiceOffset", 0, 0, 499)? as usize;
        let rows = controls
            .iter()
            .skip(start)
            .take(10)
            .map(|e| {
                let mut item = e.clone();
                if let Some(record) = item.as_object_mut() {
                    record.remove("index");
                    record.remove("identity");
                    record.remove("top");
                    record.remove("offset");
                }
                for key in ["href", "action"] {
                    if let Some(address) = e[key].as_str() {
                        item[key] = public(self.url.as_ref().unwrap(), address)
                            .map(|url| json!(url.as_str()))
                            .unwrap_or_default();
                    }
                }
                if item["kind"] == "select" {
                    let choices = item
                        .as_object_mut()
                        .and_then(|obj| obj.remove("options"))
                        .unwrap_or_default();
                    if choices
                        .as_array()
                        .is_some_and(|v| v.len() > choice_start + 20)
                    {
                        item["nextChoiceOffset"] = json!(choice_start + 20);
                    }
                    item["choices"] = json!(
                        choices
                            .as_array()
                            .into_iter()
                            .flatten()
                            .skip(choice_start)
                            .take(20)
                            .map(|v| &v["label"])
                            .collect::<Vec<_>>()
                    );
                }
                item["visible"] = json!(
                    e["y"]
                        .as_i64()
                        .is_some_and(|y| (self.top..self.top + 900).contains(&y))
                );
                if let Some(form) = e["form"].as_u64()
                    && let Some(name) = e["name"].as_str()
                    && let Some((reference, value)) =
                        self.inputs.get(&form).and_then(|v| v.get(name))
                    && e["ref"] == *reference
                {
                    item["value"] = json!(value);
                }
                item
            })
            .collect::<Vec<_>>();
        let mut result = json!({"url":url,"title":self.dom["title"],"offset":offset,"text":text.chars().skip(offset).take(5000).collect::<String>(),"nextOffset":(offset+5000<text.chars().count()).then_some(offset+5000),"controls":rows,"nextControlOffset":(start+10<controls.len()).then_some(start+10),"scrollTop":self.top,"zoom":self.zoom});
        if self.interactions.is_some() {
            result["javascript"] = json!(true);
            result["resources"] = json!(self.pending().iter().map(Url::as_str).collect::<Vec<_>>());
        }
        if action == "open" && a["url"] != url {
            result["requestedUrl"] = a["url"].clone();
        }
        if self.reviewed {
            result["userApproved"] = json!(true);
            result["live"] = json!(false);
        }
        Ok(result)
    }
}
// The plan can cite the full text of a successfully inspected public page.
// The model still sees only the requested excerpt and the version number.
fn save_inspection(g: &Grants, session: &Session, result: &mut Value) {
    let Some(url) = session.url.as_ref() else {
        return;
    };
    let Some(text) = session.dom["text"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
    else {
        return;
    };
    if result["url"] != url.as_str() || result["cached"] == true || session.dom["gated"] == true {
        return;
    }
    let checked = now();
    let mut pages = g.sources.borrow_mut();
    let existing = pages
        .iter()
        .rev()
        .find(|p| p["url"] == url.as_str() && p["text"] == text);
    let version = if let Some(p) = existing {
        crate::crawler::version_id(p)
    } else {
        let page = json!({"url":url.as_str(),"title":session.dom["title"],"text":text,"checked":checked,"version":engine::version(text),"method":"browser"});
        let version = crate::crawler::version_id(&page);
        pages.push(page.clone());
        result["savedPage"] = page;
        version
    };
    result["versionId"] = json!(version);
    result["checked"] = json!(checked);
}

fn inspect(
    scope: &Scope,
    a: &Value,
    load: impl FnMut(&mut Url) -> Result<String>,
    render: impl FnMut(&str, u32, &[u16]) -> Result<Value>,
) -> Result<Value> {
    let g = &scope.grants;
    let mut session = g.browser.borrow_mut();
    let mut result = match session.step(g, a, load, render) {
        Ok(result) => result,
        Err(error)
            if matches!(
                error.as_str(),
                "This site requires manual access. No source was captured." | "No readable page."
            ) && session.help.is_some() =>
        {
            return Ok(
                json!({"status":"manual_access_required","url":session.help.as_ref().map(Url::as_str),"verified":false,"requiresUser":true,"reason":error,"availableAction":"assist"}),
            );
        }
        Err(e) => return Err(e),
    };
    if scope.tools.iter().any(|k| k == "research_plan") && a["action"] != "capture" {
        save_inspection(g, &session, &mut result);
    }
    Ok(result)
}
#[cfg(test)]
pub fn run(scope: &Scope, a: &Value) -> Result<Value> {
    run_checked(scope, a, || Ok(()))
}
pub fn run_checked(
    scope: &Scope,
    a: &Value,
    mut check: impl FnMut() -> Result<()>,
) -> Result<Value> {
    let receipt = if a["action"] == "load" {
        allowed(a)?;
        Some(
            scope
                .grants
                .browser
                .borrow_mut()
                .resource(&scope.grants, a, |url| resources::read(url, &mut check))?,
        )
    } else {
        None
    };
    let observation = json!({"action":"inspect"});
    let mut result = inspect(
        scope,
        if receipt.is_some() { &observation } else { a },
        |url| services::load_public(&scope.grants, url, 1_048_576, &mut check),
        |html, width, toggles| platform::research_report(html, width, toggles, None),
    )?;
    if let Some(receipt) = receipt {
        result["loaded"] = receipt;
    }
    Ok(result)
}
#[test]
fn browser_requires_allowed_source_and_only_known_fields() {
    let mut session = Session::default();
    let g = Grants::default();
    for a in [
        json!({"action":"open","url":"https://example.org/"}),
        json!({"action":"inspect","script":"no"}),
        json!({"action":"click","ref":1}),
        json!({"action":"fill","ref":0,"value":"a"}),
    ] {
        assert!(
            session
                .step(
                    &g,
                    &a,
                    |_| panic!("unexpected request"),
                    |_, _, _| panic!("unexpected layout")
                )
                .is_err()
        );
    }
    let base = services::public_url("https://example.org/").unwrap();
    for url in [
        "//another.example.org/",
        "file:///tmp",
        "?authToken=x",
        "?%63ode=x",
        "?KEY=x",
        "?auth=x",
        "https://no@example.org/",
    ] {
        assert!(public(&base, url).is_err());
    }
}

#[test]
fn only_numeric_page_buttons_can_contribute_a_parameter() {
    assert_eq!(
        page_button(&json!({"pageField":"pageIndex","pageValue":"007"})).unwrap(),
        ("pageIndex", "007")
    );
    for (k, v) in [
        ("session", "1"),
        ("page", ""),
        ("page", "2&foo=3"),
        ("offset", "123456789"),
        ("page", "-1"),
    ] {
        assert!(page_button(&json!({"pageField":k,"pageValue":v})).is_err());
    }
}
#[test]
fn search_filter_types_are_unambiguous() {
    let select = json!({"kind":"select","options":[{"label":"West","value":"1"},{"label":"West","value":"2"}]});
    assert!(field_value(&select, "West").is_err());
    assert!(field_value(&select, "3").is_err());
    assert_eq!(field_value(&select, "2").unwrap(), "2");
    assert!(field_value(&json!({"type":"date"}), "2025-02-29").is_err());
    assert!(field_value(&json!({"type":"date"}), "2024-02-29").is_ok());
    for invalid in ["twenty", "inf", "NaN", "1e999"] {
        assert!(field_value(&json!({"type":"number"}), invalid).is_err());
    }
}

#[test]
fn inspect_more_choices_and_forget_stale_filters() {
    let mut session = Session::default();
    let mut g = Grants::default();
    g.policy.sources = vec!["https://example.org/".into()];
    let mut run = |a: Value| {
        session.step(&g,&a,|url|{
        assert_eq!(url.as_str(),"https://example.org/");
        Ok("search".into())
    },|_,width,_|Ok(json!({"text":"Results","controls":[
        {"ref":1,"kind":"select","name":"state","form":0,"y":width,"options":(0..25).map(|i|json!({"label":format!("State {i}"),"value":i.to_string()})).collect::<Vec<_>>()},
        {"ref":2,"kind":"button","form":0,"action":if width<900{"/changed"}else{"/search"}},
        {"ref":3,"kind":"link","href":"/?%63ode=private"}
    ]})))
    };
    let initial = run(json!({"action":"open","url":"https://example.org/"})).unwrap();
    assert_eq!(initial["controls"][0]["nextChoiceOffset"], 20);
    assert!(!initial.to_string().contains("private"));
    let next = run(json!({"action":"inspect","choiceOffset":20})).unwrap();
    assert_eq!(next["controls"][0]["choices"][4], "State 24");
    assert!(next["controls"][0].get("options").is_none());
    run(json!({"action":"fill","ref":1,"value":"State 24"})).unwrap();
    let zoom = run(json!({"action":"zoom","percent":125})).unwrap();
    assert_eq!(zoom["controls"][0]["value"], "24");
    let changed = run(json!({"action":"zoom","percent":200})).unwrap();
    assert!(changed["controls"][0].get("value").is_none());
    assert!(run(json!({"action":"click","ref":2})).is_err());
}

#[cfg(all(target_os = "macos", feature = "snapshots"))]
#[test]
#[ignore = "Runs an isolated WebKit renderer using the snapshot binary"]
fn offline_search_controls() {
    let mut session = Session::default();
    let mut g = Grants::default();
    g.policy.sources = vec![
        "https://example.org/".into(),
        "https://example.org/gate".into(),
        "https://example.org/folds".into(),
        "https://example.org/sections".into(),
        "https://example.org/controls".into(),
        "https://example.org/labels".into(),
        "https://example.org/empty-form".into(),
        "https://example.org/results".into(),
        "https://example.org/panels".into(),
        "https://example.org/frame".into(),
        "https://example.org/linked".into(),
        "https://example.org/hidden".into(),
        "https://example.org/locked".into(),
        "https://example.org/other".into(),
    ];
    let mut run = |a: Value| {
        session.step(&g,&a,|url|match url.as_str(){
        "https://example.org/"=>Ok(r#"<title>Search</title><form method="get" action="/search"><input type="search" aria-label="Query" name="q"><button type="submit">Search</button>
        <select name="region" aria-label="Region"><option value="n">North</option><option disabled>Other</option></select>
        <input type="date" name="date"><input type="search" name="auth"><input type="search" name="q2" readonly>
        </form><a href="https://other.example.org/">Other site</a>
        <a href="/?%6bey=x">Continue</a><a download href="/find">Get</a><script>document.body.innerHTML='changed'</script>"#.into()),
        "https://example.org/search?date=2024-02-29&q=public+text&region=n"=>Ok(format!("<p>Found one result.</p><p>{}</p>","text ".repeat(34000))),
        "https://example.org/labels"=>Ok(r##"
          <span id="topic">Search</span> <span id="more">books</span>
          <span hidden id="hidden">Private</span>
          <form action="/catalog"><input type=search name=q aria-labelledby="topic more">
          <button aria-labelledby="topic" style="width:40px;height:20px"></button>
          <button aria-labelledby="hidden" style="width:40px;height:20px"></button>
          <button aria-labelledby="topic">Delete</button></form>
          <a href="#part">Contents</a><a href="#top">Start</a><a name="part">Chapter</a>"##.into()),
        "https://example.org/controls"=>Ok(r#"<form action="/catalog"><input type=search name=q placeholder="Query"><input type=submit value="View results"><input type=hidden name=token value=private></form>"#.into()),
        "https://example.org/empty-form"=>Ok(r#"<form action="/catalog"><input type=hidden name=q value=private><input type=submit value=Search></form>"#.into()),
        "https://example.org/catalog?q=public"=>Ok(r#"<p>Results</p><form action="/catalog/2"><button>Next</button>
           <button formaction="/catalog/first">Previous</button><input type=hidden name=token value=private>
           <button formaction="//other.example.org/">Next</button>
           <button formaction="/catalog?token=private">View</button>
           <button formmethod=post formaction="/catalog">View</button>
           <button formaction="/delete">View</button></form>
           <form target="_blank" action="/catalog/3"><button>Next</button></form>"#.into()),
        "https://example.org/catalog/2"=>Ok("<p>More books</p>".into()),
        "https://example.org/sections"=>Ok(r##"<p>Library 🗂</p>
            <a href="#r%C3%A9cord">Read more</a><a href="#missing">Missing</a><a href="#hidden">Hidden</a>
            <a href="#%zz">Broken</a><a href="#token=private">Restricted</a><span id=hidden hidden>Not open</span>
            <form method="get"><input name="q" type="search" placeholder="Query"></form>
            <button type="button" popovertarget="volumes">Volumes</button>
            <div popover id="volumes"><p>Second volume</p><a href="/volume">Open item</a></div>
            <button type="button" popovertarget="signin">Access</button>
            <div popover id="signin"><input type="password"></div>
            <div style="height:1400px"></div><h2 id="récord">Récord 🗂</h2><p>Public entry</p><a href="#">Top</a>
            <div style="height:1200px"></div>"##.into()),
        "https://example.org/panels"=>Ok(r#"
            <button commandfor="index" command="show-modal">View index</button>
            <button commandfor="account" command="show-modal">View account</button>
            <button commandfor="index" command="--other">Other</button>
            <button commandfor="index" command="show-modal" aria-disabled="true">Disabled</button>
            <a href="/volume">Volume</a>
            <dialog id="index"><h2>Public index</h2>
              <button commandfor="list" command="toggle-popover">View titles</button>
              <div id="list" popover>Saved titles</div>
              <button commandfor="index" command="close">Close</button>
            </dialog>
            <dialog id="account"><input type="password"></dialog>"#.into()),
        "https://example.org/folds"=>Ok(r#"<details><summary>Index</summary><p>First volume</p>
        <details><summary>Catalogue</summary><a href="/volume">Read item</a></details></details>
        <details><summary>More</summary><span>Verify you are human</span></details>"#.into()),
        "https://example.org/results"=>Ok(r#"<form action="/list"><input type="hidden" name="user" value="private">
            <button name="pageNumber" value="3">Next page</button><button name="offset" value="20">Previous</button>
            <button name="page" value="2" formaction="/different">Next</button>
            <button name="page" value="2" formaction="//different.example.org/list">Next</button>
            <button name="page" value="2" formaction="/download">Next</button>
            <button name="page" value="2" formaction="/different" formmethod="post">Next</button>
            <button name="page" value="2" formaction="/different" formtarget="_blank">Next</button>
            <button name="page" value="2" formaction="/different?%74oken=private">Next</button>
            <button name="key" value="1">Next</button>
            <button name="page" value="a">Next</button>
            <button disabled name="offset" value="10">Next</button></form>
            <form action="/post" method="post"><button name="page" value="2">Next</button></form>"#.into()),
        "https://example.org/different?page=2"=>Ok("<p>Second page</p>".into()),
        "https://example.org/list?pageNumber=3"=>Ok("<p>Third page</p>".into()),
        "https://example.org/list?offset=20"=>Ok("<p>Previous page</p>".into()),
        "https://example.org/frame"=>Ok(r#"<iframe srcdoc="&lt;title&gt;Volume&lt;/title&gt;&lt;p&gt;Public entry&lt;/p&gt;&lt;a href='/list?pageNumber=3'&gt;Next&lt;/a&gt;&lt;script&gt;document.body.innerHTML='changed'&lt;/script&gt;"></iframe>"#.into()),
        "https://example.org/linked"=>Ok(r#"<iframe src="/list?pageNumber=3" title="Volume"></iframe>"#.into()),
        "https://example.org/hidden"=>Ok(r#"<p>Folder</p><iframe hidden srcdoc="Private"></iframe><iframe sandbox srcdoc="Private"></iframe>"#.into()),
        "https://example.org/locked"=>Ok(r#"<p>Welcome</p><iframe srcdoc="&lt;input type=password&gt;Private"></iframe>"#.into()),
        "https://example.org/other"=>Ok(r#"<iframe src="https://elsewhere.example.org/list"></iframe>"#.into()),
        "https://example.org/gate"=>Ok("<p>Sign in</p><input type=password>".into()),
        _=>panic!("Unexpected request")
    },|html,width,toggles|platform::research_report(html,width,toggles,None))
    };
    let labels = run(json!({"action":"open","url":"https://example.org/labels"})).unwrap();
    assert_eq!(labels["controls"].as_array().unwrap().len(), 4, "{labels}");
    assert_eq!(labels["controls"][0]["label"], "Search books");
    assert_eq!(labels["controls"][1]["label"], "Search");
    assert!(!labels.to_string().contains("Private"));
    assert_eq!(labels["controls"][2]["kind"], "anchor");
    assert_eq!(labels["controls"][3]["kind"], "anchor");
    run(json!({"action":"fill","ref":1,"value":"public"})).unwrap();
    assert!(
        run(json!({"action":"click","ref":2})).unwrap()["text"]
            .as_str()
            .unwrap()
            .starts_with("Results")
    );
    assert!(run(json!({"action":"open","url":"https://example.org/empty-form"})).is_err());
    let fields = run(json!({"action":"open","url":"https://example.org/controls"})).unwrap();
    assert_eq!(fields["text"], "");
    assert_eq!(fields["controls"].as_array().unwrap().len(), 2);
    assert!(!fields.to_string().contains("private"));
    assert!(run(json!({"action":"capture"})).is_err());
    assert!(run(json!({"action":"click","ref":2})).is_err());
    run(json!({"action":"fill","ref":1,"value":"public"})).unwrap();
    let results = run(json!({"action":"click","ref":2})).unwrap();
    assert_eq!(
        results["controls"].as_array().unwrap().len(),
        2,
        "{results}"
    );
    assert_eq!(
        results["controls"][1]["href"],
        "https://example.org/catalog/first"
    );
    assert_eq!(
        run(json!({"action":"click","ref":1})).unwrap()["text"],
        "More books"
    );
    let s = run(json!({"action":"open","url":"https://example.org/"})).unwrap();
    assert_eq!(s["controls"][0]["kind"], "field");
    assert_eq!(s["controls"][1]["kind"], "button");
    assert_eq!(s["controls"].as_array().unwrap().len(), 5);
    assert_eq!(s["controls"][2]["choices"], json!(["North"]));
    assert!(s["controls"][4]["href"].is_null());
    assert!(run(json!({"action":"click","ref":5})).is_err());
    run(json!({"action":"fill","ref":3,"value":"North"})).unwrap();
    assert!(run(json!({"action":"fill","ref":4,"value":"2023-02-29"})).is_err());
    run(json!({"action":"fill","ref":4,"value":"2024-02-29"})).unwrap();
    let resized = run(json!({"action":"zoom","percent":150})).unwrap();
    assert_eq!(resized["controls"][2]["value"], "n");
    let filled = run(json!({"action":"fill","ref":1,"value":"public text"})).unwrap();
    assert_eq!(filled["controls"][0]["value"], "public text");
    let search = run(json!({"action":"click","ref":2})).unwrap();
    assert_eq!(search["nextOffset"], 5000);
    assert!(run(json!({"action":"click","ref":2})).is_err());
    assert_eq!(
        run(json!({"action":"scroll","delta":400})).unwrap()["scrollTop"],
        400
    );
    assert!(g.sources.borrow().is_empty());
    let result = run(json!({"action":"capture"})).unwrap();
    assert!(
        result["text"]
            .as_str()
            .unwrap()
            .starts_with("Found one result.")
    );
    let closed = run(json!({"action":"open","url":"https://example.org/folds"})).unwrap();
    assert_eq!(closed["controls"][0]["kind"], "disclosure");
    assert_eq!(closed["controls"][0]["expanded"], false);
    assert!(closed["controls"][0].get("index").is_none());
    assert_eq!(closed["controls"].as_array().unwrap().len(), 2);
    assert!(!closed["text"].as_str().unwrap().contains("First volume"));
    assert!(run(json!({"action":"click","ref":2})).is_err());
    let expanded = run(json!({"action":"click","ref":1})).unwrap();
    assert!(expanded["text"].as_str().unwrap().contains("First volume"));
    assert_eq!(expanded["controls"][1]["label"], "Catalogue");
    run(json!({"action":"click","ref":2})).unwrap();
    let zoomed = run(json!({"action":"zoom","percent":200})).unwrap();
    assert_eq!(zoomed["controls"][2]["href"], "https://example.org/volume");
    let collapsed = run(json!({"action":"click","ref":1})).unwrap();
    assert_eq!(closed["text"], collapsed["text"]);
    let start = run(json!({"action":"open","url":"https://example.org/sections"})).unwrap();
    assert_eq!(start["controls"].as_array().unwrap().len(), 5, "{start}");
    assert_eq!(start["controls"][0]["kind"], "anchor");
    assert!(start["controls"][0].get("top").is_none());
    assert_eq!(start["controls"][2]["kind"], "disclosure");
    run(json!({"action":"fill","ref":2,"value":"library"})).unwrap();
    let jump = run(json!({"action":"click","ref":1})).unwrap();
    assert!(jump["text"].as_str().unwrap().starts_with("Récord 🗂"));
    assert!(jump["scrollTop"].as_i64().unwrap() > 1000);
    assert_eq!(jump["controls"][1]["value"], "library");
    let back = run(json!({"action":"click","ref":5})).unwrap();
    assert_eq!(back["text"], start["text"]);
    assert_eq!(back["scrollTop"], 0);
    assert!(run(json!({"action":"click","ref":4})).is_err());
    let shown = run(json!({"action":"click","ref":3})).unwrap();
    assert_eq!(shown["controls"][2]["expanded"], true);
    assert!(shown["text"].as_str().unwrap().contains("Second volume"));
    assert_eq!(shown["controls"][3]["href"], "https://example.org/volume");
    assert_eq!(
        run(json!({"action":"zoom","percent":150})).unwrap()["controls"][2]["expanded"],
        true
    );
    assert_eq!(
        run(json!({"action":"click","ref":3})).unwrap()["text"],
        start["text"]
    );
    let panels = run(json!({"action":"open","url":"https://example.org/panels"})).unwrap();
    assert_eq!(panels["controls"].as_array().unwrap().len(), 3, "{panels}");
    assert!(run(json!({"action":"click","ref":2})).is_err());
    let index = run(json!({"action":"click","ref":1})).unwrap();
    assert_eq!(index["controls"].as_array().unwrap().len(), 2, "{index}");
    assert_eq!(index["controls"][0]["label"], "View titles");
    let titles = run(json!({"action":"click","ref":1})).unwrap();
    assert!(
        titles["text"].as_str().unwrap().contains("Saved titles"),
        "{titles}"
    );
    assert_eq!(
        run(json!({"action":"zoom","percent":175})).unwrap()["controls"][0]["expanded"],
        true
    );
    let closed = run(json!({"action":"click","ref":2})).unwrap();
    assert!(!closed["text"].as_str().unwrap().contains("Public index"));
    assert_eq!(closed["controls"][0]["label"], "View index");
    let pages = run(json!({"action":"open","url":"https://example.org/results"})).unwrap();
    assert_eq!(pages["controls"].as_array().unwrap().len(), 3);
    assert_eq!(
        pages["controls"][2]["action"],
        "https://example.org/different"
    );
    assert!(!pages.to_string().contains("private"));
    assert_eq!(
        run(json!({"action":"click","ref":1})).unwrap()["text"],
        "Third page"
    );
    run(json!({"action":"open","url":"https://example.org/results"})).unwrap();
    assert_eq!(
        run(json!({"action":"click","ref":2})).unwrap()["text"],
        "Previous page"
    );
    run(json!({"action":"open","url":"https://example.org/results"})).unwrap();
    assert_eq!(
        run(json!({"action":"click","ref":3})).unwrap()["text"],
        "Second page"
    );
    let frame = run(json!({"action":"open","url":"https://example.org/frame"})).unwrap();
    assert_eq!(frame["url"], "https://example.org/frame");
    assert!(frame["text"].as_str().unwrap().contains("Public entry"));
    assert!(!frame.to_string().contains("changed"));
    assert_eq!(
        run(json!({"action":"click","ref":1})).unwrap()["text"],
        "Third page"
    );
    let link = run(json!({"action":"open","url":"https://example.org/linked"})).unwrap();
    assert_eq!(
        link["controls"][0]["href"],
        "https://example.org/list?pageNumber=3"
    );
    assert_eq!(link["url"], "https://example.org/linked");
    assert_eq!(
        run(json!({"action":"click","ref":1})).unwrap()["text"],
        "Third page"
    );
    let hidden = run(json!({"action":"open","url":"https://example.org/hidden"})).unwrap();
    assert_eq!(hidden["text"], "Folder");
    for name in ["locked", "other"] {
        assert!(run(json!({"action":"open","url":format!("https://example.org/{name}")})).is_err());
        assert!(run(json!({"action":"capture"})).is_err());
    }
    assert!(run(json!({"action":"open","url":"https://example.org/gate"})).is_err());
    assert!(run(json!({"action":"capture"})).is_err());
    assert_eq!(g.sources.borrow().len(), 1);
}

// A tool can request help, but only a user can authorize a copy of the
// rendered text. An excerpt typed by the user is never a source record.
pub enum Reply {
    Excerpt(String),
    Page(Reviewed),
}
#[derive(Clone, serde::Deserialize)]
pub struct Reviewed {
    pub url: String,
    pub text: String,
    #[serde(default)]
    pub links: Vec<ReviewedLink>,
}
#[derive(Clone, serde::Deserialize)]
pub struct ReviewedLink {
    pub href: String,
    pub label: String,
    // Only a local check box can opt in. Ignore any flag in the document.
    #[serde(skip)]
    pub selected: bool,
}
impl ReviewedLink {
    fn eligible(&self, base: &Url) -> bool {
        if self.label.trim().is_empty()
            || self.label.chars().count() > 100
            || self.label.chars().any(char::is_control)
            || self.href.len() > 512
            || !self.href.is_ascii()
            || self.href.contains(['?', '#', '%'])
            || self.href == base.as_str()
        {
            return false;
        }
        let key = format!("{} {}", self.href, self.label).to_ascii_lowercase();
        ![
            "logout",
            "log-out",
            "delete",
            "remove",
            "account",
            "checkout",
            "password",
            "token",
            "secret",
            "session",
            "login",
            "sign-in",
            "download",
            "unsubscribe",
            "credential",
            "authorize",
            "payment",
            "purchase",
        ]
        .iter()
        .any(|p| key.contains(p))
            && public(base, &self.href).is_ok_and(|u| u.as_str() == self.href)
    }
}
impl Reviewed {
    pub fn filter_links(&mut self) -> Result<()> {
        let base = services::public_url(&self.url)?;
        let mut known = std::collections::HashSet::new();
        self.links
            .retain(|link| link.eligible(&base) && known.insert(link.href.clone()));
        self.links.truncate(30);
        Ok(())
    }
    pub fn approved(&self, requested: &str) -> Result<Self> {
        self.check(requested)?;
        let mut copy = self.clone();
        copy.links.retain(|link| link.selected);
        Ok(copy)
    }
    pub fn check(&self, requested: &str) -> Result<()> {
        let base = services::public_url(requested)?;
        if self.url != requested || public(&base, &self.url)?.as_str() != requested {
            return Err("Return to the requested source page.".into());
        }
        if self.links.len() > 30 || self.links.iter().any(|link| !link.eligible(&base)) {
            return Err("Review links on the requested site again.".into());
        }
        if self.text.trim().is_empty()
            || self.text.contains('\0')
            || self.text.chars().count() > 200_000
        {
            return Err("Choose a page with up to 200,000 characters.".into());
        }
        Ok(())
    }
    fn accept(self, scope: &Scope, requested: &str) -> Result<Value> {
        self.check(requested)?;
        let url = services::public_url(requested)?;
        let controls = self
            .links
            .iter()
            .filter(|link| link.selected)
            .enumerate()
            .map(|(i, link)| json!({"ref":i+1,"kind":"link","href":link.href,"label":link.label}))
            .collect::<Vec<_>>();
        let session = Session {
            dom: json!({"title":url.host_str(),"text":self.text,"controls":controls}),
            root: Some(requested.to_owned()),
            url: Some(url),
            reviewed: true,
            zoom: 100,
            ..Default::default()
        };
        *scope.grants.browser.borrow_mut() = session;
        let mut session = scope.grants.browser.borrow_mut();
        let mut result = session.step(
            &scope.grants,
            &json!({"action":"inspect"}),
            |_| Err("No website access.".into()),
            |_, _, _| Err("No website access.".into()),
        )?;
        result["status"] = json!("resumed");
        result["verified"] = json!(false);
        if scope.tools.iter().any(|t| t == "research_plan") {
            save_inspection(&scope.grants, &session, &mut result);
        }
        Ok(result)
    }
}
pub struct Help {
    pub saves: bool,
    pub url: String,
    pub answer: std::sync::mpsc::Sender<Result<Reply>>,
}
pub fn request(scope: &Scope, a: &Value) -> Result<String> {
    if !scope.tools.iter().any(|t| t == "research_browser")
        || a["tool"] != "research_browser"
        || a["action"] != "assist"
        || a.as_object().is_none_or(|o| {
            o.keys()
                .any(|k| !matches!(k.as_str(), "tool" | "action" | "url"))
        })
    {
        return Err("Choose an authorized Research Browser action.".into());
    }
    let session = scope.grants.browser.borrow();
    let current = session.url.as_ref().or(session.help.as_ref());
    let url = match a.get("url") {
        Some(v) => v.as_str().ok_or("Supply a public URL.")?,
        None => current
            .map(Url::as_str)
            .ok_or("Open a research page first.")?,
    };
    if current.is_some_and(|u| u.as_str() == url)
        && let Some(root) = session.root.as_deref()
        && scope
            .grants
            .policy
            .sources
            .iter()
            .chain(scope.grants.discovered.borrow().iter())
            .any(|s| s == root)
    {
        return Ok(public(&services::public_url(root)?, url)?.to_string());
    }
    if scope.tools.iter().any(|t| t == "search")
        && scope.grants.google_help.borrow().as_deref() == Some(url)
    {
        return Ok(services::public_url(url)?.to_string());
    }
    if !scope
        .grants
        .policy
        .sources
        .iter()
        .chain(scope.grants.discovered.borrow().iter())
        .any(|s| s == url)
    {
        return Err("Source URL not authorized.".into());
    }
    Ok(public(&services::public_url(url)?, url)?.to_string())
}
pub fn wait_recorded(
    scope: &Scope,
    action: &Value,
    events: &mut Option<Value>,
    offer: impl FnOnce(Help) -> Result<()>,
    check: impl FnMut() -> Result<()>,
) -> Result<Value> {
    let millis = || (time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000) as i64;
    let mut start = None;
    let outcome = wait(
        scope,
        action,
        |help| {
            let sent = millis();
            offer(help)?;
            start = Some(sent);
            Ok(())
        },
        check,
    );
    *events = start.map(|at| {
        let event = match outcome.as_ref().err().map(String::as_str) {
            None => "completed",
            Some("Browser assistance cancelled.") => "cancelled",
            Some("Stopped.") => "stopped",
            Some("Browser assistance timed out.") => "timed-out",
            _ => "unconfirmed",
        };
        json!([{"event":"requested","at":at},{"event":event,"at":millis()}])
    });
    outcome
}
pub fn wait(
    scope: &Scope,
    a: &Value,
    offer: impl FnOnce(Help) -> Result<()>,
    mut check: impl FnMut() -> Result<()>,
) -> Result<Value> {
    use std::sync::mpsc::{RecvTimeoutError, channel};
    use std::time::{Duration, Instant};
    let url = request(scope, a)?;
    check()?;
    let (answer, rx) = channel();
    offer(Help {
        saves: scope.tools.iter().any(|t| t == "research_plan"),
        url: url.clone(),
        answer,
    })?;
    let minutes = if scope.grants.google_help.borrow().as_ref() == Some(&url) {
        scope.grants.google.minutes.clamp(1, 60)
    } else {
        5
    };
    let end = Instant::now() + Duration::from_secs(60 * minutes);
    loop {
        check()?;
        if Instant::now() >= end {
            return Err("Browser assistance timed out.".into());
        }
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(answer) => {
                check()?;
                let text = match answer? {
                    Reply::Excerpt(text) => text,
                    Reply::Page(page) => {
                        if request(scope, a)? != url {
                            return Err("This browser task changed.".into());
                        }
                        return page.accept(scope, &url);
                    }
                };
                if text.len() > 12000 || text.contains('\0') {
                    return Err("Enter up to 12 KB of public text.".into());
                }
                return Ok(
                    json!({"url":url,"status":"resumed","userSuppliedText":text,"verified":false}),
                );
            }
            Err(RecvTimeoutError::Disconnected) => return Err("Browser assistance closed.".into()),
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}
#[test]
fn assistance_requires_grants_and_never_implies_source_verification() {
    let mut s = Scope::default();
    let a = json!({"tool":"research_browser","action":"assist","url":"https://example.org/search"});
    assert!(request(&s, &a).is_err());
    s.tools.push("research_browser".into());
    assert!(request(&s, &a).is_err());
    s.grants
        .policy
        .sources
        .push("https://example.org/search".into());
    let mut extra = a.clone();
    extra["text"] = json!("preloaded");
    assert!(request(&s, &extra).is_err());
    let mut events = None;
    let receipt = wait_recorded(
        &s,
        &a,
        &mut events,
        |help| {
            help.answer
                .send(Ok(Reply::Excerpt("Excerpt".into())))
                .unwrap();
            Ok(())
        },
        || Ok(()),
    )
    .unwrap();
    assert_eq!(receipt["userSuppliedText"], "Excerpt");
    let completed = events.take().unwrap();
    assert_eq!(completed[0]["event"], "requested");
    assert_eq!(completed[1]["event"], "completed");
    assert!(completed[0]["at"].is_i64() && !completed.to_string().contains("Excerpt"));
    for (msg, end) in [
        ("Stopped.", "stopped"),
        ("Browser assistance cancelled.", "cancelled"),
        ("Browser assistance timed out.", "timed-out"),
        ("Other", "unconfirmed"),
    ] {
        assert!(
            wait_recorded(
                &s,
                &a,
                &mut events,
                |help| {
                    help.answer.send(Err(msg.into())).unwrap();
                    Ok(())
                },
                || Ok(())
            )
            .is_err()
        );
        assert_eq!(events.as_ref().unwrap()[1]["event"], end);
    }
    assert!(
        wait_recorded(
            &s,
            &extra,
            &mut events,
            |_| panic!("invalid request"),
            || Ok(())
        )
        .is_err()
    );
    assert!(events.is_none());
    assert_eq!(receipt["verified"], false);
    assert!(s.grants.sources.borrow().is_empty());
    assert!(wait(&s, &a, |_| panic!("cancelled"), || Err("Stopped.".into())).is_err());
    assert!(
        wait(
            &s,
            &a,
            |help| {
                help.answer.send(Err("Cancelled.".into())).unwrap();
                Ok(())
            },
            || Ok(())
        )
        .is_err()
    );
}

#[test]
fn a_saved_receipt_never_counts_as_live_or_exposes_previous_controls() {
    let mut s = Session::default();
    let mut g = Grants::default();
    let url = "https://example.org/register";
    g.policy.sources.push(url.to_owned());
    g.compact_research = true;
    let page = json!({"url":url,"text":"Previously read","checked":now()});
    g.notebook.borrow_mut().insert("source".into(),json!({"action":"finding","versionId":crate::crawler::version_id(&page),"quote":"Previously read"}));
    g.sources.borrow_mut().push(page);
    let a = json!({"action":"open","url":url});
    let r = s.step(&g, &a, |_| panic!(), |_, _, _| panic!()).unwrap();
    assert_eq!(r["live"], false);
    assert_eq!(r["cached"], true);
    assert!(
        s.step(
            &g,
            &json!({"action":"capture"}),
            |_| panic!(),
            |_, _, _| panic!()
        )
        .is_err()
    );
    assert!(
        s.step(
            &g,
            &json!({"action":"open","url":url,"refresh":"yes"}),
            |_| panic!(),
            |_, _, _| panic!()
        )
        .is_err()
    );
    let load = |_: &mut Url| Err("Fixture live request".into());
    assert_eq!(
        s.step(
            &g,
            &json!({"action":"open","url":url,"refresh":true}),
            load,
            |_, _, _| panic!()
        )
        .unwrap_err(),
        "Fixture live request"
    );
    g.policy.check_sources = true;
    assert_eq!(
        s.step(&g, &a, load, |_, _, _| panic!()).unwrap_err(),
        "Fixture live request"
    );
}

#[test]
fn screen_requires_an_open_page_and_both_grants() {
    let mut scope = Scope::default();
    let request = json!({"tool":"document","action":"screen"});
    for tools in [vec!["document".into()], vec!["research_browser".into()]] {
        scope.tools = tools;
        assert!(services::extra(&scope, &[], &request).is_err());
    }
    scope.tools.push("document".into());
    assert!(
        services::extra(&scope, &[], &request)
            .unwrap_err()
            .contains("Open a page")
    );
    assert!(
        services::extra(
            &scope,
            &[],
            &json!({"tool":"document","action":"screen","path":"file"})
        )
        .unwrap_err()
        .contains("additional")
    );
    assert!(scope.grants.sources.borrow().is_empty());
    let session = Session {
        dom: json!({"title":"Book","text":"Page","controls":[]}),
        ..Default::default()
    };
    for (key, value) in [
        ("gated", json!(true)),
        ("text", json!("Other")),
        ("controls", json!([{}])),
        ("scrollTop", json!(10)),
    ] {
        let mut result = session.dom.clone();
        result["scrollTop"] = json!(0);
        result[key] = value;
        assert!(
            session
                .verify_viewport(&result)
                .unwrap_err()
                .contains("changed")
        );
    }
}

#[test]
#[ignore = "Runs local WebKit and the signed Vision OCR helper"]
fn read_visible_research_page() {
    let mut scope = Scope {
        tools: vec!["document".into(), "research_browser".into()],
        ..Default::default()
    };
    let site = "https://example.org/volume";
    scope.grants.policy.sources = vec![site.into()];
    let html = "<title>Sample book</title><style>body{background:white;font:44px Helvetica;margin:0}section{padding:60px;height:900px}</style><section>First chapter</section><section><details><summary>Section</summary>Visible chapter</details></section>";
    for action in [
        json!({"action":"open","url":site}),
        json!({"action":"click","ref":1}),
        json!({"action":"zoom","percent":150}),
        json!({"action":"scroll","delta":1020}),
    ] {
        scope
            .grants
            .browser
            .borrow_mut()
            .step(
                &scope.grants,
                &action,
                |_| Ok(html.to_owned()),
                |html, width, toggles| platform::research_report(html, width, toggles, None),
            )
            .unwrap();
    }
    let source =
        services::extra(&scope, &[], &json!({"tool":"document","action":"screen"})).unwrap();
    assert_eq!(source["url"], site);
    assert_eq!(source["scrollTop"], 1020);
    assert_eq!(source["zoom"], 150);
    let text = source["text"].as_str().unwrap();
    assert!(
        text.contains("Visible chapter") && !text.contains("First chapter"),
        "{text}"
    );
    assert_eq!(scope.grants.sources.borrow().as_slice(), &[source]);
    let html = r#"<title>Catalog</title><style>body{background:white;font:44px Helvetica}input,select{font:42px Helvetica;width:600px;display:block;margin:40px}</style>
       <form role="search"><label>Search<input name="q"></label>
       <select name="filter" aria-label="Filter"><option value="old">Maps</option><option value="new">Public records</option></select>
       <button>Search</button></form>"#;
    for action in [
        json!({"action":"open","url":site}),
        json!({"action":"fill","ref":1,"value":"Library catalog"}),
        json!({"action":"fill","ref":2,"value":"Public records"}),
        json!({"action":"zoom","percent":125}),
    ] {
        scope
            .grants
            .browser
            .borrow_mut()
            .step(
                &scope.grants,
                &action,
                |_| Ok(html.to_owned()),
                |html, width, toggles| platform::research_report(html, width, toggles, None),
            )
            .unwrap();
    }
    let result =
        services::extra(&scope, &[], &json!({"tool":"document","action":"screen"})).unwrap();
    let text = result["screenText"].as_str().unwrap();
    assert!(
        text.contains("Library catalog") && text.contains("Public records"),
        "{text}"
    );
    assert_eq!(result["citable"], false);
    assert!(result.get("version").is_none() && result.get("text").is_none());
    assert_eq!(scope.grants.sources.borrow().len(), 1);
    for fields in [
        vec![json!({"ref":1,"form":0,"name":"other","value":"changed"})],
        vec![json!({"ref":2,"form":0,"name":"filter","value":"absent"})],
        vec![json!({"ref":3,"form":0,"name":"","value":"button"})],
    ] {
        let check = platform::research_report(html, 1440, &[], Some((0, &fields)));
        assert!(check.is_err() || check.unwrap()["gated"] == true);
    }
}

#[test]
fn inline_frame_stays_with_its_source_and_never_inherits_a_second_document() {
    let mut scope = Scope::default();
    scope.tools = vec!["research_browser".into(), "research_plan".into()];
    let url = "https://example.org/catalog";
    scope.grants.policy.sources.push(url.into());
    let a = json!({"tool":"research_browser","action":"open","url":url,"refresh":true});
    let mut loads = 0;
    let mut renders = 0;
    let r=inspect(&scope,&a,|_|{loads+=1;Ok("outer".into())},|html,_,_|{
        renders+=1;
        match html{
            "outer"=>Ok(json!({"text":"Catalog","controls":[],"inlineDocument":"volume"})),
            "volume"=>Ok(json!({"text":"Reference volume, first entry.","title":"Index","controls":[],"inlineDocument":"nested-frame"})),
            _=>panic!("unexpected recursion"),
        }
    }).unwrap();
    assert_eq!((loads, renders), (1, 2));
    assert_eq!(r["savedPage"]["url"], url);
    assert_eq!(r["savedPage"]["text"], "Reference volume, first entry.");
    assert!(!r.to_string().contains("nested-frame"));
    let denied = inspect(
        &scope,
        &a,
        |_| Ok("outer".into()),
        |html, _, _| match html {
            "outer" => Ok(json!({"text":"Catalog","controls":[],"inlineDocument":"sign-in"})),
            _ => Ok(json!({"text":"Private entry","controls":[],"gated":true})),
        },
    )
    .unwrap();
    assert_eq!(denied["status"], "manual_access_required");
    assert!(!denied.to_string().contains("Private entry"));
    assert_eq!(scope.grants.sources.borrow().len(), 1);
    assert!(scope.grants.browser.borrow().url.is_none());
}
#[test]
fn planned_inspections_are_citable_deduplicated_and_recover_in_scope() {
    let mut s = Scope::default();
    let url = "https://example.org/register";
    s.grants.policy.sources.push(url.into());
    s.tools.push("research_browser".into());
    let open = json!({"tool":"research_browser","action":"open","url":url});
    let inspect_more = json!({"tool":"research_browser","action":"inspect","offset":5000});
    let quote = "A volume was deposited in 1912.";
    let full = format!("{} {quote}", "part ".repeat(1000));
    let render =
        |_: &str, _: u32, _: &[u16]| Ok(json!({"title":"Index","controls":[],"text":full}));
    let first = inspect(&s, &open, |_| Ok("html".into()), render).unwrap();
    assert!(first.get("versionId").is_none());
    assert!(s.grants.sources.borrow().is_empty());
    s.tools.push("research_plan".into());
    let result = inspect(&s, &inspect_more, |_| panic!(), render).unwrap();
    assert_eq!(result["text"].as_str().unwrap().trim(), quote);
    assert_eq!(result["savedPage"]["text"], full);
    let again = inspect(&s, &inspect_more, |_| panic!(), render).unwrap();
    assert!(again.get("savedPage").is_none());
    assert_eq!(again["versionId"], result["versionId"]);
    let finding = json!({"tool":"research_plan","action":"finding","key":"index","text":"Date of deposit","quote":quote,"versionId":result["versionId"]});
    let citation = crate::research_plan::run(&s.grants, &finding).unwrap();
    assert_eq!(citation["citation"]["quote"], quote);
    let event = json!({"action":inspect_more,"result":result});
    let mut loaded = event.clone();
    loaded["action"] =
        json!({"tool":"research_browser","action":"load","url":"https://example.org/records.json"});
    assert_eq!(crate::crawler::pages(&loaded).next().unwrap()["url"], url);
    let mut altered = loaded;
    altered["result"]["savedPage"]["text"] = json!("different");
    assert_eq!(crate::crawler::pages(&altered).count(), 0);
    let c = Chat {
        agent: "one".into(),
        events: vec![json!({"request":{},"scope":"agent","agent":"one"}), event],
        ..Default::default()
    };
    for owner in ["one", "two"] {
        let mut grants = Grants::default();
        crate::crawler::restore(
            std::slice::from_ref(&c),
            &Chat {
                agent: owner.into(),
                ..Default::default()
            },
            &mut grants,
        );
        assert_eq!(
            crate::research_plan::run(&grants, &finding).is_ok(),
            owner == "one"
        );
    }
    s.grants.compact_research = true;
    let cached = inspect(&s, &open, |_| panic!(), render).unwrap();
    assert_eq!(cached["cached"], true);
    assert!(cached.get("checked").is_none());
    assert_eq!(s.grants.sources.borrow().len(), 1);
}
#[test]
fn manual_assistance_uses_only_the_current_authorized_public_page() {
    let mut s = Scope::default();
    let root = "https://example.org/search";
    s.tools = vec!["research_browser".into(), "research_plan".into()];
    s.grants.policy.sources.push(root.to_owned());
    let help = json!({"tool":"research_browser","action":"assist"});
    assert!(request(&s, &help).is_err());
    let open = json!({"tool":"research_browser","action":"open","url":root});
    inspect(&s,&open,|_|Ok("html".into()),|_,_,_|Ok(json!({"title":"Search","text":"Search results","controls":[{"ref":1,"kind":"link","href":"/item"}]}))).unwrap();
    assert_eq!(request(&s, &help).unwrap(), root);
    let click = json!({"tool":"research_browser","action":"click","ref":1});
    let blocked = inspect(
        &s,
        &click,
        |_| Ok("html".into()),
        |_, _, _| Ok(json!({"gated":true,"text":"Restricted"})),
    )
    .unwrap();
    assert_eq!(blocked["requiresUser"], true);
    assert!(blocked.get("versionId").is_none());
    assert_eq!(request(&s, &help).unwrap(), "https://example.org/item");
    let mut tampered = help.clone();
    tampered["url"] = json!("https://example.org/other");
    assert!(request(&s, &tampered).is_err());
    assert_eq!(s.grants.sources.borrow().len(), 1);
    assert!(s.grants.browser.borrow().viewport().is_err());
    s.grants.policy.sources.clear();
    assert!(request(&s, &help).is_err());
}

#[test]
fn only_the_inspector_gets_the_complete_inspected_source() {
    let mut scope = Scope {
        tools: vec!["research_browser".into(), "research_plan".into()],
        steps: 1,
        minutes: 1,
        ..Default::default()
    };
    scope.grants.policy.format = "Enforced JSON".into();
    let url = "https://example.org/read";
    scope.grants.policy.sources.push(url.to_owned());
    let text = format!("Visible paragraph {} end-of-volume", "word ".repeat(1400));
    scope.grants.browser.replace(Session {
        url: Some(Url::parse(url).unwrap()),
        root: Some(url.into()),
        zoom: 100,
        dom: json!({"text":text,"controls":[],"title":"Book"}),
        ..Default::default()
    });
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    let worker = std::thread::spawn(move || {
        crate::tests::answer_fixture(&listener, |_| {
            json!({"tool":"research_browser","action":"inspect"}).to_string()
        });
        crate::tests::answer_fixture(&listener, |body| {
            let data = body.to_string();
            assert!(data.contains("versionId") && data.contains("Visible paragraph"));
            assert!(!data.contains("end-of-volume") && !data.contains("savedPage"));
            json!({"answer":"The page can be read."}).to_string()
        });
    });
    let task = engine::Task {
        server,
        scope,
        body: json!({"model":"selected","messages":[],"stream":true}),
        owner: "test".into(),
        connections: vec![],
        paused: Default::default(),
    };
    let (tx, rx) = async_channel::unbounded();
    task.run(&tx, Default::default()).unwrap();
    worker.join().unwrap();
    let mut receipts = 0;
    while let Ok(e) = rx.try_recv() {
        if let engine::Event::Tool(v, _) = e {
            let source = crate::crawler::pages(&v).next().unwrap();
            assert_eq!(source["text"], text);
            receipts += 1;
        }
    }
    assert_eq!(receipts, 1);
}

#[test]
fn assisted_source_is_paged_and_only_saved_in_authorized_plan() {
    let url = "https://example.org/search";
    let action = json!({"tool":"research_browser","action":"assist","url":url});
    let mut s = Scope::default();
    s.tools.push("research_browser".into());
    s.grants.policy.sources.push(url.into());
    let text = format!("{}End of review", "a".repeat(5000));
    let run = |scope: &Scope, address: &str| {
        wait(
            scope,
            &action,
            |help| {
                assert_eq!(help.saves, scope.tools.iter().any(|t| t == "research_plan"));
                help.answer
                    .send(Ok(Reply::Page(Reviewed {
                        url: address.into(),
                        text: text.clone(),
                        links: vec![],
                    })))
                    .unwrap();
                Ok(())
            },
            || Ok(()),
        )
    };
    for other in [
        "https://example.org/other",
        "https://example.org/search?token=hidden",
        "https://example.com/search",
    ] {
        assert!(run(&s, other).is_err());
    }
    assert!(s.grants.sources.borrow().is_empty());
    let res = run(&s, url).unwrap();
    assert_eq!(res["nextOffset"], 5000);
    assert_eq!(res["userApproved"], true);
    assert!(res.get("savedPage").is_none());
    assert!(s.grants.sources.borrow().is_empty());
    assert_eq!(
        super::browser::run(&s, &json!({"action":"inspect","offset":5000})).unwrap()["text"],
        "End of review"
    );
    assert!(s.grants.browser.borrow().viewport().is_err());
    assert!(super::browser::run(&s, &json!({"action":"click","ref":1})).is_err());
    s.tools.push("research_plan".into());
    let res = run(&s, url).unwrap();
    assert_eq!(res["savedPage"]["text"], text);
    let mut event = json!({"action":action,"result":res});
    assert_eq!(crate::crawler::pages(&event).count(), 1);
    event["result"]["userApproved"] = json!(false);
    assert_eq!(crate::crawler::pages(&event).count(), 0);
    assert_eq!(s.grants.sources.borrow().len(), 1);
}

#[test]
fn redirected_sessions_resolve_links_from_the_final_public_page() {
    let mut scope = Scope::default();
    scope.tools = vec!["research_browser".into(), "research_plan".into()];
    let url = "https://example.org/start";
    scope.grants.policy.sources.push(url.into());
    let mut calls = vec![];
    let mut load = |current: &mut Url| {
        let (_, bytes) = services::follow_public(&scope.grants, current, |url| {
            calls.push(url.to_string());
            match url.as_str() {
                "https://example.org/start" => Ok((308, vec![], "/articles/home".to_string())),
                "https://example.org/articles/home" => Ok((200, b"List".to_vec(), String::new())),
                "https://example.org/articles/one" => Ok((200, b"Story".to_vec(), String::new())),
                _ => panic!("unexpected address"),
            }
        })?;
        String::from_utf8(bytes).map_err(|_| "Bad fixture".into())
    };
    let render = |html: &str, _: u32, _: &[u16]| {
        Ok(json!({"title":html,"text":html,"controls":[{"ref":1,"kind":"link","href":"one"}]}))
    };
    let result = inspect(
        &scope,
        &json!({"tool":"research_browser","action":"open","url":url}),
        &mut load,
        render,
    )
    .unwrap();
    assert_eq!(result["requestedUrl"], url);
    assert_eq!(
        result["savedPage"]["url"],
        "https://example.org/articles/home"
    );
    assert_eq!(
        result["controls"][0]["href"],
        "https://example.org/articles/one"
    );
    let story = inspect(
        &scope,
        &json!({"tool":"research_browser","action":"click","ref":1}),
        &mut load,
        render,
    )
    .unwrap();
    assert_eq!(story["text"], "Story");
    assert_eq!(story["url"], "https://example.org/articles/one");
    assert_eq!(calls.len(), 3);
    assert_eq!(scope.grants.policy.sources, [url]);
}

#[test]
fn only_selected_same_origin_links_can_leave_the_page_review() {
    let url = "https://example.org/source";
    let links = [
        "/one",
        "/one",
        "/two",
        "/logout",
        "/article?token=test",
        "/item#id",
        "/%61ccount",
        "/secret",
        "/a",
    ]
    .iter()
    .map(|p| {
        let href = if *p == "/a" {
            "https://other.example.org/a".into()
        } else {
            format!("https://example.org{p}")
        };
        json!({"label":"Article","href":href,"selected":true})
    })
    .collect::<Vec<_>>();
    let mut page: Reviewed =
        serde_json::from_value(json!({"url":url,"text":"Article index","links":links})).unwrap();
    page.filter_links().unwrap();
    assert_eq!(page.links.len(), 2);
    assert!(page.approved(url).unwrap().links.is_empty());
    page.links[1].selected = true;
    assert!(page.approved("https://example.org/other").is_err());
    let scope = Scope::default();
    let response = page.approved(url).unwrap().accept(&scope, url).unwrap();
    assert_eq!(response["controls"].as_array().unwrap().len(), 1);
    assert_eq!(response["controls"][0]["href"], "https://example.org/two");
    assert_eq!(response["live"], false);
    for step in [
        json!({"action":"click","ref":2}),
        json!({"action":"fill","ref":1,"value":"other"}),
    ] {
        assert!(inspect(&scope, &step, |_| panic!(), |_, _, _| panic!()).is_err());
    }
    let result = inspect(
        &scope,
        &json!({"action":"click","ref":1}),
        |requested| {
            assert_eq!(requested.as_str(), "https://example.org/two");
            Ok("Article".into())
        },
        |_, _, _| Ok(json!({"controls":[],"text":"Second page"})),
    )
    .unwrap();
    assert_eq!(result["text"], "Second page");
    assert!(result.get("userApproved").is_none());
}

#[cfg(all(target_os = "macos", feature = "snapshots"))]
#[test]
#[ignore = "Runs JavaScript against a local fixture in the isolated WebKit process"]
fn interactive_public_document() {
    let mut session = Session::default();
    let mut grants = Grants::default();
    let url = "https://example.org/library";
    grants.policy.sources = vec![url.into()];
    let html = r##"<!doctype html><title>Catalog</title><body><p>Loading</p>
    <script>
    setTimeout(()=>{
      document.body.innerHTML='<div role="search"><input type="text" id="title" placeholder="Title"></div><select aria-label="Region"><option value="n">North</option><option value="s">South</option></select><button id="go">View</button><output>Ready</output><button hidden>Private</button>';
      const input=document.querySelector("input"), select=document.querySelector("select"), out=document.querySelector("output");
      input.oninput=()=>out.textContent="Find "+input.value;
      document.querySelector("#go").onclick=()=>{setTimeout(()=>{out.textContent=input.value+" "+select.value;},310)};
      document.body.style.height="2400px";
      addEventListener("scroll",()=>{if(scrollY>500) out.textContent="Next section";});
      if(window.webkit?.messageHandlers?.researchFields) document.body.textContent='Exposed bridge';
      fetch("https://example.invalid/unavailable").then(()=>document.body.textContent="Network access").catch(()=>document.body.dataset.blocked="yes");
    },320);
    </script>"##;
    let run = |s: &mut Session, a: Value| {
        s.step(
            &grants,
            &a,
            |target| {
                assert_eq!(target.as_str(), url);
                Ok(html.into())
            },
            |source, width, toggles| platform::research_report(source, width, toggles, None),
        )
    };
    let open = json!({"action":"open","url":url,"javascript":true});
    let start = run(&mut session, open.clone()).unwrap();
    assert_eq!(start["javascript"], true);
    assert_eq!(start["controls"].as_array().unwrap().len(), 3, "{start}");
    assert!(start["controls"][0].get("identity").is_none());
    assert!(
        run(
            &mut session,
            json!({"action":"fill","ref":2,"value":"West"})
        )
        .is_err()
    );
    let edited = run(
        &mut session,
        json!({"action":"fill","ref":1,"value":"Maps"}),
    )
    .unwrap();
    assert!(edited["text"].as_str().unwrap().contains("Find Maps"));
    run(
        &mut session,
        json!({"action":"fill","ref":2,"value":"South"}),
    )
    .unwrap();
    let clicked = run(&mut session, json!({"action":"click","ref":3})).unwrap();
    assert!(
        clicked["text"].as_str().unwrap().contains("Maps s"),
        "{clicked}"
    );
    let scrolled = run(&mut session, json!({"action":"scroll","delta":600})).unwrap();
    assert_eq!(scrolled["scrollTop"], 600);
    assert_eq!(scrolled["controls"][0]["visible"], false);
    assert!(scrolled["text"].as_str().unwrap().contains("Next section"));
    let (png, state) = session.viewport().unwrap();
    assert!(png.starts_with(b"\x89PNG"));
    assert_eq!(state["enteredFields"], 2);
    assert_eq!(state["scrollTop"], 600);
    let events = session.interactions.as_ref().unwrap();
    for changed in [
        html.replace("View", "Updated"),
        html.replace("South", "Different label"),
        html.replace("type=\"text\"", "type=\"password\""),
    ] {
        assert!(platform::interactive_report(&changed, 1440, events, None, None).is_err());
    }
    assert!(
        run(
            &mut session,
            json!({"action":"open","url":url,"javascript":"yes"})
        )
        .is_err()
    );
    assert!(
        run(
            &mut session,
            json!({"action":"open","url":"https://other.example.org/","javascript":true})
        )
        .is_err()
    );
    let dialog = r#"<body><button onclick="document.querySelector('dialog').showModal()">More</button>
    <dialog><button onclick="this.closest('dialog').close()">Close</button></dialog>"#;
    let mut clicks = Vec::new();
    for expected in ["More", "Close", "More"] {
        let state = platform::interactive_report(dialog, 480, &clicks, None, None).unwrap();
        let controls = state["controls"].as_array().unwrap();
        assert_eq!(controls.len(), 1);
        assert_eq!(controls[0]["label"], expected);
        clicks.push(json!({"action":"click", "ref":1, "identity":controls[0]["identity"]}));
    }
    let inert = run(&mut session, json!({"action":"open","url":url})).unwrap();
    assert_eq!(inert["text"], "Loading");
    assert_eq!(inert["controls"], json!([]));
}
