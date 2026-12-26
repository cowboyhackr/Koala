//! One-time local import. Never run a scheduler or save a deserialized profile here.
use crate::{
    store::{self, Result},
    vault,
};
use std::{
    fs::{self, File},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::Path,
};

const OLD: &str = "Backbone GPUI";
const MARK: &str = ".imported-from-backbone";
const BUSY: &str = "Quit Backbone GPUI before opening this Koala workspace.";
const EXISTS: &str = "Koala data already exists. The import did not replace it.";
const INVALID: &str = "Cannot verify the local import. Check the workspace and key folders.";

fn owned_folder(path: &Path) -> Result<()> {
    let m = path.symlink_metadata().map_err(|_| INVALID)?;
    if !m.is_dir() || m.uid() != unsafe { libc::geteuid() } || m.mode() & 0o077 != 0 {
        return Err(INVALID.into());
    }
    Ok(())
}

fn hold(old: &Path) -> Result<File> {
    owned_folder(old)?;
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(old.join("session.lock"))
        .map_err(|_| INVALID)?;
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return Err(INVALID.into());
    }
    file.try_lock().map_err(|_| BUSY)?;
    Ok(file)
}

// Keep the old scheduler out for as long as the imported profile is open.
pub fn guard(root: &Path) -> Result<Option<File>> {
    let old = root.with_file_name(OLD);
    if root.join(MARK).try_exists().map_err(|_| INVALID)?
        && old.try_exists().map_err(|_| INVALID)?
    {
        return hold(&old).map(Some);
    }
    Ok(None)
}

fn digest(file: &Path) -> Result<Vec<u8>> {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    let mut f = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(file)
        .map_err(|_| INVALID)?;
    use std::io::Read;
    let mut buffer = zeroize::Zeroizing::new([0u8; 32768]);
    loop {
        let n = f.read(&mut buffer[..]).map_err(|_| INVALID)?;
        if n == 0 {
            break;
        }
        h.update(&buffer[..n]);
    }
    Ok(h.finalize().to_vec())
}

fn copy_tree(from: &Path, to: &Path, root: &Path, keys: bool) -> Result<()> {
    for item in fs::read_dir(from).map_err(|_| INVALID)? {
        let item = item.map_err(|_| INVALID)?;
        let src = item.path();
        let dst = to.join(item.file_name());
        let meta = src.symlink_metadata().map_err(|_| INVALID)?;
        if meta.uid() != unsafe { libc::geteuid() } {
            return Err(INVALID.into());
        }
        if keys && (!meta.is_file() || meta.nlink() != 1 || meta.mode() & 0o7777 != 0o600) {
            return Err(INVALID.into());
        }
        if meta.is_dir() {
            fs::create_dir(&dst).map_err(|_| INVALID)?;
            fs::set_permissions(&dst, fs::Permissions::from_mode(0o700)).map_err(|_| INVALID)?;
            copy_tree(&src, &dst, root, keys)?;
        } else if meta.is_file() {
            fs::copy(&src, &dst).map_err(|_| INVALID)?;
            if digest(&src)? != digest(&dst)? {
                return Err(INVALID.into());
            }
        } else if meta.is_symlink() && !keys {
            // The optional Python environment contains interpreter links.
            // Copy link text only. Never traverse a link during import.
            let target = fs::read_link(&src).map_err(|_| INVALID)?;
            let interpreter = src.parent() == Some(root.join("handwriting-v1/env/bin").as_path())
                && matches!(
                    item.file_name().to_str(),
                    Some("python" | "python3" | "python3.13")
                );
            if !interpreter {
                return Err(
                    "Move unsupported symbolic links out of the workspace before importing.".into(),
                );
            }
            std::os::unix::fs::symlink(target, &dst).map_err(|_| INVALID)?;
        } else {
            return Err(INVALID.into());
        }
    }
    Ok(())
}

