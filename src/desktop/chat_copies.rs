// The workspace remains authoritative. A bounded queue coalesces saves while
// a single worker updates private chat files. Never read them as model input.
use crate::{
    fabrication::{directory, normalized},
    store::{Result, Store, atomic_write},
};
use serde::Deserialize;
use serde_json::value::RawValue;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender, TrySendError},
    },
    thread::JoinHandle,
};

#[derive(Default)]
pub struct Writer {
    sender: Option<SyncSender<()>>,
    thread: Option<JoinHandle<()>>,
    failure: Arc<AtomicBool>,
}
impl Writer {
    pub fn start(root: PathBuf, store: &Store, vault: crate::vault::Vault) -> Self {
        let (tx, rx) = mpsc::sync_channel(1);
        let failure = Arc::new(AtomicBool::new(false));
        let status = failure.clone();
        let mut known: HashMap<_, _> = store
            .chats
            .iter()
            .filter(|c| c.agent.is_empty() && c.project != crate::REFLECTION && !c.id.is_empty())
            .map(|c| (c.id.clone(), None))
            .collect();
        if !known.is_empty() {
            let _ = tx.try_send(());
        }
        let thread = std::thread::Builder::new()
            .name("chat-files".into())
            .spawn(move || {
                while rx.recv().is_ok() {
                    if refresh(&root, &mut known, &vault).is_err() {
                        status.store(true, Ordering::Release);
                    }
                }
            })
            .ok();
        if thread.is_none() {
            failure.store(true, Ordering::Release);
        }
        Self {
            sender: Some(tx),
            thread,
            failure,
        }
    }
    pub fn update(&self) {
        if let Some(tx) = &self.sender
            && matches!(tx.try_send(()), Err(TrySendError::Disconnected(_)))
        {
            self.failure.store(true, Ordering::Release);
        }
    }
    pub fn take_failure(&self) -> bool {
        self.failure.swap(false, Ordering::AcqRel)
    }
    pub fn finish(&mut self) {
        self.sender.take();
        if let Some(worker) = self.thread.take() {
            let _ = worker.join();
        }
    }
}

#[derive(Deserialize)]
struct Workspace<'a> {
    #[serde(borrow, default)]
    chats: Vec<&'a RawValue>,
}
#[derive(Deserialize)]
struct Header {
    id: String,
    #[serde(default)]
    project: String,
    #[serde(default)]
    agent: String,
}
fn file(root: &Path, key: &str) -> Result<PathBuf> {
    let base = directory(root.join("code"))?;
    let chat = directory(base.join(normalized(key)?))?;
    Ok(directory(chat.join(".backbone"))?.join("chat.json"))
}
fn existing(path: &Path, owner: &str) -> Result<Option<blake3::Hash>> {
    let metadata = match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        other => other.map_err(|e| e.to_string())?,
    };
    if !metadata.is_file() {
        return Err("Invalid chat copy.".into());
    }
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    if !serde_json::from_slice::<Header>(&bytes)
        .is_ok_and(|h| h.id == owner && h.agent.is_empty() && h.project != crate::REFLECTION)
    {
        return Err("This chat file belongs to another record.".into());
    }
    Ok(Some(blake3::hash(&bytes)))
}
fn refresh(
    root: &Path,
    known: &mut HashMap<String, Option<blake3::Hash>>,
    vault: &crate::vault::Vault,
) -> Result<()> {
    let bytes = fs::read(root.join("workspace.json")).map_err(|e| e.to_string())?;
    let bytes = vault.decode(crate::vault::WORKSPACE, bytes)?;
    let source: Workspace = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let mut keep = HashSet::new();
    let mut failed = false;
    for raw in source.chats {
        let h: Header = serde_json::from_str(raw.get()).map_err(|e| e.to_string())?;
        if !h.agent.is_empty() || h.project == crate::REFLECTION || h.id.is_empty() {
            continue;
        }
        let key = h.id;
        keep.insert(key.clone());
        // Keep the imported mail disclosure inside the workspace vault.
        let filtered;
        let data = if raw.get().contains("\"mail_sources\":")
            || raw.get().contains("\"historical_resources\":")
        {
            let mut chat: crate::store::Chat =
                serde_json::from_str(raw.get()).map_err(|e| e.to_string())?;
            chat.historical_resources = Default::default();
            for message in &mut chat.messages {
                message.mail_sources = None;
            }
            filtered = serde_json::to_vec(&chat).map_err(|e| e.to_string())?;
            filtered.as_slice()
        } else {
            raw.get().as_bytes()
        };
        let hash = blake3::hash(data);
        if known.get(&key) == Some(&Some(hash)) {
            continue;
        }
        let result = file(root, &key).and_then(|path| {
            if existing(&path, &key)? != Some(hash) {
                atomic_write(&path, data)?;
            }
            Ok(())
        });
        if result.is_ok() {
            known.insert(key, Some(hash));
        } else {
            failed = true;
        }
    }
    // Only remove the app-owned JSON. Source files stay in the chat folder.
    known.retain(|key, _| {
        if keep.contains(key) {
            return true;
        }
        let result = file(root, key).and_then(|path| {
            if existing(&path, key)?.is_some() {
                fs::remove_file(path).map_err(|e| e.to_string())?;
            }
            Ok(())
        });
        failed |= result.is_err();
        result.is_err()
    });
    if failed {
        Err("Could not update all chat files.".into())
    } else {
        Ok(())
    }
}

