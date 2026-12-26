//! Keep parsed model frames with the local inspector, outside model input.
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json, value::RawValue};
use std::io::{Read, Write};

const LIMIT: usize = 16 * 1024 * 1024;
const MAX_FRAMES: usize = 65536;
const PAGE: usize = 64;
#[derive(Default)]
pub struct Recorder {
    bytes: Vec<u8>,
    count: usize,
    omitted: usize,
}
impl Recorder {
    pub fn record(&mut self, data: &Value, compatible: bool) {
        // Never retain a provider's error body, malformed input, or transport headers.
        if !data["error"].is_null()
            || !(if compatible {
                data["choices"].is_array() || data["usage"].is_object()
            } else {
                data["message"].is_object() || data["done"].is_boolean()
            })
        {
            return;
        }
        if self.omitted > 0 || self.count == MAX_FRAMES {
            self.omitted += 1;
            return;
        }
        let prev = self.bytes.len();
        self.bytes.push(if prev == 0 { b'[' } else { b',' });
        if serde_json::to_writer(&mut self.bytes, data).is_err() || self.bytes.len() >= LIMIT {
            self.bytes.truncate(prev);
            self.omitted += 1;
            return;
        }
        self.count += 1;
    }
    pub fn finish(mut self) -> Option<Value> {
        if self.count == 0 && self.omitted == 0 {
            return None;
        }
        let mut record = json!({"count":self.count,"omitted":self.omitted});
        if self.count == 0 {
            self.bytes.push(b'[');
        }
        self.bytes.push(b']');
        if self.count > 16 || self.bytes.len() > 8192 {
            let mut zip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            if zip.write_all(&self.bytes).is_ok()
                && let Ok(buf) = zip.finish()
            {
                record["eventsGzip"] = Value::String(STANDARD.encode(buf));
                return Some(record);
            }
        }
        record["events"] = serde_json::from_slice(&self.bytes).ok()?;
        Some(record)
    }
}

// A field index keeps page numbers only. Parse one page for occurrence
// selection, so a long stream never builds a picker with 65,536 rows.
type Path = Vec<Option<String>>;
struct Field {
    path: Path,
    pages: Vec<usize>,
}
fn fields(events: &[Box<RawValue>]) -> Vec<Field> {
    use std::collections::BTreeMap;
    // Bound indexing independently from raw paging. If the schema is too
    // large, retain the raw pages without suggesting a partial field list.
    fn visit(
        value: &Value,
        path: &mut Path,
        page: usize,
        index: &mut BTreeMap<Path, Vec<usize>>,
        work: &mut usize,
    ) -> Option<()> {
        *work = work.checked_sub(1)?;
        if !path.is_empty() {
            if path.len() > 20 {
                return None;
            }
            let pages = index.entry(path.clone()).or_default();
            if pages.last() != Some(&page) {
                pages.push(page)
            }
            if index.len() > 256 {
                return None;
            }
        }
        match value {
            Value::Object(map) => {
                for (key, item) in map {
                    if key.len() > 256 {
                        return None;
                    }
                    path.push(Some(key.to_owned()));
                    visit(item, path, page, index, work)?;
                    path.pop();
                }
            }
            Value::Array(list) => {
                path.push(None);
                for item in list {
                    visit(item, path, page, index, work)?
                }
                path.pop();
            }
            _ => {}
        }
        Some(())
    }
    let mut index = BTreeMap::new();
    let mut path = vec![];
    for (page, chunk) in events.chunks(PAGE).enumerate() {
        let mut work = 8192;
        for frame in chunk {
            let Ok(value) = serde_json::from_str(frame.get()) else {
                return vec![];
            };
            if visit(&value, &mut path, page, &mut index, &mut work).is_none() {
                return vec![];
            }
        }
    }
    index
        .into_iter()
        .map(|(path, pages)| Field { path, pages })
        .collect()
}

fn unpack(record: &Value) -> crate::Result<Vec<Box<RawValue>>> {
    let error = "Could not read the saved model stream.";
    let count = record["count"]
        .as_u64()
        .filter(|n| *n <= MAX_FRAMES as u64)
        .ok_or(error)?;
    let bytes = match (record.get("events"), record.get("eventsGzip")) {
        (Some(events), None) if events.is_array() => {
            serde_json::to_vec(events).map_err(|_| error)?
        }
        (None, Some(Value::String(s))) if s.len() <= 2 * LIMIT => {
            let packed = STANDARD.decode(s).map_err(|_| error)?;
            let mut out = vec![];
            flate2::read::MultiGzDecoder::new(packed.as_slice())
                .take(LIMIT as u64 + 1)
                .read_to_end(&mut out)
                .map_err(|_| error)?;
            out
        }
        _ => return Err(error.into()),
    };
    if bytes.len() > LIMIT {
        return Err(error.into());
    }
    let events: Vec<Box<RawValue>> = serde_json::from_slice(&bytes).map_err(|_| error)?;
    if events.len() as u64 != count {
        return Err(error.into());
    }

    Ok(events)
}
pub(crate) fn last_event(record: &Value) -> Option<(usize, Value)> {
    let values = unpack(record).ok()?;
    let last = values.last()?;
    Some((values.len() - 1, serde_json::from_str(last.get()).ok()?))
}

