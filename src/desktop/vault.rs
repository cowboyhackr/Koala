//! The desktop loads its workspace key from an owner-only local file.
#[cfg(all(unix, any(test, all(target_os = "macos", not(feature = "snapshots")))))]
mod files;
#[cfg(all(target_os = "macos", not(any(test, feature = "snapshots"))))]
pub(crate) use files::model_key;
#[cfg(all(target_os = "macos", any(test, not(feature = "snapshots"))))]
pub(super) fn import_key(path: std::path::PathBuf) -> Result<Vault> {
    files::import_key(path)
}
pub const KEY_DIR: &str = "Koala Keys";
pub fn private_folder(name: &std::ffi::OsStr) -> bool {
    [KEY_DIR, "Backbone GPUI Keys", ".backbone", ".koala"]
        .iter()
        .any(|n| name.eq_ignore_ascii_case(std::ffi::OsStr::new(n)))
        || name
            .to_string_lossy()
            .to_ascii_lowercase()
            .starts_with("koala-backup-")
}
use crate::store::Result;
use ring::{
    aead::{self, Aad, LessSafeKey, Nonce},
    rand::{SecureRandom, SystemRandom},
};
use std::sync::Arc;

const MAGIC: &[u8] = b"Backbone GPUI\0workspace\0v1\0";
const UNAVAILABLE: &str = "Cannot unlock the saved workspace. Check workspace.key in the Koala Keys folder. The original file is unchanged.";
pub const WORKSPACE: &[u8] = b"com.backbone.gpui/workspace/v1";
pub const RECOVERY: &[u8] = b"com.backbone.gpui/recovery/v1";

#[derive(Clone, Default)]
pub struct Vault(Option<Arc<LessSafeKey>>);

impl Vault {
    #[cfg(any(test, all(target_os = "macos", not(feature = "snapshots"))))]
    pub(super) fn from_key(key: &[u8]) -> Result<Self> {
        let key = aead::UnboundKey::new(&aead::AES_256_GCM, key).map_err(|_| UNAVAILABLE)?;
        Ok(Self(Some(Arc::new(LessSafeKey::new(key)))))
    }
    pub fn protected(&self) -> bool {
        self.0.is_some()
    }
    pub fn sealed(data: &[u8]) -> bool {
        data.starts_with(MAGIC)
    }
    pub fn encode(&self, purpose: &[u8], mut bytes: Vec<u8>) -> Result<Vec<u8>> {
        let Some(key) = &self.0 else {
            return Ok(bytes);
        };
        let mut nonce = [0u8; aead::NONCE_LEN];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| "Could not generate a workspace nonce.")?;
        key.seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(purpose),
            &mut bytes,
        )
        .map_err(|_| "Could not encrypt the workspace.")?;
        let mut out = Vec::with_capacity(MAGIC.len() + nonce.len() + bytes.len());
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&bytes);
        Ok(out)
    }
    pub fn decode(&self, purpose: &[u8], mut bytes: Vec<u8>) -> Result<Vec<u8>> {
        let Some(key) = &self.0 else {
            return if Self::sealed(&bytes) {
                Err(UNAVAILABLE.into())
            } else {
                Ok(bytes)
            };
        };
        if !Self::sealed(&bytes) {
            return Err(UNAVAILABLE.into());
        }
        let body = &mut bytes[MAGIC.len()..];
        let (nonce, data) = body
            .split_at_mut_checked(aead::NONCE_LEN)
            .ok_or(UNAVAILABLE)?;
        let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| UNAVAILABLE)?;
        let len = key
            .open_in_place(nonce, Aad::from(purpose), data)
            .map_err(|_| UNAVAILABLE)?
            .len();
        let start = MAGIC.len() + aead::NONCE_LEN;
        bytes.copy_within(start..start + len, 0);
        bytes.truncate(len);
        Ok(bytes)
    }
}

#[cfg(all(target_os = "macos", not(any(test, feature = "snapshots"))))]
pub fn platform(existing: bool) -> Result<Vault> {
    files::load(existing)
}

#[cfg(any(not(target_os = "macos"), test, feature = "snapshots"))]
pub fn platform(existing: bool) -> Result<Vault> {
    if existing {
        Err(UNAVAILABLE.into())
    } else {
        Ok(Vault::default())
    }
}

