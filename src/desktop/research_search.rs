//! The index belongs to a single working scope. The saved source versions
//! remain authoritative. Never create a second file containing research text.
use super::{now, reference};
use regex::Regex;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{collections::HashMap, sync::LazyLock};

const UNAVAILABLE: &str = "Could not search saved research.";
const SYNTAX: &str = "Invalid full-text query. Use words, a quoted phrase, or AND / OR / NOT.";

pub(super) fn challenge(title: &str, text: &str) -> bool {
    static TITLE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:client challenge|just a moment[.!…]*|checking your browser[.!…]*|robot check|security check|attention required!?(?: \| cloudflare)?)$").unwrap()
    });
    static NOTICE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:request unsuccessful\.\s*incapsula incident id\s*:|javascript is required(?: to use\b|[.!]|$)|(?:please |you need to )?enable javascript (?:to|in)\b|sign in to continue\b|access denied(?:[.!]|$)|your browser does not support javascript\b|(?:please\s+)?(?:javascript is disabled in your browser|enable javascript and cookies to continue|verify (?:that )?you are (?:a )?human|checking (?:your )?browser before accessing|performing security verification))").unwrap()
    });
    TITLE.is_match(title.trim())
        || text.encode_utf16().take(2000).count() < 2000 && NOTICE.is_match(text.trim())
}
fn repair(query: &str) -> Option<String> {
    static PARTS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#""(?:[^"]|"")*"|[()]|[^\s()"]+|\s+"#).unwrap());
    let q = query.replace("\\\"", "\"");
    let mut pos = 0;
    let mut out = Vec::new();
    for m in PARTS.find_iter(&q) {
        if m.start() != pos {
            return None;
        }
        pos = m.end();
        let word = m.as_str();
        if word.trim().is_empty() {
            continue;
        }
        if !word.starts_with('"')
            && !word.contains(['(', ')', ':', '{', '}', '^', '+', '*', '\\'])
            && word
                .bytes()
                .any(|b| b.is_ascii() && !b.is_ascii_alphanumeric() && b != b'_' && b != 26)
        {
            out.push(format!("\"{word}\""));
        } else {
            out.push(word.to_owned());
        }
    }
    (pos == q.len()).then(|| out.join(" "))
}
#[derive(Default)]
pub(super) struct Search {
    data: Option<([u8; 32], Connection)>,
}
fn signature(rows: &[Value]) -> [u8; 32] {
    let mut digest = blake3::Hasher::new();
    for row in rows {
        for k in ["url", "title", "text"] {
            let bytes = row[k].as_str().unwrap_or_default().as_bytes();
            digest.update(&(bytes.len() as u64).to_le_bytes());
            digest.update(bytes);
        }
        digest.update(&row["checked"].as_i64().unwrap_or_default().to_le_bytes());
        digest.update(&row["page"].as_u64().unwrap_or_default().to_le_bytes());
    }
    digest.finalize().into()
}
fn build(rows: &[Value]) -> rusqlite::Result<Connection> {
    let mut db = Connection::open_in_memory()?;
    db.execute_batch(
        "PRAGMA temp_store=MEMORY; CREATE VIRTUAL TABLE pages USING fts5(title,text);",
    )?;
    let txn = db.transaction()?;
    {
        let mut insert = txn.prepare("INSERT INTO pages(rowid,title,text) VALUES(?1,?2,?3)")?;
        for i in current(rows) {
            let title = rows[i]["title"].as_str().unwrap_or_default();
            let body = rows[i]["text"].as_str().unwrap_or_default();
            insert.execute(params![i as i64 + 1, title, body])?;
        }
    }
    txn.commit()?;
    Ok(db)
}
impl Search {
    pub(super) fn run(
        &mut self,
        rows: &[Value],
        query: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Value, String> {
        if query.contains('\0') {
            return Err(SYNTAX.into());
        }
        let key = signature(rows);
        if self.data.as_ref().is_none_or(|(saved, _)| *saved != key) {
            self.data = None;
            self.data = Some((key, build(rows).map_err(|_| UNAVAILABLE)?));
        }
        let (_, db) = self.data.as_ref().ok_or(UNAVAILABLE)?;
        let count = |q: &str| {
            db.query_row(
                "SELECT count(*) FROM pages WHERE pages MATCH ?1",
                [q],
                |r| r.get::<_, i64>(0),
            )
        };
        let (expression, total) = match count(query) {
            Ok(total) => (query.to_owned(), total),
            Err(rusqlite::Error::SqliteFailure(_, Some(s)))
                if s.contains("syntax error")
                    || s.contains("unterminated string")
                    || s.starts_with("no such column:") =>
            {
                let expr = repair(query).ok_or(SYNTAX)?;
                let total = count(&expr).map_err(|_| SYNTAX)?;
                (expr, total)
            }
            Err(_) => return Err(UNAVAILABLE.into()),
        };
        let total = usize::try_from(total).map_err(|_| UNAVAILABLE)?;
        let mut stmt=db.prepare("SELECT rowid,snippet(pages,1,'[',']',' … ',48) FROM pages WHERE pages MATCH ?1 ORDER BY bm25(pages,5,1),rowid LIMIT ?2 OFFSET ?3").map_err(|_|UNAVAILABLE)?;
        let mut selected = stmt
            .query(params![
                expression,
                i64::try_from(limit).map_err(|_| UNAVAILABLE)?,
                i64::try_from(offset).map_err(|_| UNAVAILABLE)?
            ])
            .map_err(|_| UNAVAILABLE)?;
        let mut matches = vec![];
        while let Some(row) = selected.next().map_err(|_| UNAVAILABLE)? {
            let id = usize::try_from(row.get::<_, i64>(0).map_err(|_| UNAVAILABLE)?)
                .map_err(|_| UNAVAILABLE)?;
            let excerpt: String = row.get(1).map_err(|_| UNAVAILABLE)?;
            let page = rows
                .get(id.checked_sub(1).ok_or(UNAVAILABLE)?)
                .ok_or(UNAVAILABLE)?;
            let mut item = reference(page);
            item["title"] = json!(page["title"].as_str().unwrap_or_default());
            item["excerpt"] = json!(excerpt.chars().take(2000).collect::<String>());
            matches.push(item);
        }
        let mut result = json!({"search":{"query":query,"count":total,"checked":now(),"results":matches.iter().map(|v|&v["versionId"]).collect::<Vec<_>>()},"matches":matches,"offset":offset,"nextOffset":offset.checked_add(limit).filter(|&next|next<total)});
        if expression != query {
            result["effectiveQuery"] = json!(expression);
            result["search"]["effectiveQuery"] = json!(expression);
        }
        Ok(result)
    }
}

pub(super) fn current(rows: &[Value]) -> Vec<usize> {
    // Keep separate document pages. A refresh replaces only its own
    // index entry, while an older version stays readable by ID.
    let mut latest = HashMap::new();
    for (i, row) in rows.iter().enumerate() {
        if !readable(row) {
            continue;
        }
        let Some(url) = row["url"].as_str() else {
            continue;
        };
        let key = (url, row["page"].as_u64());
        let version = (row["checked"].as_i64().unwrap_or_default(), i);
        let slot = latest.entry(key).or_insert(version);
        *slot = (*slot).max(version);
    }
    let mut order: Vec<_> = latest.values().map(|&(_, i)| i).collect();
    order.sort_unstable();

    order
}
pub(super) fn readable(v: &Value) -> bool {
    v["text"]
        .as_str()
        .is_some_and(|text| !challenge(v["title"].as_str().unwrap_or_default(), text))
}

pub(super) fn related(
    rows: &[Value],
    q: &str,
    limit: usize,
    records: &crate::research_plan::Records,
) -> Vec<Value> {
    if q.contains(['"', '*', ':', '(', ')', '^', '{', '}'])
        || q.split_whitespace()
            .any(|w| matches!(w, "NOT" | "AND" | "OR"))
    {
        return vec![];
    }
    let terms = crate::ranking::Query::new(q, records);
    let mut best = Vec::new();
    for i in current(rows) {
        let row = &rows[i];
        let title = row["title"].as_str().unwrap_or_default();
        let mut passages = crate::research_plan::source_candidates(
            title,
            row["text"].as_str().unwrap_or_default(),
        );
        let score = terms.rank(title, &mut passages);
        if score > 0.
            && let Some(hit) = passages.first()
        {
            let mut item = reference(row);
            item["title"] = json!(title);
            item["excerpt"] = hit["quote"].clone();
            best.push((score, item));
            best.sort_by(|a, b| b.0.total_cmp(&a.0));
            best.truncate(limit.min(3));
        }
    }
    best.into_iter().map(|(_, v)| v).collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    fn source(name: &str, title: &str, text: &str, checked: i64) -> Value {
        json!({"url":format!("https://example.org/{name}"),"title":title,"text":text,"checked":checked})
    }
    #[test]
    fn phrase_ranking_filters_prefixes_and_punctuation_follow_sqlite() {
        let mut index = Search::default();
        let docs = vec![
            source("a", "Article", "Green meadow in the north", 1),
            source("b", "Green meadow", "Records from the north", 2),
            source("c", "Archive", "Green meadows in the east", 3),
            source("d", "Client Challenge", "Green meadow", 4),
            source("e", "Bot", "Verify you are human to access green meadow", 5),
            source("f", "Catalog", "Café by Smith-Jones", 6),
        ];
        let q = r#""green meadow" AND (north OR south)"#;
        let first = index.run(&docs, q, 0, 1).unwrap();
        assert_eq!(first["search"]["count"], 2);
        assert_eq!(first["matches"][0]["title"], "Green meadow");
        assert_eq!(first["nextOffset"], 1);
        let last = index.run(&docs, q, 1, 1).unwrap();
        assert!(
            last["matches"][0]["excerpt"]
                .as_str()
                .unwrap()
                .contains("[Green meadow]")
        );
        assert!(last["nextOffset"].is_null());
        assert_eq!(
            index.run(&docs, "mead* NOT east", 0, 10).unwrap()["search"]["count"],
            2
        );
        assert_eq!(
            index.run(&docs, "title:green", 0, 10).unwrap()["search"]["count"],
            1
        );
        let near = index.run(&docs, "NEAR(green east, 4)", 0, 10).unwrap();
        assert_eq!(near["search"]["count"], 1);
        assert!(near.get("effectiveQuery").is_none());
        for bad in ["\"", "green OR", "NOT green", "test\0value"] {
            assert!(index.run(&docs, bad, 0, 10).is_err());
        }
        let result = index.run(&docs, "cafe Smith-Jones", 0, 10).unwrap();
        assert_eq!(result["effectiveQuery"], r#"cafe "Smith-Jones""#);
        assert_eq!(result["search"]["count"], 1);
        assert_eq!(
            result["search"]["results"][0],
            result["matches"][0]["versionId"]
        );
    }
    #[test]
    fn changes_rebuild_the_index_without_exposing_old_versions_or_other_scopes() {
        let mut index = Search::default();
        let mut docs = vec![source("paper", "original", "initial", 1)];
        assert_eq!(
            index.run(&docs, "initial", 0, 1).unwrap()["search"]["count"],
            1
        );
        docs.push(source("paper", "updated", "new", 3));
        docs.push(source("paper", "older", "initial", 2));
        assert_eq!(
            index.run(&docs, "initial", 0, 1).unwrap()["search"]["count"],
            0
        );
        assert_eq!(index.run(&docs, "new", 0, 1).unwrap()["search"]["count"], 1);
        docs[1]["title"] = json!("Revised");
        assert_eq!(
            index.run(&docs, "revised", 0, 1).unwrap()["search"]["count"],
            1
        );
        docs = vec![source("paper", "other", "different", 1); 3];
        assert_eq!(index.run(&docs, "new", 0, 1).unwrap()["search"]["count"], 0);
        assert_eq!(
            index.run(&docs, "different", 0, 1).unwrap()["search"]["count"],
            1
        );
        docs[0]["page"] = json!(2);
        assert_eq!(
            index.run(&docs, "different", 0, 1).unwrap()["search"]["count"],
            2
        );
        assert_eq!(
            index.run(&[], "different", 0, 1).unwrap()["search"]["count"],
            0
        );
    }
}