type Excerpt = (String, std::ops::Range<usize>);

fn search_record(record: &Value, query: &str) -> crate::Result<Option<(usize, Excerpt)>> {
    for (index, frame) in unpack(record)?.iter().enumerate() {
        let value: Value =
            serde_json::from_str(frame.get()).map_err(|_| "Invalid stream event.")?;
        let json = serde_json::to_string_pretty(&value).map_err(|_| "Invalid stream event.")?;
        if let Some(hit) = crate::exchanges::excerpt(&json, query)
            .or_else(|| crate::exchanges::decoded(&value, query))
        {
            return Ok(Some((index / PAGE, hit)));
        }
    }
    Ok(None)
}

pub struct Search {
    owner: String,
    query: String,
    len: usize,
    hits: std::collections::HashMap<usize, (usize, Excerpt)>,
    pub pending: bool,
    pub failed: bool,
    // Dropping the search cancels the debounce timer and remaining records.
    _task: gpui::Task<()>,
}
impl Search {
    pub fn matches(&self, owner: &str, query: &str) -> bool {
        self.owner == owner && self.query == query
    }
    pub fn page(&self, event: usize) -> Option<usize> {
        self.hits.get(&event).map(|(p, _)| *p)
    }
    pub fn excerpt(&self, t: &crate::exchanges::Turn) -> Option<Excerpt> {
        if t.archived.is_some() {
            return None;
        }
        (t.first..t.first + t.records.len()).find_map(|i| self.hits.get(&i).map(|(_, v)| v.clone()))
    }
}

impl crate::Desktop {
    pub(super) fn search_streams(&mut self, cx: &mut gpui::Context<Self>) {
        let owner = &self.panel.key;
        let q = self.get("ext_query");
        if self.panel.overlay != Some(crate::panels::Layer::Flow) || q.is_empty() {
            self.panel.stream_search = None;
            return;
        }
        let Some(chat) = self.data.chats.iter().find(|c| c.id == *owner) else {
            self.panel.stream_search = None;
            return;
        };
        let len = chat.events.len();
        if self
            .panel
            .stream_search
            .as_ref()
            .is_some_and(|s| s.len == len && s.matches(owner, q))
        {
            return;
        }
        let indices: Vec<_> = chat
            .events
            .iter()
            .enumerate()
            .filter_map(|(i, v)| v["modelStream"]["eventsGzip"].is_string().then_some(i))
            .collect();
        if indices.is_empty() {
            self.panel.stream_search = None;
            return;
        }
        let owner = owner.clone();
        let query = q.to_owned();
        let target = owner.clone();
        let needle = std::sync::Arc::new(query.clone());
        let task = cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(140))
                .await;
            let mut hits = std::collections::HashMap::new();
            let mut failed = false;
            // Bound transient memory to one compressed trace plus its decoded frames.
            for i in indices {
                let Ok(Some(record)) = weak.update(cx, |a, _| {
                    if a.panel.overlay != Some(crate::panels::Layer::Flow)
                        || a.panel.key != target
                        || a.get("ext_query") != needle.as_str()
                    {
                        return None;
                    }
                    a.data
                        .chats
                        .iter()
                        .find(|c| c.id == target && c.events.len() == len)?
                        .events
                        .get(i)?
                        .get("modelStream")
                        .cloned()
                }) else {
                    return;
                };
                let q = needle.clone();
                match cx
                    .background_executor()
                    .spawn(async move { search_record(&record, q.as_str()) })
                    .await
                {
                    Ok(Some(hit)) => {
                        hits.insert(i, hit);
                    }
                    Ok(None) => {}
                    Err(_) => failed = true,
                }
            }
            let _ = weak.update(cx, |a, cx| {
                if a.panel.overlay == Some(crate::panels::Layer::Flow)
                    && a.panel.key == target
                    && a.get("ext_query") == needle.as_str()
                    && let Some(search) = &mut a.panel.stream_search
                    && search.len == len
                    && search.matches(&target, needle.as_str())
                {
                    search.hits = hits;
                    search.failed = failed;
                    search.pending = false;
                    cx.notify();
                }
            });
        });
        self.panel.stream_search = Some(Search {
            owner,
            query,
            len,
            hits: Default::default(),
            pending: true,
            failed: false,
            _task: task,
        });
    }
}

