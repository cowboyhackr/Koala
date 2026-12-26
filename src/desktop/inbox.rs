//! Manual mailbox requests belong to one open dialog. Never apply a delayed
//! page, message, or error to a replacement dialog, even for the same account.
use super::*;
use panels::{Done, Layer};
use serde_json::Value;
use std::sync::Arc;

#[derive(Clone)]
pub(super) struct Request {
    pub account: Account,
    pub folder: String,
    pub uid: String,
    pub offset: usize,
    folders: bool,
}
impl Desktop {
    pub(super) fn close_inbox(&mut self) {
        self.panel.inbox_request = None;
        self.panel.mail_folders = Value::Null;
        self.panel.mail_cursor = Default::default();
        self.panel.list = Value::Null;
        self.panel.message = Value::Null;
        self.clear_reply();
        self.form.remove("ext_query");
        self.form.remove("ext_mailbox");
    }
    fn inbox_account(&self) -> Option<&Account> {
        if self.panel.overlay != Some(Layer::Inbox) || self.panel.key.is_empty() {
            return None;
        }
        let mut matches = self.data.ext.mail.iter().filter(|a| a.id == self.panel.key);
        let a = matches.next()?;
        (matches.next().is_none()
            && !a.project.is_empty()
            && a.project == self.get("project_account")
            && self.data.projects.iter().any(|p| p.id == a.project))
        .then_some(a)
    }
}
impl Request {
    pub fn new(a: &Desktop, uid: &str, offset: usize) -> Result<Self> {
        let account = a
            .inbox_account()
            .ok_or("Select the mailbox in its project.")?
            .clone();
        mail::check_binding(&account)?;
        let folder = a.get("ext_mailbox").to_owned();
        if !mail::valid_folder(&folder) || folder.is_empty() || (!uid.is_empty() && offset != 0) {
            return Err("Select a mail folder.".into());
        }
        let folders = a.panel.mail_folders.is_null()
            && uid.is_empty()
            && offset == 0
            && (account.provider != "Gmail" || folder != "INBOX" || a.yes("mail_folders"));
        Ok(Self {
            account,
            folder,
            uid: uid.to_owned(),
            offset,
            folders,
        })
    }
    pub fn finish(self: &Arc<Self>, a: &mut Desktop) -> bool {
        if !a
            .panel
            .inbox_request
            .as_ref()
            .is_some_and(|v| Arc::ptr_eq(v, self))
        {
            return false;
        }
        a.panel.inbox_request = None;
        a.inbox_account() == Some(&self.account) && a.get("ext_mailbox") == self.folder
    }
    pub fn fetch(
        &self,
        query: &str,
        generation: Value,
        mut cursor: mail::Cursor,
        mut read: impl FnMut(&str, &str, usize, &mut mail::Cursor) -> Result<Value>,
    ) -> Result<Done> {
        let key = self.account.id.clone();
        if !self.uid.is_empty() {
            let mut v = read("read_mail", &self.uid, 0, &mut cursor)?;
            if generation != v["uidValidity"] {
                return Err("Mailbox changed. Search again.".into());
            }
            v["id"] = json!(self.uid);
            v["folder"] = json!(self.folder);
            return Ok(Done::Message(key, self.folder.clone(), v));
        }
        let folders = if self.folders {
            let rows = read("folders", "", 0, &mut mail::Cursor::default())?;
            if !rows.is_array() {
                return Err("Cannot list mail folders.".into());
            }
            Some(rows)
        } else {
            None
        };
        let mut list = read("search_mail", query, self.offset, &mut cursor)?;
        if !list["messages"].is_array() {
            return Err("Cannot list mail messages.".into());
        }
        list["folder"] = json!(self.folder);
        list["query"] = json!(query);
        if let Some(v) = folders {
            list["folders"] = v;
        }
        Ok(Done::List(key, self.offset, list, Box::new(cursor)))
    }
}

#[cfg(all(test, feature = "snapshots"))]
mod tests {
    use super::{
        Account, Arc, Cmd, Desktop, Layer, Project, Request, Store, TestAppContext, Value, panels,
    };
    use serde_json::json;
    #[gpui::test]
    fn folder_discovery_and_late_mail_responses_follow_the_active_dialog(cx: &mut TestAppContext) {
        cx.add_window(Desktop::new)
            .update(cx, |a, _, cx| {
                a.data = Store::default();
                a.data.projects.push(Project {
                    id: "studio".into(),
                    ..Default::default()
                });
                let account = Account {
                    id: "one".into(),
                    project: "studio".into(),
                    host: "imap.gmail.com".into(),
                    provider: "Gmail".into(),
                    email: "demo@example.test".into(),
                    ..Default::default()
                };
                a.data.ext.mail.push(account.clone());
                a.put("project_account", "studio");
                a.dispatch(panels::show(Layer::Inbox, "one"), cx);

                let first = Arc::new(Request::new(a, "", 0).unwrap());
                let result = first
                    .fetch(
                        "maps",
                        Value::Null,
                        Default::default(),
                        |op, input, offset, _| {
                            assert_eq!((op, input, offset), ("search_mail", "maps", 0));
                            Ok(json!({"messages":[]}))
                        },
                    )
                    .unwrap();
                let panels::Done::List(_, _, page, _) = result else {
                    panic!()
                };
                assert_eq!(page["folder"], "INBOX");
                assert_eq!(page["query"], "maps");
                a.panel.inbox_request = Some(first.clone());
                a.dispatch(Cmd::Close, cx);
                assert!(a.panel.inbox_request.is_none());
                a.dispatch(panels::show(Layer::Inbox, "one"), cx);
                a.put("mail_folders", "true");
                let second = Arc::new(Request::new(a, "", 0).unwrap());
                a.panel.inbox_request = Some(second.clone());
                assert!(!first.finish(a));
                assert!(
                    second
                        .fetch("", Value::Null, Default::default(), |op, _, _, _| {
                            assert_eq!(op, "folders");
                            Err("Unavailable".into())
                        })
                        .is_err()
                );
                assert!(second.finish(a));
                a.put("ext_mailbox", "Archive");
                let read = Arc::new(Request::new(a, "7", 0).unwrap());
                let response = read.fetch("", json!(13), Default::default(), |op, uid, _, _| {
                    assert_eq!((op, uid), ("read_mail", "7"));
                    Ok(json!({"uidValidity":14}))
                });
                assert!(response.is_err());
                a.panel.inbox_request = Some(read.clone());
                a.data.ext.mail[0].email = "other@example.test".into();
                assert!(!read.finish(a));
                a.data.ext.mail.push(account);
                assert!(Request::new(a, "", 0).is_err());
                a.data.ext.mail.pop();
                a.put("project_account", "other");
                assert!(Request::new(a, "", 0).is_err());
            })
            .unwrap();
    }
}
