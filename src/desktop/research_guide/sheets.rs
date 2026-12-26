//! A sheet hint is a search query, never a URL grant or an automatic read.
use crate::{research_plan::fold, store::Chat};
use regex::Regex;
use serde_json::{Value, json};
use std::{collections::HashSet, sync::LazyLock};

#[derive(Clone, Default)]
pub(crate) struct Sheets {
    engine: String,
    direct: bool,
    saturation: usize,
    current: HashSet<(String, u16)>,
    read: HashSet<(String, u16)>,
    last: Option<(String, u16)>,
    consecutive: usize,
}

fn identity(url: &str) -> Option<(String, u16)> {
    static FILE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^([a-z]{2})(?:%20|[_-])([0-9]{1,5}-[a-z0-9-]{1,14})-([0-9]{4})\.jpg$")
            .unwrap()
    });
    let url = url::Url::parse(url).ok()?;
    if url.scheme() != "https"
        || url.host_str() != Some("nara-1950-census.s3.amazonaws.com")
        || !url.path().starts_with("/1950census/")
    {
        return None;
    }
    let caps = FILE.captures(url.path_segments()?.next_back()?)?;
    let sheet = caps[3].parse::<u16>().ok()?;
    (sheet > 0).then(|| {
        (
            format!(
                "{} {}",
                caps[1].to_ascii_uppercase(),
                caps[2].to_ascii_uppercase()
            ),
            sheet,
        )
    })
}
impl Sheets {
    pub fn restore(
        engine: &str,
        direct: bool,
        saturation: usize,
        chats: &[Chat],
        agent: &str,
        names: &[String],
    ) -> Self {
        let mut sheets = Self {
            engine: engine.to_owned(),
            direct,
            saturation: saturation.max(1),
            ..Default::default()
        };
        let mut rows = chats
            .iter()
            .filter(|c| !agent.is_empty() && c.agent == agent && !c.archived)
            .collect::<Vec<_>>();
        rows.sort_by_key(|c| c.updated);
        for c in rows {
            for e in crate::crawler::scoped_events(c).filter(|e| e.get("error").is_none()) {
                sheets.observe(&e["action"], &e["result"], names);
            }
        }
        sheets.current.clear();
        sheets
    }
    pub fn start(&self) -> Self {
        Self {
            consecutive: 0,
            current: HashSet::new(),
            ..self.clone()
        }
    }
    pub fn check(&self, a: &Value, alternative: bool) -> crate::store::Result<()> {
        if !matches!(a["tool"].as_str(), Some("document" | "census_reader"))
            || a.get("action").is_some_and(|v| v != "read")
        {
            return Ok(());
        }
        let key = if let Some(url) = a["url"].as_str() {
            identity(url)
        } else if self.direct && a["tool"] == "census_reader" && a["action"] == "read" {
            a["state"]
                .as_str()
                .zip(a["district"].as_str())
                .and_then(|(s, d)| {
                    let n = a.get("sheet").map_or(Some(2), Value::as_u64)?;
                    Some((
                        format!("{s} {d}").to_ascii_uppercase(),
                        u16::try_from(n).ok()?,
                    ))
                })
        } else {
            None
        };
        let Some(key) = key else {
            return Ok(());
        };
        if self.current.contains(&key) {
            return Err("This sheet was read in this run. Use the saved source or choose a different sheet.".into());
        }
        if alternative
            && self.saturation > 0
            && self.consecutive >= self.saturation
            && a["tool"] == "census_reader"
        {
            return Err("No target surname in consecutive census scans. Search for a named relative with another authorized source before more scans.".into());
        }
        Ok(())
    }
    pub fn observe(&mut self, a: &Value, r: &Value, names: &[String]) -> bool {
        if (!self.direct && self.engine.is_empty()) || r.get("error").is_some() {
            return false;
        }
        let matches = |s: &str| {
            let text = format!(" {} ", fold(s));
            names.iter().any(|name| {
                if text.contains(&format!(" {} ", fold(name))) {
                    return true;
                }
                name.rsplit_once(' ').is_some_and(|(first, last)| {
                    text.contains(&format!(" {} {} ", fold(last), fold(first)))
                        || (last.chars().count() > 1 && text.contains(&format!(" {} ", fold(last))))
                })
            })
        };
        if matches!(a["tool"].as_str(), Some("search" | "search_engine")) {
            if self.consecutive > 0 && a["query"].as_str().is_some_and(matches) {
                self.consecutive = 0;
                return true;
            }
            return false;
        }
        if !matches!(a["tool"].as_str(), Some("document" | "census_reader")) {
            return false;
        }
        let Some(url) = r["url"].as_str().filter(|u| {
            a["url"] == *u
                || (a["tool"] == "census_reader"
                    && a["action"] == "read"
                    && a["state"].is_string()
                    && a["district"].is_string())
        }) else {
            return false;
        };
        let Some(key) = identity(url) else {
            return false;
        };
        let Some(text) = r["text"].as_str() else {
            return false;
        };
        let hit = matches(text);
        let fresh = self.current.insert(key.clone());
        if hit {
            self.consecutive = 0;
        } else if fresh && !names.is_empty() {
            self.consecutive += 1;
        }
        self.read.insert(key.clone());
        self.last = Some(key);
        true
    }
    pub fn hint(&self) -> Option<Value> {
        let (district, n) = self.last.as_ref()?;
        if self.consecutive >= self.saturation {
            return Some(
                json!({"lastRead":format!("{district} sheet {n}"),"review":"The selected number of sheets has no recognized target surname. Consider a permitted name search before more sheets. OCR may miss names."}),
            );
        }
        let next = (*n + 1..=9999)
            .chain((1..*n).rev())
            .find(|i| !self.read.contains(&(district.clone(), *i)))?;
        if self.direct {
            let (state, ed) = district.split_once(' ')?;
            return Some(
                json!({"tool":"census_reader","action":"read","state":state,"district":ed,"sheet":next,
                "lastRead":format!("{district} sheet {n}"),"review":"Possible next sheet only. Verify relevance and restrictions. This is not evidence."}),
            );
        }
        Some(
            json!({"engine":self.engine,"query":format!("{district} sheet {next}"),"lastRead":format!("{district} sheet {n}"),"review":"Possible next census sheet only. Check relevance and user restrictions. This is not a record or citation."}),
        )
    }
}

