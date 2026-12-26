// Daily, local evidence archives. They have no executable state, grants or
// model history. Recovery creates a new file and never edits the workspace.
use crate::{capabilities::Grants, crawler, engine, store::*};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, path::Path};
use time::Date;

fn collect(store: &Store, day: Date) -> Result<Option<Vec<u8>>> {
    let mut owners = BTreeMap::new();
    for owner in &store.agents {
        let id = &owner.id;
        if id.is_empty() {
            continue;
        }
        let mut scope = Grants::default();
        crawler::restore(
            &store.chats,
            &Chat {
                agent: id.clone(),
                ..Default::default()
            },
            &mut scope,
        );
        let documents = scope.sources.into_inner();
        let records = scope.notebook.into_inner();
        let index = scope.index.into_inner();
        let library = store.ext.families.get(id);
        let history = store.ext.source_history.get(id);
        if documents.is_empty()
            && records.is_empty()
            && index.empty()
            && library.is_none()
            && history.is_none()
        {
            continue;
        }
        let pages:Vec<_>=documents.iter().map(|doc|{
 let mut page=json!({"versionId":crawler::version_id(doc),"url":doc["url"],"text":doc["text"]});
 for key in ["title","version","checked","matched","page"]{
 if let Some(v)=doc.get(key){page[key]=v.clone()}
 }
 page
 }).collect();
        owners.insert(id,json!({"pages":pages,"library":library,"records":records,"crawler":index,"history":history}));
    }
    if owners.is_empty() {
        return Ok(None);
    }
    let data = json!({"format":"backbone-gpui-research-1","date":day.to_string(),"agents":owners});
    let checksum = engine::version(&data.to_string());
    serde_json::to_vec(&json!({"data":data,"checksum":checksum}))
        .map(Some)
        .map_err(|e| e.to_string())
}