#[test]
fn saved_chat_files_are_private_current_and_separate_from_generated_files() {
    use crate::store::{Chat, Connection, Profile};
    let tmp = tempfile::tempdir().unwrap();
    let (profile, mut data) = Profile::open(tmp.path().to_owned()).unwrap();
    data.new_chat("alpha".into(), String::new());
    let id = data.current.clone();
    let chat = profile.code_folder(&id).unwrap();
    let path = chat.join(".backbone/chat.json");
    let source = chat.join("example.md");
    fs::write(&source, "keep").unwrap();
    data.chats.push(Chat {
        id: "private-agent".into(),
        agent: "agent".into(),
        ..Default::default()
    });
    data.chats.push(Chat {
        id: "reflection".into(),
        project: crate::REFLECTION.into(),
        ..Default::default()
    });
    let mut m = crate::store::Message::new("user", "Question".into());
    m.mail_sources = Some(crate::store::MailSources {
        project: "alpha".into(),
        lines: vec!["private header".into()],
    });
    data.chats[0].messages.push(m);
    data.chats[0].historical_resources.paths.push((
        "archive".into(),
        "".into(),
        "previous.txt".into(),
    ));
    for n in 0..5 {
        data.chats[0].draft = format!("Draft {n}");
        profile.save(&data).unwrap();
    }
    drop(profile);
    let copy: Chat = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(copy.id, id);
    assert!(copy.messages[0].mail_sources.is_none());
    assert!(copy.historical_resources.empty());
    assert_eq!(copy.draft, "Draft 4");
    assert_eq!(fs::read_dir(chat.parent().unwrap()).unwrap().count(), 1);
    #[cfg(unix)]
    assert_eq!(
        std::os::unix::fs::MetadataExt::mode(&path.metadata().unwrap()) & 0o777,
        0o600
    );
    let folder = Connection {
        folder: chat.to_string_lossy().into(),
        writable: true,
        ..Default::default()
    };
    assert_eq!(
        folder.list("").unwrap(),
        vec![("example.md".to_owned(), false)]
    );
    assert!(folder.read(".backbone/chat.json").is_err());
    assert!(folder.new_file(".BACKBONE/private.md").is_err());
    assert!(crate::engine::read(path.parent().unwrap().to_str().unwrap(), "chat.json").is_err());
    let (profile, mut data) = Profile::open(tmp.path().to_owned()).unwrap();
    data.chats.clear();
    profile.save(&data).unwrap();
    drop(profile);
    assert!(!path.exists());
    assert_eq!(fs::read_to_string(source).unwrap(), "keep");
}

#[test]
#[cfg(unix)]
fn metadata_link_and_foreign_file_do_not_replace_user_data_or_block_workspace_save() {
    use crate::store::Profile;
    let tmp = tempfile::tempdir().unwrap();
    let (mut p, mut s) = Profile::open(tmp.path().to_owned()).unwrap();
    s.new_chat("one".into(), String::new());
    let dir = p.code_folder(&s.current).unwrap();
    let other = tmp.path().join("unrelated");
    fs::create_dir(&other).unwrap();
    std::os::unix::fs::symlink(&other, dir.join(".backbone")).unwrap();
    s.new_chat("two".into(), String::new());
    let second = file(&p.dir, &s.current).unwrap();
    fs::write(&second, r#"{"id":"other"}"#).unwrap();
    p.save(&s).unwrap();
    p.copies.finish();
    assert!(p.copies.take_failure());
    assert_eq!(p.load().unwrap().chats.len(), 2);
    assert_eq!(fs::read_dir(other).unwrap().count(), 0);
    assert_eq!(fs::read_to_string(second).unwrap(), r#"{"id":"other"}"#);
}
