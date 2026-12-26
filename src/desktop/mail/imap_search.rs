//! IMAP continuations refer to one search and folder generation. New deliveries
//! cannot move the start of the next page.
use super::{Account, Result, Value, json, windows::Window};

const PAGE: usize = 10;
const STALE: &str = "The mailbox changed. Search again.";

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Position {
    scope: String,
    offset: usize,
    generation: u32,
    before: u32,
}

pub(super) struct Search {
    scope: String,
    generation: u32,
    offset: usize,
    before: Option<u32>,
    pub criteria: String,
}

impl Search {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        a: &Account,
        folder: &str,
        text: &str,
        window: Option<&Window>,
        generation: Option<u32>,
        google: bool,
        offset: usize,
        position: Option<&Position>,
    ) -> Result<Self> {
        let generation = generation.filter(|n| *n > 0).ok_or(STALE)?;
        if text.encode_utf16().count() > 2000 || text.chars().any(char::is_control) {
            return Err("Enter a shorter mail search.".into());
        }
        let raw = a.provider == "Gmail" && google;
        let mut criteria = if text.is_empty() {
            "ALL".into()
        } else {
            let field = if raw { "X-GM-RAW" } else { "TEXT" };
            format!(
                "{field} \"{}\"",
                text.replace('\\', "\\\\").replace('"', "\\\"")
            )
        };
        if let Some(window) = window {
            criteria = window.imap(&criteria)?;
        }
        let scope = crate::engine::version(&json!([a, folder, window, criteria]).to_string());
        let before = if offset == 0 {
            None
        } else {
            let prior = position
                .filter(|p| {
                    p.scope == scope
                        && p.generation == generation
                        && p.offset == offset
                        && p.before > 1
                })
                .ok_or(STALE)?;
            criteria.push_str(&format!(" UID 1:{}", prior.before - 1));
            Some(prior.before)
        };
        Ok(Self {
            scope,
            generation,
            offset,
            before,
            criteria,
        })
    }
    pub fn page(self, mut ids: Vec<u32>) -> Result<(Vec<u32>, Option<Position>)> {
        if ids
            .iter()
            .any(|&id| id == 0 || self.before.is_some_and(|n| id >= n))
        {
            return Err(STALE.into());
        }
        ids.sort_unstable_by(|a, b| b.cmp(a));
        ids.dedup();
        let next = if ids.len() > PAGE {
            ids.truncate(PAGE);
            Some(Position {
                scope: self.scope,
                generation: self.generation,
                offset: self.offset.checked_add(PAGE).ok_or(STALE)?,
                before: ids[PAGE - 1],
            })
        } else {
            None
        };
        Ok((ids, next))
    }
}
impl Position {
    pub fn offset(&self) -> usize {
        self.offset
    }
}
pub(super) fn ordered(ids: &[u32], rows: Vec<(u32, Value)>) -> Result<Vec<Value>> {
    if rows.len() != ids.len() {
        return Err(STALE.into());
    }
    let mut selected = rows
        .into_iter()
        .collect::<std::collections::BTreeMap<_, _>>();
    ids.iter()
        .map(|id| selected.remove(id).ok_or_else(|| STALE.to_owned()))
        .collect()
}