fn verify(bytes: &[u8]) -> Result<String> {
    let v: Value = serde_json::from_slice(bytes).map_err(|_| "Invalid research backup.")?;
    let data = &v["data"];
    if data["format"] != "backbone-gpui-research-1"
        || v["checksum"] != engine::version(&data.to_string())
        || data["agents"].as_object().is_none_or(|a| a.is_empty())
    {
        return Err("Research backup failed verification.".into());
    }
    let date = data["date"]
        .as_str()
        .filter(|s| day_name(s))
        .ok_or("Invalid backup date.")?;
    for entry in data["agents"].as_object().unwrap().values() {
        for page in entry["pages"].as_array().ok_or("Missing pages.")? {
            if !page["url"].is_string()
                || !page["text"].is_string()
                || page["versionId"] != crawler::version_id(page)
            {
                return Err("Invalid document version.".into());
            }
        }
    }
    Ok(date.to_owned())
}
fn day_name(name: &str) -> bool {
    if name.len() != 10 || !name.is_ascii() {
        return false;
    }
    let mut parts = name.split('-');
    let date = (|| {
        Date::from_calendar_date(
            parts.next()?.parse().ok()?,
            time::Month::try_from(parts.next()?.parse::<u8>().ok()?).ok()?,
            parts.next()?.parse().ok()?,
        )
        .ok()
    })();
    date.is_some_and(|d| d.to_string() == name)
}
fn read(path: &Path) -> Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("Select a regular research backup file.".into());
    }
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    verify(&bytes)?;
    Ok(bytes)
}
pub fn recover(source: &Path, destination: &Path) -> Result<()> {
    let bytes = read(source)?;
    create_private(destination, &bytes)?;
    if read(destination)? != bytes {
        return Err("Recovered file did not match.".into());
    }
    Ok(())
}
fn snapshot(profile: &Path, day: Date, vault: &crate::vault::Vault) -> Result<()> {
    let dir = profile.join("research-backups");
    if dir.is_symlink() {
        return Err("The backup folder is a link.".into());
    }
    let path = dir.join(format!("{day}.json"));
    if path.try_exists().map_err(|e| e.to_string())? {
        read(&path)?;
        return Ok(());
    }
    let workspace = profile.join("workspace.json");
    if !workspace.try_exists().map_err(|e| e.to_string())? {
        return Ok(());
    }
    if workspace.is_symlink() {
        return Err("Invalid profile path.".into());
    }
    let bytes = vault.decode(
        crate::vault::WORKSPACE,
        fs::read(workspace).map_err(|e| e.to_string())?,
    )?;
    let store: Store =
        serde_json::from_slice(&bytes).map_err(|_| "Could not read saved research.")?;
    let Some(bytes) = collect(&store, day)? else {
        return Ok(());
    };
    drop(store);
    verify(&bytes)?;
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        builder.mode(0o700);
        if dir.is_dir() {
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))
                .map_err(|e| e.to_string())?;
        }
    }
    if !dir.is_dir() {
        builder.create(&dir).map_err(|e| e.to_string())?;
    }
    create_private(&path, &bytes)?;
    if read(&path)? != bytes {
        return Err("Could not verify backup.".into());
    }
    let mut files: Vec<_> = fs::read_dir(&dir)
        .map_err(|e| e.to_string())?
        .filter_map(|entry| {
            let entry = entry.ok()?;
            if !entry.file_type().ok()?.is_file() {
                return None;
            }
            let name = entry.file_name().into_string().ok()?;
            let date = name.strip_suffix(".json")?;
            (day_name(date) && name <= format!("{day}.json")).then(|| entry.path())
        })
        .collect();
    files.sort();
    let mut retained = 0;
    for old in files.iter().rev() {
        // Leave unrelated files and damaged copies for manual review.
        if fs::read(old)
            .ok()
            .and_then(|bytes| verify(&bytes).ok())
            .is_some_and(|date| old.file_stem().is_some_and(|n| n == date.as_str()))
        {
            retained += 1;
            if retained > 7 {
                fs::remove_file(old).map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
}

impl crate::Desktop {
    pub fn backup_research(&self, cx: &mut gpui::Context<Self>) {
        let Some(profile) = &self.profile else { return };
        let dir = profile.dir.clone();
        let vault = profile.vault.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(
                    async move { snapshot(&dir, time::OffsetDateTime::now_utc().date(), &vault) },
                )
                .await;
            if let Err(err) = result {
                let _ = this.update(cx, |app, cx| {
                    app.error = format!("Research backup failed. {err}");
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

#[test]
fn daily_copies_are_private_scoped_and_recover_only_to_new_files() {
    let root = std::env::temp_dir().join(id());
    let (profile, mut data) =
        Profile::open_with(root.clone(), |_| crate::vault::Vault::from_key(&[5; 32])).unwrap();
    let day = Date::from_calendar_date(2024, time::Month::February, 25).unwrap();
    let dir = root.join("research-backups");
    let path = |n: i64| dir.join(format!("{}.json", day + time::Duration::days(n)));
    snapshot(&root, day, &profile.vault).unwrap();
    assert!(!dir.exists());
    data.agents.push(AgentRecord {
        id: "a".into(),
        last: 0,
        next_run: None,
        settings: Agent {
            instructions: "skip-me".into(),
            ..Default::default()
        },
    });
    data.chats.push(Chat{id:"run".into(),agent:"a".into(),messages:vec![Message::new("user","skip-me".into())],events:vec![
 json!({"request":{"text":"skip-me"},"scope":"agent","agent":"a"}),
 json!({"action":{"tool":"open_page"},"result":{"url":"https://example.org","text":"sample","other":"skip-me"}}),
 json!({"action":{"tool":"read_mail"},"result":{"text":"skip-me"}}),
 json!({"request":{},"scope":"agent","agent":"elsewhere"}),
 json!({"action":{"tool":"open_page"},"result":{"url":"https://example.org","text":"skip-me"}}),
 ],..Default::default()});
    profile.save(&data).unwrap();
    snapshot(&root, day, &profile.vault).unwrap();
    let original = read(&path(0)).unwrap();
    let text = std::str::from_utf8(&original).unwrap();
    assert!(text.contains("sample") && !text.contains("skip-me"));
    data.chats[0].events[1]["result"]["text"] = json!("revision");
    profile.save(&data).unwrap();
    snapshot(&root, day, &profile.vault).unwrap();
    assert_eq!(fs::read(path(0)).unwrap(), original);
    let target = root.join("recovered.json");
    recover(&path(0), &target).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }
    fs::write(dir.join("2020-01-01.json"), b"unrelated").unwrap();
    for i in 1..9 {
        snapshot(&root, day + time::Duration::days(i), &profile.vault).unwrap();
    }
    assert!(!path(1).exists() && path(2).exists() && path(8).exists());
    assert!(dir.join("2020-01-01.json").is_file());
    assert!(recover(&path(8), &target).is_err());
    assert_eq!(read(&target).unwrap(), original);
    let bytes = fs::read_to_string(path(8))
        .unwrap()
        .replace("revision", "damage");
    fs::write(path(8), bytes).unwrap();
    assert!(recover(&path(8), &root.join("failed.json")).is_err());
    assert!(!root.join("failed.json").exists());
    drop(profile);
    fs::remove_dir_all(root).unwrap();
}