pub fn import(dest: &Path) -> Result<String> {
    let base = dest.parent().ok_or(INVALID)?;
    let old = base.join(OLD);
    let old_keys = base.join("Backbone GPUI Keys");
    let keys = base.join(vault::KEY_DIR);
    let _guard = hold(&old)?;
    owned_folder(&old_keys)?;
    for path in [dest, &keys] {
        if !matches!(path.symlink_metadata(),Err(e) if e.kind()==std::io::ErrorKind::NotFound) {
            return Err(EXISTS.into());
        }
    }
    let stage = tempfile::Builder::new()
        .prefix(".koala-import-")
        .tempdir_in(base)
        .map_err(|_| INVALID)?;
    let data = stage.path().join("profile");
    let secrets = stage.path().join("keys");
    for (src, dst, private) in [(&old, &data, false), (&old_keys, &secrets, true)] {
        fs::create_dir(dst).map_err(|_| INVALID)?;
        fs::set_permissions(dst, fs::Permissions::from_mode(0o700)).map_err(|_| INVALID)?;
        copy_tree(src, dst, src, private)?;
    }
    let workspace = store::read_for_connection_check(&data, || vault::import_key(secrets.clone()))?;
    let summary = format!(
        "Verified {} agents, {} chats and runs, {} projects, {} connections, {} pages.",
        workspace.agents.len(),
        workspace.chats.len(),
        workspace.projects.len(),
        workspace.connections.len(),
        workspace.pages.len()
    );
    store::create_private(&data.join(MARK), b"1")?;
    // Same volume, exclusive renames. An existing key or profile always wins.
    publish(&secrets, &keys)?;
    if let Err(e) = publish(&data, dest) {
        let _ = publish(&keys, &secrets);
        return Err(e);
    }
    Ok(summary)
}

#[cfg(target_os = "macos")]
fn publish(from: &Path, to: &Path) -> Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let c = |p: &Path| CString::new(p.as_os_str().as_bytes()).map_err(|_| INVALID);
    let (a, b) = (c(from)?, c(to)?);
    // SAFETY: both C strings survive the call. RENAME_EXCL prevents replacement.
    if unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_EXCL) } != 0 {
        return Err(EXISTS.into());
    }
    Ok(())
}

#[cfg(not(any(test, feature = "snapshots")))]
pub fn offer(dest: &Path) -> bool {
    if dest.exists() || !dest.with_file_name(OLD).join("workspace.json").is_file() {
        return true;
    }
    unsafe extern "C" {
        fn koala_import_prompt(error: *const std::ffi::c_char) -> i32;
    }
    match unsafe { koala_import_prompt(std::ptr::null()) } {
        1 => match import(dest) {
            Ok(_) => true,
            Err(e) => {
                let message = std::ffi::CString::new(e).unwrap_or_default();
                unsafe {
                    koala_import_prompt(message.as_ptr());
                }
                false
            }
        },
        2 => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        store::{Agent, Store},
        vault::Vault,
    };
    #[test]
    fn import_checks_data_before_publishing_and_keeps_originals() {
        let base = tempfile::tempdir().unwrap();
        let old = base.path().join(OLD);
        let dest = base.path().join("Koala");
        let keys = base.path().join("Backbone GPUI Keys");
        for dir in [&old, &keys] {
            fs::create_dir(dir).unwrap();
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
        }
        let mut s = Store::default();
        s.agents.push(
            Agent {
                id: "test".into(),
                scheduled: true,
                instructions: "Count the samples".into(),
                ..Default::default()
            }
            .into(),
        );
        s.new_chat(String::new(), "test".into());
        let raw = Vault::from_key(&[7; 32])
            .unwrap()
            .encode(vault::WORKSPACE, serde_json::to_vec(&s).unwrap())
            .unwrap();
        store::create_private(&old.join("workspace.json"), &raw).unwrap();
        store::create_private(&keys.join("workspace.key"), &[8; 32]).unwrap();
        File::create(old.join("session.lock")).unwrap();
        assert!(import(&dest).is_err());
        assert!(!dest.exists() && !dest.with_file_name(vault::KEY_DIR).exists());
        fs::write(keys.join("workspace.key"), [7; 32]).unwrap();
        let busy = hold(&old).unwrap();
        assert!(import(&dest).is_err());
        drop(busy);
        import(&dest).unwrap();
        assert!(import(&dest).is_err());
        for dir in [&old, &dest] {
            assert_eq!(fs::read(dir.join("workspace.json")).unwrap(), raw);
        }
        let lock = guard(&dest).unwrap().unwrap();
        assert!(hold(&old).is_err());
        drop(lock);
        assert!(hold(&old).is_ok());
    }
}