#[test]
fn restore_uses_only_the_authorized_district_and_distinct_reads() {
    let url = |n| {
        format!(
            "https://nara-1950-census.s3.amazonaws.com/1950census/AA/AA%201-2/AA%201-2-{n:04}.jpg"
        )
    };
    let event = |n| json!({"action":{"tool":"census_reader","url":url(n)},"result":{"url":url(n),"text":"No target"}});
    let mut c = Chat {
        agent: "a".into(),
        events: vec![event(2), event(2)],
        ..Default::default()
    };
    let names = vec!["Rae Vale".into()];
    let load =
        |c: &Chat| Sheets::restore("Archive", false, 2, std::slice::from_ref(c), "a", &names);
    assert_eq!(load(&c).hint().unwrap()["query"], "AA 1-2 sheet 3");
    c.events.push(event(3));
    assert!(load(&c).hint().unwrap()["query"].is_null());
    c.events
        .push(json!({"action":{"tool":"search","query":"Rae Vale dates"},"result":{"results":[]}}));
    assert_eq!(load(&c).hint().unwrap()["query"], "AA 1-2 sheet 4");
    c.events.push(json!({"scope":"agent","agent":"b","action":{"tool":"document","url":url(4)},"result":{"url":url(4),"text":"Other"}}));
    assert_eq!(load(&c).hint().unwrap()["query"], "AA 1-2 sheet 4");
    c.agent = "b".into();
    assert!(load(&c).hint().is_none());
    assert!(identity(&url(2).replace("amazonaws.com", "example.org")).is_none());
}

#[test]
fn only_current_successes_count_and_missing_surnames_use_the_plan_limit() {
    let names = vec!["Rae Vale".into()];
    let request =
        |n| json!({"tool":"census_reader","action":"read","state":"aa","district":"1-2","sheet":n});
    let result = |n, text: &str| json!({"url":format!("https://nara-1950-census.s3.amazonaws.com/1950census/AA/AA%201-2/AA%201-2-{n:04}.jpg"),"text":text});
    let chat = Chat {
        agent: "a".into(),
        events: vec![json!({"action":request(2),"result":result(2,"Hill")})],
        ..Default::default()
    };
    let mut s = Sheets::restore("", true, 1, &[chat], "a", &names).start();
    assert!(s.check(&request(2), true).is_ok());
    assert!(!s.observe(&request(2), &json!({"error":"unavailable"}), &names));
    assert!(s.check(&request(2), true).is_ok());
    assert!(s.observe(&request(2), &result(2, "Vales"), &names));
    let mut implicit = request(2);
    implicit.as_object_mut().unwrap().remove("sheet");
    assert!(s.check(&implicit, false).is_err());
    assert!(
        s.check(&json!({"tool":"document","url":result(2,"")["url"]}), false)
            .is_err()
    );
    assert!(s.check(&request(3), true).is_err());
    assert!(s.check(&request(3), false).is_ok());
    assert!(
        s.check(&json!({"tool":"census_reader","action":"districts"}), true)
            .is_ok()
    );
    assert!(s.observe(
        &json!({"tool":"search","query":"Vale obituary"}),
        &json!({"results":[]}),
        &names
    ));
    assert!(s.check(&request(3), true).is_ok());
    assert!(s.observe(&request(3), &result(3, "Vale, child"), &names));
    assert!(s.check(&request(4), true).is_ok());
}
