//! Where the runtime store keeps things under `<data>/runtime/` (ADR-0469), and the marker that makes a folder ready.
//!
//! - `node/<version>/` — the unpacked Node.js archive.
//! - `adapters/<plugin id>/<adapter key>/<12 hex>/` — an adapter install, named after the SHA-256 of its
//!   `package-lock.json` bytes: a changed lock is a new folder, so an old install is never taken for the new one. Under
//!   its own `adapters/` folder because a plugin id may be `node` (or any other name the root also uses).
//! - `.tmp/` — staging, and where a folder is moved before it is deleted.
//!
//! A final folder counts as ready only with a matching [`READY_MARKER`] inside; this module names paths and does no I/O.
// ADR-0469

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::snapshot::RuntimeKey;

/// The ready marker's file name inside a final folder.
pub const READY_MARKER: &str = ".engram-ready.json";

/// The store's folders under one root (`<data>/runtime` or an override copy).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreLayout {
    root: PathBuf,
}

impl StoreLayout {
    pub fn new(root: impl Into<PathBuf>) -> StoreLayout {
        StoreLayout { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `version` = a host lock's checked version (`lock::HostLock::version`).
    pub fn node_dir(&self, version: &str) -> PathBuf {
        self.root.join("node").join(version)
    }

    /// Both parts of `key` are folder names `RuntimeKey::new` checked.
    pub fn adapter_dir(&self, key: &RuntimeKey, lock: &LockHash) -> PathBuf {
        // ADR-0469: never directly under the root — a plugin id `node` would land in the Node folder.
        self.root
            .join("adapters")
            .join(key.plugin())
            .join(key.adapter())
            .join(lock.folder_name())
    }

    pub fn tmp_dir(&self) -> PathBuf {
        self.root.join(".tmp")
    }

    pub fn ready_marker(dir: &Path) -> PathBuf {
        dir.join(READY_MARKER)
    }
}

/// The SHA-256 of an adapter's `package-lock.json` bytes as staged — the bytes npm installs from, not a re-encoding.
// ADR-0469: the hash is over the committed bytes; `.gitattributes` keeps git from rewriting their line ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LockHash([u8; 32]);

impl LockHash {
    pub fn of(lock_bytes: &[u8]) -> LockHash {
        LockHash(Sha256::digest(lock_bytes).into())
    }

    /// All 64 hex digits, lowercase — what the ready marker records.
    pub fn hex(&self) -> String {
        self.0.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// The first 12 hex digits — the install folder's name.
    pub fn folder_name(&self) -> String {
        let mut hex = self.hex();
        hex.truncate(12);
        hex
    }
}

/// The content of [`READY_MARKER`], written last into a finished folder. A folder whose marker is missing, unreadable or names
/// other pins is not ready.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReadyMarker {
    Node {
        node_version: String,
        npm_version: String,
        /// The platform key and the archive SHA-256 (hex) it was unpacked from: a Node copied from another OS, arch or pin
        /// does not match.
        artifact_key: String,
        archive_sha256: String,
        written_at_ms: u64,
    },
    Adapter {
        node_version: String,
        npm_version: String,
        /// [`LockHash::hex`] of the lock it was installed from.
        lock_hash: String,
        omit_optional: bool,
        /// [`super::lock::NpmHost::id`] of the host it was installed on: npm writes OS-specific files (the optional platform
        /// packages, the `.bin` shims), so an install copied from another OS or arch does not match.
        platform: String,
        written_at_ms: u64,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_install_folder_is_the_first_12_hex_digits_of_the_lock_sha256() {
        // SHA-256("abc") = ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad (FIPS 180-2 example).
        let hash = LockHash::of(b"abc");
        assert_eq!(
            hash.hex(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(hash.folder_name(), "ba7816bf8f01");
        assert_ne!(
            LockHash::of(b"abc\r\n").folder_name(),
            LockHash::of(b"abc\n").folder_name()
        );
    }

    #[test]
    fn layout_places_node_adapters_and_staging_under_the_root() {
        let layout = StoreLayout::new("/data/runtime");
        let root = Path::new("/data/runtime");
        assert_eq!(
            layout.node_dir("24.23.0"),
            root.join("node").join("24.23.0")
        );
        let key = RuntimeKey::new("p", "a").unwrap();
        assert_eq!(
            layout.adapter_dir(&key, &LockHash::of(b"abc")),
            root.join("adapters")
                .join("p")
                .join("a")
                .join("ba7816bf8f01")
        );
        assert_eq!(layout.tmp_dir(), root.join(".tmp"));
        assert_eq!(
            StoreLayout::ready_marker(&root.join("x")),
            root.join("x").join(".engram-ready.json")
        );
    }

    #[test]
    fn a_plugin_named_node_does_not_land_inside_the_node_folder() {
        let layout = StoreLayout::new("/data/runtime");
        let key = RuntimeKey::new("node", "a").unwrap();
        let adapter = layout.adapter_dir(&key, &LockHash::of(b"abc"));
        assert!(
            !adapter.starts_with(layout.root().join("node")),
            "{adapter:?}"
        );
        assert!(!adapter.starts_with(layout.node_dir("a")), "{adapter:?}");
    }

    #[test]
    fn the_ready_marker_names_its_kind() {
        let marker = ReadyMarker::Adapter {
            node_version: "24.23.0".into(),
            npm_version: "11.21.3".into(),
            lock_hash: LockHash::of(b"abc").hex(),
            omit_optional: true,
            platform: "win32-x64".into(),
            written_at_ms: 1,
        };
        let text = serde_json::to_string(&marker).unwrap();
        assert!(text.contains("\"kind\":\"adapter\""), "{text}");
        assert_eq!(serde_json::from_str::<ReadyMarker>(&text).unwrap(), marker);
    }
}