pub fn recover(source: &std::path::Path, target: &std::path::Path) -> Result<()> {
    if !source.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
        return Err("Select a regular workspace recovery file.".into());
    }
    let bytes = std::fs::read(source).map_err(|e| e.to_string())?;
    if !Vault::sealed(&bytes) {
        return Err("Select an encrypted Koala recovery file.".into());
    }
    platform(true)?.restore(bytes, target)
}

impl Vault {
    fn restore(&self, bytes: Vec<u8>, target: &std::path::Path) -> Result<()> {
        let data = self.decode(RECOVERY, bytes)?;
        serde_json::from_slice::<crate::store::Store>(&data)
            .map_err(|_| "Invalid workspace recovery file.")?;
        let protected = self.encode(WORKSPACE, data.clone())?;
        if self.decode(WORKSPACE, protected.clone())? != data {
            return Err("Could not verify the recovered workspace.".into());
        }
        crate::store::create_private(target, &protected)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Agent, Message, Profile, Store};
    use std::fs;

    #[test]
    fn encrypted_workspaces_round_trip_with_a_supplied_key() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_path_buf();
        let path = root.join("workspace.json");
        let mut store = Store::default();
        store.agents.push(
            Agent {
                id: "demo".into(),
                instructions: "Saved instructions".into(),
                ..Default::default()
            }
            .into(),
        );
        store.new_chat(String::new(), "demo".into());
        store.chats[0]
            .messages
            .push(Message::new("assistant", "A private run".into()));
        let plain = serde_json::to_vec(&store).unwrap();
        fs::write(&path, &plain).unwrap();
        let open = |existing| {
            Profile::open_with(root.clone(), |found| {
                assert_eq!(found, existing);
                Vault::from_key(&[7; 32])
            })
        };
        assert!(Profile::open_with(root.clone(), |_| Err("Access denied".into())).is_err());
        assert_eq!(fs::read(&path).unwrap(), plain);
        let (writer, mut data) = open(false).unwrap();
        let first = fs::read(&path).unwrap();
        let copy = root.join("recovered");
        let recovery = writer.vault.encode(RECOVERY, plain.clone()).unwrap();
        assert!(writer.vault.restore(first.clone(), &copy).is_err());
        assert!(!copy.exists());
        writer.vault.restore(recovery.clone(), &copy).unwrap();
        assert_eq!(
            writer
                .vault
                .decode(WORKSPACE, fs::read(&copy).unwrap())
                .unwrap(),
            plain
        );
        assert!(writer.vault.restore(recovery, &copy).is_err());
        assert!(Vault::sealed(&first));
        assert!(!String::from_utf8_lossy(&first).contains("A private run"));
        assert_eq!(
            writer.vault.decode(WORKSPACE, first.clone()).unwrap(),
            plain
        );
        assert!(writer.vault.decode(RECOVERY, first.clone()).is_err());
        assert!(
            writer
                .vault
                .decode(WORKSPACE, first[..MAGIC.len() + 4].to_vec())
                .is_err()
        );
        writer.save(&data).unwrap();
        assert_ne!(fs::read(&path).unwrap(), first);
        data.new_chat(String::new(), String::new());
        data.chats[0].draft = "Additional draft".into();
        writer.save(&data).unwrap();
        drop(writer);
        assert!(
            root.join("code")
                .join(&data.current)
                .join(".backbone/chat.json")
                .exists()
        );
        let saved = fs::read(&path).unwrap();
        assert!(Profile::open_with(root.clone(), |_| Vault::from_key(&[8; 32])).is_err());
        assert!(Profile::open(root.clone()).is_err());
        assert_eq!(fs::read(&path).unwrap(), saved);
        let (writer, restored) = open(true).unwrap();
        assert_eq!(restored.chats[0].draft, "Additional draft");
        assert_eq!(restored.chats[1].messages[0].content, "A private run");
        assert_eq!(
            restored.agents[0].settings.instructions,
            "Saved instructions"
        );
        drop(writer);
        let mut damaged = saved;
        *damaged.last_mut().unwrap() ^= 1;
        fs::write(&path, &damaged).unwrap();
        assert!(open(true).is_err());
        assert_eq!(fs::read(&path).unwrap(), damaged);
        fs::write(&path, b"{").unwrap();
        assert!(open(false).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"{");
    }
}
