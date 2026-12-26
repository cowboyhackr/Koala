//! Platform-protected credential files. The workspace key never enters a tool,
//! saved request, connection definition or exported workspace.
use super::{UNAVAILABLE, Vault};
use crate::store::{Result, atomic_write, create_private};
use ring::rand::{SecureRandom, SystemRandom};
use sha2::{Digest, Sha256};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
#[cfg(windows)]
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::{
    fs,
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

const UNSAFE: &str = "Check the owner and permissions of the Koala key files.";
const LIMIT: usize = 8192;
const MISSING: &str = "The saved credential is unavailable. Reconnect in Settings.";

fn check(meta: &fs::Metadata, directory: bool) -> Result<()> {
    #[cfg(unix)]
    let mode = if directory { 0o700 } else { 0o600 };
    #[cfg(unix)]
    // SAFETY: geteuid has no preconditions and does not hold references.
    if meta.uid() != unsafe { libc::geteuid() }
        || meta.mode() & 0o7777 != mode
        || (directory && !meta.is_dir())
        || (!directory && (!meta.is_file() || meta.nlink() != 1))
    {
        return Err(UNSAFE.into());
    }
    #[cfg(windows)]
    if (meta.file_attributes()
        & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT)
        != 0
        || (directory && !meta.is_dir())
        || (!directory && !meta.is_file())
    {
        return Err(UNSAFE.into());
    }
    Ok(())
}
fn read(path: &Path, limit: usize) -> Result<Option<Zeroizing<Vec<u8>>>> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    #[cfg(windows)]
    options.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    let f = match options.open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(UNSAFE.into()),
    };
    check(&f.metadata().map_err(|_| UNSAFE)?, false)?;
    let mut bytes = Zeroizing::new(Vec::with_capacity(limit + 1));
    f.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| UNSAFE)?;
    if bytes.is_empty() || bytes.len() > limit {
        return Err(UNSAFE.into());
    }
    Ok(Some(bytes))
}
#[cfg(target_os = "macos")]
pub(super) fn import_key(path: PathBuf) -> Result<Vault> {
    Ok(Files::open(path, true)?.vault)
}
struct Files {
    root: PathBuf,
    vault: Vault,
}
impl Files {
    fn open(root: PathBuf, existing: bool) -> Result<Self> {
        let mut directory = fs::DirBuilder::new();
        #[cfg(unix)]
        directory.mode(0o700);
        if !existing
            && let Err(e) = directory.create(&root)
            && e.kind() != ErrorKind::AlreadyExists
        {
            return Err(UNSAFE.into());
        }
        check(&fs::symlink_metadata(&root).map_err(|_| UNAVAILABLE)?, true)?;
        let path = root.join("workspace.key");
        let stored_key = || -> Result<Option<Zeroizing<Vec<u8>>>> {
            #[cfg(windows)]
            {
                read(&path, LIMIT)?
                    .map(|data| super::windows::key(&data, false))
                    .transpose()
            }
            #[cfg(unix)]
            {
                read(&path, 32)
            }
        };
        let key = match stored_key()? {
            Some(bytes) => bytes,
            None if !existing && fs::read_dir(&root).map_err(|_| UNSAFE)?.next().is_none() => {
                let mut bytes = Zeroizing::new(vec![0; 32]);
                SystemRandom::new()
                    .fill(&mut bytes)
                    .map_err(|_| UNAVAILABLE)?;
                #[cfg(windows)]
                let encoded = super::windows::key(&bytes, true)?;
                #[cfg(unix)]
                let encoded = &bytes;
                create_private(&path, &encoded).map_err(|_| UNAVAILABLE)?;
                let stored = stored_key()?.ok_or(UNAVAILABLE)?;
                if bytes != stored {
                    return Err(UNAVAILABLE.into());
                }
                bytes
            }
            _ => return Err(UNAVAILABLE.into()),
        };
        Ok(Self {
            root,
            vault: Vault::from_key(&key)?,
        })
    }
    fn credential(&self, account: &str, change: Option<&str>) -> Result<Option<String>> {
        if account.is_empty() || account.contains('\0') {
            return Err(MISSING.into());
        }
        let purpose = format!("com.backbone.gpui/credentials/v1\0local-model\0{account}");
        let purpose = purpose.as_bytes();
        let digest: String = Sha256::digest(purpose)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let path = self.root.join(format!("{digest}.enc"));
        let previous = read(&path, LIMIT + 128)?;
        if let Some(value) = change {
            if value.is_empty() {
                if previous.is_some() {
                    fs::remove_file(&path).map_err(|_| UNSAFE)?;
                }
            } else {
                if value.len() > LIMIT {
                    return Err("Credential too large.".into());
                }
                let encrypted = self.vault.encode(purpose, value.as_bytes().to_vec())?;
                atomic_write(&path, &encrypted).map_err(|_| UNSAFE)?;
            }
            return Ok(None);
        }
        let Some(mut bytes) = previous else {
            return Ok(None);
        };
        let clear = self
            .vault
            .decode(purpose, std::mem::take(&mut *bytes))
            .map_err(|_| MISSING)?;
        Ok(Some(String::from_utf8(clear).map_err(|_| MISSING)?))
    }
}