pub struct Pages {
    pub owner: String,
    pub event: usize,
    events: Vec<Box<RawValue>>,
    fields: Vec<Field>,
}
impl Pages {
    pub fn read(owner: &str, event: usize, record: &Value) -> crate::Result<Self> {
        let events = unpack(record)?;
        Ok(Self {
            owner: owner.to_owned(),
            event,
            fields: fields(&events),
            events,
        })
    }
    pub fn field_choices(&self) -> Vec<(String, String)> {
        let mut list = vec![(String::new(), "All fields".into())];
        for (i, f) in self.fields.iter().enumerate() {
            list.push((i.to_string(), crate::flow::label(&f.path)));
        }
        list
    }
    fn field(&self, id: &str) -> Option<&Field> {
        self.fields.get(id.parse::<usize>().ok()?)
    }
    pub fn first_page(&self, id: &str) -> Option<usize> {
        if id.is_empty() {
            Some(0)
        } else {
            self.field(id)?.pages.first().copied()
        }
    }
    pub fn occurrences(&self, id: &str, page: usize) -> Option<Vec<(String, Value)>> {
        let f = self.field(id)?;
        f.pages.binary_search(&page).ok()?;
        let first = page.checked_mul(PAGE)?;
        let mut result = Vec::new();
        let mut selection = crate::flow::Selection {
            path: f.path.clone(),
            ..Default::default()
        };
        for (i, frame) in self.events.get(first..)?.iter().take(PAGE).enumerate() {
            let value = serde_json::from_str(frame.get()).ok()?;
            selection.root = format!("/{}", first + i);
            result.extend(
                selection
                    .matches(&value)
                    .into_iter()
                    .map(|(p, v)| (p, v.clone())),
            );
        }
        Some(result)
    }
    pub fn choices(&self, id: &str) -> Vec<(String, String)> {
        self.events
            .chunks(PAGE)
            .enumerate()
            .filter(|(i, _)| {
                id.is_empty()
                    || self
                        .field(id)
                        .is_some_and(|f| f.pages.binary_search(i).is_ok())
            })
            .map(|(i, items)| {
                let first = i * PAGE;
                (
                    i.to_string(),
                    format!(
                        "Events {}–{} of {}",
                        first + 1,
                        first + items.len(),
                        self.events.len()
                    ),
                )
            })
            .collect()
    }
    pub fn page(&self, index: usize) -> Option<String> {
        let items = self.events.get(index.checked_mul(PAGE)?..)?;
        if items.is_empty() {
            return None;
        }
        let rows = items
            .iter()
            .take(PAGE)
            .map(|item| serde_json::from_str::<Value>(item.get()))
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        serde_json::to_string_pretty(&rows).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeated_fields_preserve_array_indexes_gaps_and_json_pointer_escaping() {
        let mut log = Recorder::default();
        for i in 0..130 {
            let choices = if i == 64 || i == 129 {
                json!([{"a/b~":false},{"a/b~":format!("event {i}")}])
            } else {
                json!([])
            };
            log.record(&json!({"choices":choices}), true);
        }
        let pages = Pages::read("one", 2, &log.finish().unwrap()).unwrap();
        let (id, _) = pages
            .field_choices()
            .into_iter()
            .find(|(_, title)| title == r#"choices[]["a/b~"]"#)
            .unwrap();
        assert_eq!(pages.first_page(&id), Some(1));
        assert_eq!(pages.choices(&id).len(), 2);
        assert!(pages.occurrences(&id, 0).is_none());
        let values = pages.occurrences(&id, 2).unwrap();
        assert_eq!(values[0], ("/129/choices/0/a~1b~0".into(), json!(false)));
        assert_eq!(
            values[1],
            ("/129/choices/1/a~1b~0".into(), json!("event 129"))
        );
        assert!(pages.occurrences("stale", 1).is_none());
        assert!(pages.occurrences(&id, usize::MAX).is_none());
        let mut wide = Recorder::default();
        wide.record(&json!({"choices":vec![1;9000]}), true);
        let raw = Pages::read("two", 3, &wide.finish().unwrap()).unwrap();
        assert_eq!(raw.field_choices().len(), 1);
        assert!(raw.page(0).is_some());
    }
    #[test]
    fn short_and_compressed_streams_page_in_wire_order_and_reject_corruption() {
        for count in [1usize, 16, 17, 129] {
            let mut log = Recorder::default();
            log.record(&json!({"error":"rejected","choices":[]}), true);
            for n in 0..count {
                log.record(
                    &json!({"message":{"content":format!("row {n} ✓")},"done":n+1==count}),
                    false,
                );
            }
            let mut record = log.finish().unwrap();
            assert_eq!(record.get("eventsGzip").is_some(), count > 16);
            let pages = Pages::read("chat", 1, &record).unwrap();
            let last = (count - 1) / PAGE;
            let rows: Vec<Value> = serde_json::from_str(&pages.page(last).unwrap()).unwrap();
            assert_eq!(
                rows.last().unwrap()["message"]["content"],
                format!("row {} ✓", count - 1)
            );
            assert_eq!(pages.choices("").len(), last + 1);
            assert!(pages.page(last + 1).is_none());
            assert!(pages.page(usize::MAX).is_none());
            record["count"] = json!(count + 1);
            assert!(Pages::read("chat", 1, &record).is_err());
            record["eventsGzip"] = json!("invalid");
            assert!(Pages::read("chat", 1, &record).is_err());
        }
    }
}
