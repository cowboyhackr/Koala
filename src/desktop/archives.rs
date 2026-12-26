use crate::store::Result;
use regex::Regex;
use serde_json::{Value, json};
use std::collections::HashSet;
use url::Url;

pub const CENSUS: &str = "https://nara-1950-census.s3.amazonaws.com/?district={query}";
pub const PAPERS: &str =
    "https://www.loc.gov/collections/chronicling-america/?fo=json&at=results&c=15&q={query}";

pub fn papers(body: &str, limit: usize) -> Result<Vec<Value>> {
    let data: Value =
        serde_json::from_str(body).map_err(|_| "The newspaper service did not return JSON.")?;
    let rows = data["results"]
        .as_array()
        .ok_or("No readable newspaper results.")?;
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    for row in rows {
        let Some(title) = row["title"]
            .as_str()
            .map(str::trim)
            .filter(|t| !t.is_empty())
        else {
            continue;
        };
        let Some(value) = row["url"].as_str() else {
            continue;
        };
        let Ok(mut url) = crate::services::public_url(value) else {
            continue;
        };
        if url.host_str() != Some("www.loc.gov")
            || !(url.path().starts_with("/resource/") || url.path().starts_with("/item/"))
        {
            continue;
        }
        let params: Vec<_> = url
            .query_pairs()
            .filter(|(k, _)| k != "q")
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        url.set_query(None);
        if !params.is_empty() {
            url.query_pairs_mut().extend_pairs(params);
        }
        if !seen.insert(url.to_string()) {
            continue;
        }
        let snippet = row["description"]
            .as_str()
            .or_else(|| row["description"][0].as_str())
            .unwrap_or("");
        items.push(json!({"title":title.chars().take(240).collect::<String>(),"url":url.as_str(),"description":snippet.chars().take(320).collect::<String>()}));
        if items.len() >= limit.min(15) {
            break;
        }
    }
    Ok(items)
}

pub const CENSUS_INPUT: &str = "Start with a two-letter state code, then a place or enumeration district. Optionally append sheet and a number. Omit personal names. This index searches geography only.";

pub fn census(
    query: &str,
    limit: usize,
    mut get: impl FnMut(&str) -> Result<String>,
) -> Result<Vec<Value>> {
    let parts = Regex::new(r"(?i)^([a-z]{2})\s+(.+?)(?:\s+sheet\s+([0-9]{1,4}))?$").unwrap();
    let fields = parts.captures(query.trim()).ok_or(CENSUS_INPUT)?;
    let state = fields[1].to_ascii_lowercase();
    let target = fields[2].trim().to_lowercase();
    let sheet = fields
        .get(3)
        .map_or(2, |v| v.as_str().parse::<usize>().unwrap_or_default());
    if sheet == 0 || target.is_empty() || !state.is_ascii() {
        return Err("Invalid district or sheet number.".into());
    }
    let base = Url::parse(CENSUS.split('?').next().unwrap()).unwrap();
    let index = base.join(&format!("metadata/html/{state}.html")).unwrap();
    let html = get(index.as_str())?;
    let district = Regex::new(r"^\d+-[\w-]+$").unwrap().is_match(&target);
    let rows = Regex::new(r"(?i)<tr>\s*<td rowspan=").unwrap();
    let cells = Regex::new(r"(?i)<td[^>]*>([^<]*)</td>").unwrap();
    let directory = Regex::new(r"^1950census/[a-zA-Z0-9_ -]+/[a-zA-Z0-9_ -]+$").unwrap();
    let mut results = Vec::new();
    let mut seen = HashSet::new();
    for group in rows.split(&html).skip(1) {
        let group = format!("<td rowspan={group}");
        let values = cells
            .captures_iter(&group)
            .take(80)
            .map(|m| m[1].trim().replace("&amp;", "&"))
            .collect::<Vec<_>>();
        let [region, county, id, _, detail, ..] = values.as_slice() else {
            continue;
        };
        if id.is_empty()
            || if district {
                id.to_lowercase() != target
            } else {
                ![county, id, detail]
                    .iter()
                    .any(|s| s.to_lowercase().contains(&target))
            }
        {
            continue;
        }
        let Some(path) = values
            .iter()
            .position(|v| v == "Population Schedule")
            .and_then(|i| values.get(i + 1))
        else {
            continue;
        };
        if !directory.is_match(path) || !seen.insert(path.clone()) {
            continue;
        }
        let prefix = format!("{path}/{}-{sheet:04}", path.rsplit('/').next().unwrap());
        let mut list = base.clone();
        list.query_pairs_mut()
            .append_pair("list-type", "2")
            .append_pair("max-keys", "1")
            .append_pair("prefix", &prefix);
        let result = get(list.as_str())?;
        let file = format!("{prefix}.jpg");
        if result.contains(&format!("<Key>{file}</Key>")) {
            results.push(json!({"title":format!("1950 Census · {region} · {county} · ED {id} · image {sheet}"),"url":base.join(&file).unwrap().as_str(),"description":detail.chars().take(300).collect::<String>(),"district":id,"sheet":sheet,"state":state.to_ascii_uppercase()}));
        }
        if results.len() >= limit || seen.len() >= 5 {
            break;
        }
    }
    Ok(results)
}
#[test]
fn district_and_newspaper_results_stay_on_the_provider() {
    let index = "<tr><td rowspan=2>State</td><td>County</td><td>3-5</td><td></td><td>Test place</td><td>Population Schedule</td><td>1950census/AA/AA 3-5</td>";
    let results = census("AA 3-5 sheet 4", 5, |url| {
        Ok(if url.ends_with("/aa.html") {
            index.into()
        } else {
            "<Key>1950census/AA/AA 3-5/AA 3-5-0004.jpg</Key>".into()
        })
    })
    .unwrap();
    assert_eq!(
        results[0]["url"],
        "https://nara-1950-census.s3.amazonaws.com/1950census/AA/AA%203-5/AA%203-5-0004.jpg"
    );
    assert!(census("AA 3-5 sheet 0", 5, |_| panic!()).is_err());
    assert!(
        census("AA 3-5", 5, |_| Ok(index.to_string()))
            .unwrap()
            .is_empty()
    );
    let result=papers(&json!({"results":[{"url":"https://www.loc.gov/item/test/?q=terms&sp=4","title":"Issue"},{"url":"https://example.org/item/test/","title":"Wrong site"}]}).to_string(),10).unwrap();
    assert_eq!(result.len(), 1);
    assert_eq!(result[0]["url"], "https://www.loc.gov/item/test/?sp=4");
}
