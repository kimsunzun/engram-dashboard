//! The release's built-in runtime bundle (ADR-0516): `<install>/runtime/`, an install resource the store copies from and
//! never runs in place.
//!
//! - Layout: [`BUNDLE_MANIFEST`] (written by the `runtime-bundle` builder), the pinned Node.js archive byte for byte, and
//!   per adapter `adapters/<plugin>/<adapter>-<12 hex>.tar.gz` — the build-time install folder without its ready marker,
//!   under one top folder `<12 hex>`.
//! - A tree is described by its file count (regular files and symbolic links), byte total (regular files) and
//!   [`tree_digest`]; all three leave out the install folder's own [`READY_MARKER`], and paths are relative to the
//!   install folder (`node/<version>/`, `adapters/<plugin>/<adapter>/<12 hex>/`), not to an archive's top folder.
//! - Tree digest: SHA-256 over the entries sorted by path (`/`-separated, byte order), each written as NUL-terminated fields
//!   — a folder `d`, path; a regular file `f`, path, size in decimal, its SHA-256 in hex, `x` or `-` for the executable
//!   bit; a symbolic link `l`, path, target text. No folder mode: `unpack` creates folders without the archived one.
//!
//! What the store checks on a copy and what only the builder and CI check: the store hashes the staged archive and
//! compares counts and bytes; the full digest is the builder's self-check (decision 7).
// ADR-0516

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::cancel::Cancel;
use super::layout::{LockHash, READY_MARKER};
use super::lock::{
    check_key, check_relative_path, is_plain_version, parse_sha256, shown, toml_error, LockError,
};
use super::snapshot::RuntimeKey;
use super::store::hex;

/// The manifest's file name inside the bundle folder.
pub const BUNDLE_MANIFEST: &str = "bundle.toml";

/// The largest manifest read; the builder writes about 1 KB.
const MAX_MANIFEST_BYTES: u64 = 64 * 1024;

/// What the store copies through: a chunk of the archive per read.
const CHUNK: usize = 64 * 1024;

/// A bundle file that is not there. `what` is ours or passed through [`shown`].
pub fn missing(what: &str) -> String {
    format!("the built-in runtime is missing from this install ({what}) — reinstall Engram")
}

/// A bundle file that is there but unreadable or not what the manifest says.
pub fn damaged(what: &str) -> String {
    format!("the built-in runtime is damaged in this install ({what}) — reinstall Engram")
}

/// A manifest entry built for other pins than this run's.
pub fn mismatched(what: &str) -> String {
    format!("the built-in runtime does not match this install ({what}) — reinstall Engram")
}

/// [`BUNDLE_MANIFEST`], checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundleManifest {
    /// The platform key the bundle was built for (the platform crate's `os::runtime_platform_key`).
    pub platform: String,
    pub node: BundledNode,
    pub adapters: Vec<BundledAdapter>,
}

/// The pinned Node.js archive; its SHA-256 is the host lock's, so it is not repeated here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundledNode {
    pub version: String,
    /// A plain file name in the bundle folder.
    pub file: String,
    /// Of the unpacked tree.
    pub tree: TreeSummary,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundledAdapter {
    pub plugin: String,
    pub adapter: String,
    /// [`LockHash::hex`] of the `package-lock.json` it was installed from.
    pub lock_hash: String,
    pub omit_optional: bool,
    /// [`super::lock::NpmHost::id`] of the build host.
    pub npm_host: String,
    pub node_version: String,
    pub npm_version: String,
    /// Relative to the bundle folder, `/`-separated.
    pub archive: String,
    pub sha256: [u8; 32],
    pub tree: TreeSummary,
}

/// A tree's count, bytes and digest, the module header's rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeSummary {
    pub count: TreeCount,
    pub digest: [u8; 32],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeCount {
    /// Regular files and symbolic links.
    pub files: u64,
    /// The regular files' sizes added up.
    pub bytes: u64,
}