#[cfg(not(any(test, feature = "snapshots")))]
fn files(existing: bool) -> Result<Files> {
    #[cfg(target_os = "macos")]
    let root = crate::home().with_file_name(super::KEY_DIR);
    #[cfg(not(target_os = "macos"))]
    let root = crate::home().join(super::KEY_DIR);
    Files::open(root, existing)
}
#[cfg(not(any(test, feature = "snapshots")))]
pub(super) fn load(existing: bool) -> Result<Vault> {
    Ok(files(existing)?.vault)
}
#[cfg(not(any(test, feature = "snapshots")))]
pub(crate) fn model_key(account: &str, change: Option<&str>) -> Result<Option<String>> {
    files(true)?.credential(account, change)
}
#[test]
fn model_credentials_reopen_without_falling_back_to_plaintext() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("keys");
    let store = Files::open(root.clone(), false).unwrap();
    store.credential("a", Some("sample")).unwrap();
    drop(store);
    let saved = Files::open(root.clone(), true).unwrap();
    assert_eq!(
        saved.credential("a", None).unwrap().as_deref(),
        Some("sample")
    );
    assert!(saved.credential("b", None).unwrap().is_none());
    fs::remove_file(root.join("workspace.key")).unwrap();
    assert!(Files::open(root.clone(), true).is_err());
    assert!(Files::open(root, false).is_err());
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};
    #[test]
    fn encrypted_credentials_are_isolated_and_survive_restart() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("keys");
        let open = |existing| Files::open(dir.clone(), existing).unwrap();
        let store = open(false);
        let model = "http://127.0.0.1:8123/v1/models";
        store.credential(model, Some("synthetic input")).unwrap();
        let path = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|x| x.path())
            .find(|p| p.extension().unwrap() == "enc")
            .unwrap();
        let bytes = fs::read(&path).unwrap();
        assert!(Vault::sealed(&bytes));
        assert!(!bytes.windows(15).any(|v| v == b"synthetic input"));
        assert_eq!(
            open(true).credential(model, None).unwrap().as_deref(),
            Some("synthetic input")
        );
        assert!(store.credential("another", None).unwrap().is_none());
        assert!(store.credential("second-endpoint", None).unwrap().is_none());
        store.credential("second-endpoint", Some("other")).unwrap();
        let second = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|x| x.path())
            .find(|p| p.extension().unwrap() == "enc" && *p != path)
            .unwrap();
        fs::copy(&path, second).unwrap();
        assert!(store.credential("second-endpoint", None).is_err());
        store.credential(model, Some("new")).unwrap();
        assert_eq!(
            open(true).credential(model, None).unwrap().as_deref(),
            Some("new")
        );
        store.credential(model, Some("")).unwrap();
        assert!(open(true).credential(model, None).unwrap().is_none());
    }
    #[test]
    fn missing_or_unsafe_keys_cannot_replace_the_workspace_key() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("keys");
        let path = dir.join("workspace.key");
        assert!(Files::open(dir.clone(), true).is_err());
        assert!(!dir.exists());
        let store = Files::open(dir.clone(), false).unwrap();
        store.credential("demo", Some("fixture")).unwrap();
        let key = fs::read(&path).unwrap();
        assert_eq!(key.len(), 32);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(Files::open(dir.clone(), true).is_err());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let other = tmp.path().join("copy");
        fs::rename(&path, &other).unwrap();
        assert!(Files::open(dir.clone(), false).is_err());
        assert!(!path.exists());
        symlink(&other, &path).unwrap();
        assert!(Files::open(dir.clone(), false).is_err());
        fs::remove_file(&path).unwrap();
        fs::hard_link(&other, &path).unwrap();
        assert!(Files::open(dir, true).is_err());
        assert_eq!(fs::read(&other).unwrap(), key);
    }
    #[test]
    fn migrated_key_opens_existing_profile_and_encrypted_recovery() {
        let tmp = tempfile::tempdir().unwrap();
        let old = Vault::from_key(&[43; 32]).unwrap();
        let dir = tmp.path().join("keys");
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        create_private(&dir.join("workspace.key"), &[43; 32]).unwrap();
        let store = Files::open(dir.clone(), true).unwrap();
        for purpose in [crate::vault::WORKSPACE, crate::vault::RECOVERY] {
            let bytes = old.encode(purpose, b"data".to_vec()).unwrap();
            assert_eq!(store.vault.decode(purpose, bytes).unwrap(), b"data");
        }
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(Files::open(dir, true).is_err());
    }
}