// The identifier is scoped evidence, never an access grant. The server
// binding and permission checks still apply before any message fetch.
pub(super) fn message_id(
    a: &Account,
    folder: &str,
    generation: Option<u32>,
    uid: u32,
) -> Result<String> {
    let g = generation.filter(|n| *n > 0).ok_or(STALE)?;
    if uid == 0 {
        return Err(STALE.into());
    }
    let key = crate::engine::version(&json!([a, folder, g, uid]).to_string());
    Ok(format!("imap.{uid}.{key}"))
}
pub(super) fn original_uid(id: &str) -> Option<&str> {
    let (uid, key) = id.strip_prefix("imap.")?.split_once('.')?;
    (key.len() == 44 && uid.parse::<u32>().is_ok_and(|n| n > 0)).then_some(uid)
}
pub(super) fn selected_uid(
    a: &Account,
    folder: &str,
    generation: Option<u32>,
    id: &str,
) -> Result<u32> {
    let uid = original_uid(id)
        .and_then(|n| n.parse().ok())
        .ok_or("Choose a message from Search Mail.")?;
    if message_id(a, folder, generation, uid)? != id {
        return Err(STALE.into());
    }
    Ok(uid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{capabilities::Grants, mail::Cursor};
    fn gmail() -> Account {
        Account {
            id: "one".into(),
            email: "name@example.org".into(),
            provider: "Gmail".into(),
            host: "imap.gmail.com".into(),
            ..Default::default()
        }
    }
    #[test]
    fn imap_search_uses_selected_provider_capabilities_and_quotes_text() {
        let g = gmail();
        let search =
            |a: &Account, q: &str, raw| Search::new(a, "INBOX", q, None, Some(5), raw, 0, None);
        assert_eq!(search(&g, "", true).unwrap().criteria, "ALL");
        assert_eq!(
            search(&g, "from:team", true).unwrap().criteria,
            r#"X-GM-RAW "from:team""#
        );
        assert_eq!(
            search(&g, r#"the "draft" \ files"#, false)
                .unwrap()
                .criteria,
            r#"TEXT "the \"draft\" \\ files""#
        );
        let mut z = g.clone();
        z.provider = "Zoho".into();
        z.host = "imappro.zoho.ca".into();
        assert_eq!(
            search(&z, "review", true).unwrap().criteria,
            r#"TEXT "review""#
        );
        for query in ["line\nbreak", "tab\tstop", &"🍎".repeat(1001)] {
            assert!(search(&g, query, false).is_err());
        }
    }
    #[test]
    fn pagination_is_bound_to_the_query_account_folder_and_uid_validity() {
        let account = gmail();
        let first =
            Search::new(&account, "INBOX", "project", None, Some(7), true, 0, None).unwrap();
        let (ids, prior) = first.page((1..=18).collect()).unwrap();
        assert_eq!(ids, (9..=18).rev().collect::<Vec<_>>());
        let encoded = serde_json::to_string(&prior).unwrap();
        assert!(!encoded.contains("example.org") && !encoded.contains("project"));
        let prior: Position = serde_json::from_str(&encoded).unwrap();
        let second = |a: &Account, f: &str, q: &str, n, g, o| {
            Search::new(a, f, q, None, n, g, o, Some(&prior))
        };
        let good = || second(&account, "INBOX", "project", Some(7), true, 10).unwrap();
        assert_eq!(good().criteria, r#"X-GM-RAW "project" UID 1:8"#);
        let remaining = (1..=20).filter(|&id| id <= 8 && id != 5).collect();
        let (last, end) = good().page(remaining).unwrap();
        assert_eq!(last, vec![8, 7, 6, 4, 3, 2, 1]);
        assert!(end.is_none());
        assert!(good().page(vec![9, 1]).is_err());
        assert!(good().page(vec![0]).is_err());
        let mut other = account.clone();
        other.project = "other".into();
        assert!(second(&other, "INBOX", "project", Some(7), true, 10).is_err());
        assert!(second(&account, "All", "project", Some(7), true, 10).is_err());
        assert!(second(&account, "INBOX", "changed", Some(7), true, 10).is_err());
        assert!(second(&account, "INBOX", "project", Some(8), true, 10).is_err());
        assert!(second(&account, "INBOX", "project", None, true, 10).is_err());
        assert!(second(&account, "INBOX", "project", Some(7), false, 10).is_err());
        assert!(second(&account, "INBOX", "project", Some(7), true, 20).is_err());
        let g = Grants::default();
        let cursor = Cursor {
            imap: Some(prior),
            ..Default::default()
        };
        cursor.save_model(&g, &account, "search_mail");
        Cursor::default().save_model(&g, &account, "read_mail");
        assert_eq!(Cursor::for_model(&g, &account).imap.unwrap().offset(), 10);
        Cursor::default().save_model(&g, &account, "search_mail");
        assert!(Cursor::for_model(&g, &account).imap.is_none());
    }
    #[test]
    fn a_uid_requires_the_same_connection_folder_and_generation_before_fetch() {
        let a = gmail();
        let id = message_id(&a, "INBOX", Some(3), 47).unwrap();
        assert_eq!(selected_uid(&a, "INBOX", Some(3), &id), Ok(47));
        let mut other = a.clone();
        other.id = "second".into();
        assert!(selected_uid(&other, "INBOX", Some(3), &id).is_err());
        assert!(selected_uid(&a, "Archive", Some(3), &id).is_err());
        assert!(selected_uid(&a, "INBOX", Some(4), &id).is_err());
        assert!(selected_uid(&a, "INBOX", Some(3), "47").is_err());
        assert!(selected_uid(&a, "INBOX", Some(3), &id.replace(".47.", ".48.")).is_err());
        let mut msg = json!({"id":"47","folder":"INBOX","uidValidity":3,"body":"note"});
        let old = crate::Store::mail_note(&a.id, &msg).unwrap();
        msg["id"] = json!(id);
        assert_eq!(crate::Store::mail_note(&a.id, &msg).unwrap(), old);
    }
    #[test]
    fn header_order_is_stable_and_incomplete_pages_fail() {
        let ids = &[9, 6];
        assert_eq!(
            ordered(ids, vec![(6, json!("older")), (9, json!("newer"))]).unwrap(),
            vec![json!("newer"), json!("older")]
        );
        for got in [vec![9], vec![9, 9], vec![9, 5], vec![9, 6, 2]] {
            assert!(ordered(ids, got.into_iter().map(|id| (id, json!({}))).collect()).is_err());
        }
    }
}