impl TreeCount {
    pub fn of(entries: &[TreeEntry]) -> TreeCount {
        let mut count = TreeCount { files: 0, bytes: 0 };
        for entry in entries {
            match &entry.kind {
                TreeEntryKind::Folder => {}
                TreeEntryKind::File { size, .. } => {
                    count.files += 1;
                    count.bytes += size;
                }
                TreeEntryKind::Link { .. } => count.files += 1,
            }
        }
        count
    }
}

/// Why a manifest was refused. No variant repeats a value from the file.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ManifestError {
    #[error("{0}")]
    Lock(#[from] LockError),
    #[error("{field}: {why}")]
    Field { field: String, why: &'static str },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ManifestFile {
    platform: String,
    node: NodeFile,
    #[serde(default)]
    adapters: Vec<AdapterFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NodeFile {
    version: String,
    file: String,
    files: u64,
    bytes: u64,
    tree_digest: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AdapterFile {
    plugin: String,
    adapter: String,
    lock_hash: String,
    omit_optional: bool,
    npm_host: String,
    node_version: String,
    npm_version: String,
    archive: String,
    sha256: String,
    files: u64,
    bytes: u64,
    tree_digest: String,
}

fn field_error(field: String, why: &'static str) -> ManifestError {
    ManifestError::Field { field, why }
}

fn sha256_field(field: String, text: &str) -> Result<[u8; 32], ManifestError> {
    parse_sha256(text).ok_or_else(|| field_error(field, "not 64 hex digits"))
}

fn version_field(field: String, text: &str) -> Result<(), ManifestError> {
    if is_plain_version(text) {
        Ok(())
    } else {
        Err(field_error(field, "not a plain SemVer version"))
    }
}

impl BundleManifest {
    pub fn parse(text: &str) -> Result<BundleManifest, ManifestError> {
        let raw: ManifestFile = toml::from_str(text).map_err(|e| toml_error(text, &e))?;
        check_key("platform key", &raw.platform)?;
        version_field("node.version".into(), &raw.node.version)?;
        check_relative_path("node.file", &raw.node.file)?;
        if raw.node.file.contains('/') {
            return Err(field_error("node.file".into(), "is not a plain file name"));
        }
        let node = BundledNode {
            tree: TreeSummary {
                count: TreeCount {
                    files: raw.node.files,
                    bytes: raw.node.bytes,
                },
                digest: sha256_field("node.tree_digest".into(), &raw.node.tree_digest)?,
            },
            version: raw.node.version,
            file: raw.node.file,
        };
        let mut adapters: Vec<BundledAdapter> = Vec::new();
        for (i, a) in raw.adapters.into_iter().enumerate() {
            let field = |name: &str| format!("adapters[{i}].{name}");
            check_key("plugin id", &a.plugin)?;
            check_key("adapter key", &a.adapter)?;
            check_key("npm host", &a.npm_host)?;
            version_field(field("node_version"), &a.node_version)?;
            version_field(field("npm_version"), &a.npm_version)?;
            check_relative_path(&field("archive"), &a.archive)?;
            if !a.archive.ends_with(".tar.gz") {
                return Err(field_error(field("archive"), "is not a .tar.gz"));
            }
            if adapters
                .iter()
                .any(|b| b.plugin == a.plugin && b.adapter == a.adapter)
            {
                return Err(field_error(field("adapter"), "appears twice"));
            }
            adapters.push(BundledAdapter {
                lock_hash: hex(&sha256_field(field("lock_hash"), &a.lock_hash)?),
                sha256: sha256_field(field("sha256"), &a.sha256)?,
                tree: TreeSummary {
                    count: TreeCount {
                        files: a.files,
                        bytes: a.bytes,
                    },
                    digest: sha256_field(field("tree_digest"), &a.tree_digest)?,
                },
                plugin: a.plugin,
                adapter: a.adapter,
                omit_optional: a.omit_optional,
                npm_host: a.npm_host,
                node_version: a.node_version,
                npm_version: a.npm_version,
                archive: a.archive,
            });
        }
        Ok(BundleManifest {
            platform: raw.platform,
            node,
            adapters,
        })
    }

    /// Reads `<bundle>/bundle.toml`; `Err` = the failure reason ([`missing`] or [`damaged`]).
    pub fn read(bundle: &Path) -> Result<BundleManifest, String> {
        let path = bundle.join(BUNDLE_MANIFEST);
        let unreadable = |e: io::Error| match e.kind() {
            io::ErrorKind::NotFound => missing(BUNDLE_MANIFEST),
            kind => damaged(&format!("{BUNDLE_MANIFEST}: {kind}")),
        };
        if !is_regular_file(&path).map_err(unreadable)? {
            return Err(damaged(&format!("{BUNDLE_MANIFEST}: not a regular file")));
        }
        let text = File::open(&path)
            .and_then(|file| engram_dashboard_base::file::read_capped(file, MAX_MANIFEST_BYTES))
            .map_err(unreadable)?;
        BundleManifest::parse(&text).map_err(|e| damaged(&format!("{BUNDLE_MANIFEST}: {e}")))
    }

    /// The manifest as the builder writes it; [`BundleManifest::parse`] reads it back unchanged.
    pub fn to_toml(&self) -> String {
        let mut out = String::from(
            "# Written by runtime-bundle (ADR-0516); the agent crate's runtime::bundle parser is canonical.\n",
        );
        out += &format!("platform = {}\n\n[node]\n", toml_string(&self.platform));
        out += &format!("version = {}\n", toml_string(&self.node.version));
        out += &format!("file = {}\n", toml_string(&self.node.file));
        out += &tree_lines(&self.node.tree);
        for a in &self.adapters {
            out += "\n[[adapters]]\n";
            out += &format!("plugin = {}\n", toml_string(&a.plugin));
            out += &format!("adapter = {}\n", toml_string(&a.adapter));
            out += &format!("lock_hash = {}\n", toml_string(&a.lock_hash));
            out += &format!("omit_optional = {}\n", a.omit_optional);
            out += &format!("npm_host = {}\n", toml_string(&a.npm_host));
            out += &format!("node_version = {}\n", toml_string(&a.node_version));
            out += &format!("npm_version = {}\n", toml_string(&a.npm_version));
            out += &format!("archive = {}\n", toml_string(&a.archive));
            out += &format!("sha256 = \"{}\"\n", hex(&a.sha256));
            out += &tree_lines(&a.tree);
        }
        out
    }

    /// Why the Node entry is not the archive this host lock pins for this host; `None` = it is.
    pub fn node_mismatch(&self, platform: &str, version: &str, file: &str) -> Option<&'static str> {
        if self.platform != platform {
            Some("platform key")
        } else if self.node.version != version {
            Some("Node version")
        } else if self.node.file != file {
            Some("Node archive name")
        } else {
            None
        }
    }

    pub fn adapter(&self, key: &RuntimeKey) -> Option<&BundledAdapter> {
        self.adapters
            .iter()
            .find(|a| a.plugin == key.plugin() && a.adapter == key.adapter())
    }
}

impl BundledAdapter {
    /// Why this entry is not the install this run wants (`AdapterWant::ready_in`'s pins, the Node version and the
    /// platform key); `None` = it is.
    pub fn mismatch(
        &self,
        manifest: &BundleManifest,
        platform: &str,
        lock_hash: &LockHash,
        omit_optional: bool,
        npm_host: &str,
        node_version: &str,
    ) -> Option<&'static str> {
        if self.lock_hash != lock_hash.hex() {
            Some("lock hash")
        } else if self.omit_optional != omit_optional {
            Some("omit_optional")
        } else if self.npm_host != npm_host {
            Some("npm host")
        } else if self.node_version != node_version {
            Some("Node version")
        } else if manifest.platform != platform {
            Some("platform key")
        } else {
            None
        }
    }
}

fn tree_lines(tree: &TreeSummary) -> String {
    format!(
        "files = {}\nbytes = {}\ntree_digest = \"{}\"\n",
        tree.count.files,
        tree.count.bytes,
        hex(&tree.digest)
    )
}

/// A TOML basic string.
fn toml_string(value: &str) -> String {
    let mut out = String::from("\"");
    for c in value.chars() {
        match c {
            '"' => out += "\\\"",
            '\\' => out += "\\\\",
            c if c.is_control() => out += &format!("\\u{:04X}", c as u32),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `rel` (`/`-separated, checked by the manifest parse) under `bundle`.
pub fn bundle_path(bundle: &Path, rel: &str) -> PathBuf {
    rel.split('/')
        .fold(bundle.to_owned(), |dir, segment| dir.join(segment))
}

/// One entry of a tree, by its path relative to the tree's folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeEntry {
    /// `/`-separated.
    pub path: String,
    pub kind: TreeEntryKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeEntryKind {
    Folder,
    File { size: u64, executable: bool },
    Link { target: String },
}

#[derive(Debug, thiserror::Error)]
pub enum TreeError {
    /// `path` through [`shown`].
    #[error("{path:?}: {why}")]
    Entry { path: String, why: &'static str },
    #[error("{what}: {kind}")]
    Io {
        what: &'static str,
        kind: io::ErrorKind,
    },
    #[error("cancelled")]
    Cancelled,
}

fn go_on(cancel: &Cancel) -> Result<(), TreeError> {
    if cancel.is_cancelled() {
        Err(TreeError::Cancelled)
    } else {
        Ok(())
    }
}

fn tree_io(what: &'static str) -> impl Fn(io::Error) -> TreeError {
    move |e| TreeError::Io {
        what,
        kind: e.kind(),
    }
}

/// Every entry under `dir`, sorted by path, links not followed, `dir`'s own [`READY_MARKER`] left out. A name that is
/// not UTF-8 or an entry that is neither a folder, a regular file nor a symbolic link is an error.
pub fn tree_entries(dir: &Path, cancel: &Cancel) -> Result<Vec<TreeEntry>, TreeError> {
    let mut entries = Vec::new();
    collect(dir, "", cancel, &mut entries)?;
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(entries)
}

fn collect(
    dir: &Path,
    prefix: &str,
    cancel: &Cancel,
    out: &mut Vec<TreeEntry>,
) -> Result<(), TreeError> {
    for entry in fs::read_dir(dir).map_err(tree_io("list a folder"))? {
        go_on(cancel)?;
        let entry = entry.map_err(tree_io("list a folder"))?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            return Err(TreeError::Entry {
                path: "(not shown)".into(),
                why: "has a name that is not UTF-8",
            });
        };
        if prefix.is_empty() && name == READY_MARKER {
            continue;
        }
        let path = if prefix.is_empty() {
            name.to_owned()
        } else {
            format!("{prefix}/{name}")
        };
        // Not followed: on every OS `DirEntry::metadata` describes a link itself.
        let meta = entry.metadata().map_err(tree_io("inspect an entry"))?;
        let kind = meta.file_type();
        if kind.is_symlink() {
            let target = fs::read_link(entry.path()).map_err(tree_io("read a link"))?;
            let Some(target) = target.to_str() else {
                return Err(TreeError::Entry {
                    path: shown(&path),
                    why: "is a link whose target is not UTF-8",
                });
            };
            out.push(TreeEntry {
                path,
                kind: TreeEntryKind::Link {
                    target: target.to_owned(),
                },
            });
        } else if kind.is_dir() {
            collect(&entry.path(), &path, cancel, out)?;
            out.push(TreeEntry {
                path,
                kind: TreeEntryKind::Folder,
            });
        } else if kind.is_file() {
            out.push(TreeEntry {
                path,
                kind: TreeEntryKind::File {
                    size: meta.len(),
                    executable: engram_dashboard_platform::fs::is_executable(&meta),
                },
            });
        } else {
            return Err(TreeError::Entry {
                path: shown(&path),
                why: "is neither a folder, a regular file nor a symbolic link",
            });
        }
    }
    Ok(())
}

/// The count of `dir`'s tree — what the store compares after an unpack.
pub fn tree_count(dir: &Path, cancel: &Cancel) -> Result<TreeCount, TreeError> {
    Ok(TreeCount::of(&tree_entries(dir, cancel)?))
}

/// The count and digest of `dir`'s tree, the module header's rule.
pub fn tree_summary(dir: &Path, cancel: &Cancel) -> Result<TreeSummary, TreeError> {
    let entries = tree_entries(dir, cancel)?;
    let mut hasher = Sha256::new();
    for entry in &entries {
        go_on(cancel)?;
        let mut field = |bytes: &[u8]| {
            hasher.update(bytes);
            hasher.update([0u8]);
        };
        match &entry.kind {
            TreeEntryKind::Folder => {
                field(b"d");
                field(entry.path.as_bytes());
            }
            TreeEntryKind::File { size, executable } => {
                let sha = file_sha256(&bundle_path(dir, &entry.path), cancel)?;
                field(b"f");
                field(entry.path.as_bytes());
                field(size.to_string().as_bytes());
                field(hex(&sha).as_bytes());
                field(if *executable { b"x" } else { b"-" });
            }
            TreeEntryKind::Link { target } => {
                field(b"l");
                field(entry.path.as_bytes());
                field(target.as_bytes());
            }
        }
    }
    Ok(TreeSummary {
        count: TreeCount::of(&entries),
        digest: hasher.finalize().into(),
    })
}

/// The SHA-256 of the file at `path`, read in chunks with the cancel checked before each.
pub fn file_sha256(path: &Path, cancel: &Cancel) -> Result<[u8; 32], TreeError> {
    let mut file = File::open(path).map_err(tree_io("open a file"))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    loop {
        go_on(cancel)?;
        let n = file.read(&mut buf).map_err(tree_io("read a file"))?;
        if n == 0 {
            return Ok(hasher.finalize().into());
        }
        hasher.update(&buf[..n]);
    }
}

#[derive(Debug, thiserror::Error)]
pub enum StageError {
    /// The bundled archive is not there.
    #[error("not found")]
    Missing,
    /// The bundled archive's path is a folder, a link or a special file.
    #[error("not a regular file")]
    NotAFile,
    /// The bundled archive could not be opened or read.
    #[error("not readable: {0}")]
    Unreadable(io::ErrorKind),
    /// The staged copy could not be created or written.
    #[error("{what}: {kind}")]
    Local {
        what: &'static str,
        kind: io::ErrorKind,
    },
    #[error("cancelled")]
    Cancelled,
}

/// Copies `source` into `dest` (created new) and returns the SHA-256 of the bytes written, hashed in the same read: the
/// caller compares it and then reads only `dest`, so what it checked is what it unpacks. The cancel is checked before each
/// chunk and at the end; `each_chunk` runs after each chunk is written.
pub fn stage_archive(
    source: &Path,
    dest: &Path,
    cancel: &Cancel,
    each_chunk: &mut dyn FnMut(),
) -> Result<[u8; 32], StageError> {
    let local = |what: &'static str| {
        move |e: io::Error| StageError::Local {
            what,
            kind: e.kind(),
        }
    };
    let stop = |cancel: &Cancel| {
        if cancel.is_cancelled() {
            Err(StageError::Cancelled)
        } else {
            Ok(())
        }
    };
    stop(cancel)?;
    let unreadable = |e: io::Error| match e.kind() {
        io::ErrorKind::NotFound => StageError::Missing,
        kind => StageError::Unreadable(kind),
    };
    if !is_regular_file(source).map_err(unreadable)? {
        return Err(StageError::NotAFile);
    }
    let mut input = File::open(source).map_err(unreadable)?;
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dest)
        .map_err(local("create the staged copy"))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    loop {
        stop(cancel)?;
        let n = input
            .read(&mut buf)
            .map_err(|e| StageError::Unreadable(e.kind()))?;
        if n == 0 {
            break;
        }
        output
            .write_all(&buf[..n])
            .map_err(local("write the staged copy"))?;
        hasher.update(&buf[..n]);
        each_chunk();
    }
    stop(cancel)?;
    Ok(hasher.finalize().into())
}

/// Whether `path` itself (a link not followed) is a regular file — checked before an open, which on a FIFO or device would
/// block the worker past every cancel check. A swap between this check and the open is outside the caller's part: only an
/// install's own files are read here.
// ADR-0516
fn is_regular_file(path: &Path) -> io::Result<bool> {
    fs::symlink_metadata(path).map(|meta| meta.file_type().is_file())
}
