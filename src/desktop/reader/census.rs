//! A model-selected 1950 Census request can read one matching federal
//! archive scan. It does not grant the resolved URL to any other tool.
use crate::{
    archives, services,
    store::{Result, Scope},
};
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

pub fn run(
    scope: &Scope,
    action: &Value,
    fetch: impl FnMut(&str) -> Result<String>,
    mut check: impl FnMut() -> Result<()>,
) -> Result<Value> {
    lookup(scope, action, fetch, &mut check, |url| {
        let data = services::download(url, 16_777_216)?;
        super::extract_document(data, 1, true, true)
    })
}

fn lookup(
    scope: &Scope,
    a: &Value,
    mut fetch: impl FnMut(&str) -> Result<String>,
    check: &mut impl FnMut() -> Result<()>,
    read: impl FnOnce(&str) -> Result<Value>,
) -> Result<Value> {
    static PLACE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\p{L}[\p{L} .’'-]{0,79}$").unwrap());
    static DISTRICT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[0-9]{1,4}-[0-9A-Za-z-]{1,12}$").unwrap());
    if a["tool"] != "census_reader"
        || !scope.tools.iter().any(|t| t == "census_reader")
        || scope.grants.policy.private_tree
    {
        return Err("Census Reader is not authorized.".into());
    }
    let (field, pattern) = match a["action"].as_str() {
        Some("districts") => ("place", &*PLACE),
        Some("read") => ("district", &*DISTRICT),
        _ => return Err("Choose districts or read.".into()),
    };
    if a.as_object().is_none_or(|o| {
        o.keys()
            .any(|k| !matches!(k.as_str(), "tool" | "state" | "sheet" | "action") && k != field)
    }) {
        return Err("Use one census request at a time.".into());
    }
    let state = a["state"]
        .as_str()
        .filter(|v| v.len() == 2 && v.bytes().all(|x| x.is_ascii_alphabetic()))
        .ok_or("Use a two-letter state code.")?
        .to_ascii_uppercase();
    let target = a[field]
        .as_str()
        .filter(|s| pattern.is_match(s))
        .ok_or("Check the place or district.")?
        .trim()
        .to_uppercase();
    let sheet = a
        .get("sheet")
        .map_or(Some(2), Value::as_u64)
        .filter(|n| (1..=9999).contains(n))
        .ok_or("Use a sheet number from 1 to 9999.")?;
    let query = format!("{state} {target} sheet {sheet}");
    let g = &scope.grants;
    let matches = g.search_health.request(Some("1950 Census"), || {
        archives::census(&query, 15, |url| {
            check()?;
            fetch(url)
        })
    })?;
    check()?;
    if field == "place" {
        return Ok(json!({"matches":matches,"state":state,"sheet":sheet}));
    }
    let [item] = matches.as_slice() else {
        return Err("No unique census image. Check the district and sheet.".into());
    };
    let url = item["url"]
        .as_str()
        .filter(|u| {
            u.starts_with("https://nara-1950-census.s3.amazonaws.com/1950census/")
                && u.ends_with(".jpg")
        })
        .ok_or("Unexpected archive location.")?;
    if item["state"] != state
        || item["sheet"] != sheet
        || !item["district"]
            .as_str()
            .is_some_and(|d| d.eq_ignore_ascii_case(&target))
    {
        return Err("The census entry does not match the request.".into());
    }
    let mut record = read(url)?;
    check()?;
    if !record["text"].is_string() {
        return Err("Missing census transcription.".into());
    }
    record["title"] = item["title"].clone();
    record["metadata"] = json!({"state":state,"district":target,"sheet":sheet,"nextSheet":(sheet<9999).then_some(sheet+1)});
    super::save_source(g, &mut record, url);
    Ok(record)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(url: &str) -> Result<String> {
        if url.ends_with("metadata/html/aa.html") {
            return Ok("<tr><td rowspan=2>State</td><td>County</td><td>1-20</td><td></td><td>Lake Town</td><td>Population Schedule</td><td>1950census/AA/AA 1-20</td></tr>".into());
        }
        assert!(url.starts_with("https://nara-1950-census.s3.amazonaws.com/?"));
        Ok("<Key>1950census/AA/AA 1-20/AA 1-20-0002.jpg</Key>".into())
    }
    #[test]
    fn searches_only_the_archive_and_records_exactly_one_selected_image() {
        let mut scope = Scope::default();
        let read = json!({"tool":"census_reader","action":"read","state":"aa","district":"1-20"});
        assert!(lookup(&scope, &read, |_| panic!(), &mut || Ok(()), |_| panic!()).is_err());
        scope.tools.push("census_reader".into());
        let districts =
            json!({"tool":"census_reader","action":"districts","state":"AA","place":"Lake Town"});
        let list = lookup(&scope, &districts, fixture, &mut || Ok(()), |_| panic!()).unwrap();
        assert_eq!(list["matches"][0]["district"], "1-20");
        assert!(scope.grants.sources.borrow().is_empty());
        let mut nearby = read.clone();
        nearby["district"] = json!("1-2");
        assert!(lookup(&scope, &nearby, fixture, &mut || Ok(()), |_| panic!()).is_err());
        for (field, value) in [
            ("url", json!("https://example.org/x")),
            ("state", json!("AA/")),
            ("sheet", json!(0)),
            ("sheet", json!(10000)),
            ("sheet", json!(2.2)),
            ("place", json!("Town")),
            ("district", json!("2-1/3")),
            ("page", json!(1)),
        ] {
            let mut invalid = read.clone();
            invalid[field] = value;
            assert!(
                lookup(
                    &scope,
                    &invalid,
                    |_| panic!(),
                    &mut || panic!(),
                    |_| panic!()
                )
                .is_err()
            );
        }
        let mut calls = 0;
        assert!(
            lookup(
                &scope,
                &read,
                fixture,
                &mut || {
                    calls += 1;
                    if calls >= 3 {
                        Err("Stopped".into())
                    } else {
                        Ok(())
                    }
                },
                |_| panic!()
            )
            .is_err()
        );
        assert!(scope.grants.sources.borrow().is_empty());
        let result = lookup(&scope, &read, fixture, &mut || Ok(()), |url| {
            assert_eq!(url, list["matches"][0]["url"].as_str().unwrap());
            Ok(json!({"text":"First Name\tHead","method":"vision-table"}))
        })
        .unwrap();
        let g = &scope.grants;
        assert_eq!(result["metadata"]["nextSheet"], 3);
        assert_eq!(g.sources.borrow().as_slice(), std::slice::from_ref(&result));
        assert!(g.discovered.borrow().is_empty() && g.downloads.borrow().is_empty());
        let chat = crate::store::Chat {
            agent: "r".into(),
            events: vec![json!({"action":read,"result":result})],
            ..Default::default()
        };
        let mut guide =
            crate::research_guide::sheets::Sheets::restore("", true, 2, &[chat], "r", &[]);
        let lead = guide.hint().unwrap();
        assert_eq!(lead["district"], "1-20");
        assert_eq!(lead["sheet"], 3);
        assert!(!guide.observe(&districts, &list, &[]));
    }
}
