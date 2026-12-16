//! The runtime lock files and the npm manifests they name, checked before anything is fetched (ADR-0469).
//!
//! - The host lock (`<install>/runtime.lock.toml`) pins the Node.js version, its download base and, per platform key, the
//!   archive, its SHA-256 and the `node` / `npm_cli` paths inside it.
//! - A plugin lock (`<plugin>/runtime.lock.toml`) names its npm registry and its adapters, each with the folder holding
//!   its `package.json` + `package-lock.json`.
//! - [`validate_npm_pair`] checks those two files together — the first of the four layers that keep npm offline: only
//!   registry tarballs with a sha512 pass, and [`NpmLock::fetch_set`] lists the ones the store downloads itself.
//!
//! Pure: callers hand in the text or bytes (the npm files through [`read_npm_file`], the only reader here).
//!
//! What an error text may repeat from a lock, so that a URL with a credential never reaches a log or the status snapshot:
//! - a TOML error: a position and a fixed phrase, nothing from the text;
//! - a lock-file error: the field name, with a platform or adapter key in it only after that key passed `check_key`;
//! - an npm refusal: an entry path, a dependency name or a JSON key through `shown` — never a value holding `:` (so
//!   never a URL), and at most 64 characters of `A-Z a-z 0-9 - _ . @ / ~` plus `…` when cut. A short opaque word
//!   without `:` (a bare token pasted as a key) can still appear; this is not full redaction.
// ADR-0469

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use base64::Engine as _;
use engram_dashboard_platform::fs::is_reserved_device_name;
use serde::Deserialize;
use serde_json::{Map, Value};
use url::{Host, Url};

use super::snapshot::EntryState;

/// The largest `package.json` or `package-lock.json` the store reads (the built-in adapters' locks measure 55 KB and 15 KB).
pub const MAX_NPM_FILE_BYTES: u64 = 4 * 1024 * 1024;

/// The registry a plugin lock names when it names none.
pub const DEFAULT_REGISTRY: &str = "https://registry.npmjs.org/";

/// Whether `http` on a loopback IP passes the URL check — the tests' local servers; production builds take `https` only.
// ADR-0469
const LOOPBACK_HTTP: bool = cfg!(feature = "test-support");

/// Why a lock file was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LockError {
    /// Not TOML, or an unknown, missing or mistyped key (both locks deny unknown keys): a position and a fixed phrase.
    #[error("{0}")]
    Parse(String),
    #[error("{field}: {why}")]
    Url { field: String, why: &'static str },
    #[error("{field}: not 64 hex digits")]
    Hash { field: String },
    #[error("{field}: {why}")]
    Path { field: String, why: &'static str },
    #[error("a {what} is not 1-64 characters of a-z, 0-9, '-' and '_' starting with a letter or digit, or names a Windows device")]
    Key { what: &'static str },
    #[error("node.version is not <major>.<minor>.<patch>")]
    Version,
}

/// The host lock, checked. `Debug` shows the base URL's origin only — its path may hold a mirror's token.
#[derive(Clone, PartialEq, Eq)]
pub struct HostLock {
    /// `<major>.<minor>.<patch>` — also a folder name in the store.
    pub version: String,
    /// Ends in `/`; the archives are under `<base_url>v<version>/`.
    pub base_url: Url,
    /// By platform key (the platform crate's `os::runtime_platform_key`).
    pub artifacts: BTreeMap<String, NodeArtifact>,
}

/// One platform's Node.js archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeArtifact {
    /// A plain file name.
    pub file: String,
    pub sha256: [u8; 32],
    /// Relative paths inside the archive's single top folder, `/`-separated, never leaving it.
    pub node: String,
    pub npm_cli: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HostLockFile {
    node: NodeSection,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NodeSection {
    version: String,
    base_url: String,
    artifacts: BTreeMap<String, ArtifactSection>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ArtifactSection {
    file: String,
    sha256: String,
    node: String,
    npm_cli: String,
}

impl HostLock {
    pub fn parse(text: &str) -> Result<HostLock, LockError> {
        parse_host_lock(text, LOOPBACK_HTTP)
    }

    /// This host's archive, or the `Unavailable` state naming the host when the platform crate has no key for it
    /// (`key` is `None`) or this lock pins no archive for that key. `os` / `arch` = `std::env::consts`.
    pub fn artifact_for_host(
        &self,
        key: Option<&str>,
        os: &str,
        arch: &str,
    ) -> Result<(&str, &NodeArtifact), EntryState> {
        key.and_then(|k| self.artifacts.get_key_value(k))
            .map(|(k, artifact)| (k.as_str(), artifact))
            .ok_or_else(|| EntryState::Unavailable {
                reason: format!("no Node build pinned for {os}-{arch}"),
            })
    }
}

fn parse_host_lock(text: &str, loopback_http: bool) -> Result<HostLock, LockError> {
    let raw: HostLockFile = toml::from_str(text).map_err(|e| toml_error(text, &e))?;
    let node = raw.node;
    check_version(&node.version)?;
    let base_url = check_base_url("node.base_url", &node.base_url, loopback_http)?;
    let mut artifacts = BTreeMap::new();
    for (key, a) in node.artifacts {
        check_key("platform key", &key)?;
        let field = |name: &str| format!("node.artifacts.{key}.{name}");
        // The name the Node.js dist gives this key's archive, so a row cannot pin another platform's or version's file.
        //   ADR-0469: a zip on Windows, a tar.gz elsewhere — a zip carries no unix mode, so its `bin/node` would not run.
        let ending = if key.starts_with("win-") {
            "zip"
        } else {
            "tar.gz"
        };
        if a.file != format!("node-v{}-{key}.{ending}", node.version) {
            return Err(LockError::Path {
                field: field("file"),
                why: "is not node-v<version>-<key>.zip (win-* keys) or .tar.gz (other keys)",
            });
        }
        check_relative_path(&field("node"), &a.node)?;
        check_relative_path(&field("npm_cli"), &a.npm_cli)?;
        let sha256 = parse_sha256(&a.sha256).ok_or_else(|| LockError::Hash {
            field: field("sha256"),
        })?;
        artifacts.insert(
            key.clone(),
            NodeArtifact {
                file: a.file,
                sha256,
                node: a.node,
                npm_cli: a.npm_cli,
            },
        );
    }
    Ok(HostLock {
        version: node.version,
        base_url,
        artifacts,
    })
}

/// A plugin lock, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginLock {
    pub registry: Registry,
    /// By adapter key — the key a manifest's `chat.adapter` names.
    pub adapters: BTreeMap<String, AdapterLock>,
}

/// A plugin lock's checked registry: ends in `/`, `https` (or `http` on a loopback IP under the `test-support` allowance).
/// Only [`PluginLock::parse`] makes one, so [`validate_npm_pair`] never sees a URL that skipped that check. Every
/// tarball in the adapters' npm locks must be on its origin.
/// `Debug` shows the origin only.
// ADR-0469
#[derive(Clone, PartialEq, Eq)]
pub struct Registry(Url);

impl Registry {
    pub fn url(&self) -> &Url {
        &self.0
    }
}

impl std::fmt::Debug for Registry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Registry")
            .field(&self.0.origin().ascii_serialization())
            .finish()
    }
}

impl std::fmt::Debug for HostLock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostLock")
            .field("version", &self.version)
            .field("base_origin", &self.base_url.origin().ascii_serialization())
            .field("artifacts", &self.artifacts)
            .finish()
    }
}

/// One adapter of a plugin lock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterLock {
    /// The folder, relative to the plugin folder, holding `package.json` and `package-lock.json`.
    pub dir: String,
    /// The entry script, relative to the install folder.
    pub bin: String,
    /// Install without the lock's optional entries (`--omit=optional`); true unless the lock says otherwise.
    pub omit_optional: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PluginLockFile {
    registry: Option<String>,
    adapters: BTreeMap<String, AdapterSection>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AdapterSection {
    dir: String,
    bin: String,
    #[serde(default = "omit_optional_default")]
    omit_optional: bool,
}

fn omit_optional_default() -> bool {
    true
}

impl PluginLock {
    pub fn parse(text: &str) -> Result<PluginLock, LockError> {
        parse_plugin_lock(text, LOOPBACK_HTTP)
    }
}

fn parse_plugin_lock(text: &str, loopback_http: bool) -> Result<PluginLock, LockError> {
    let raw: PluginLockFile = toml::from_str(text).map_err(|e| toml_error(text, &e))?;
    let registry = check_base_url(
        "registry",
        raw.registry.as_deref().unwrap_or(DEFAULT_REGISTRY),
        loopback_http,
    )?;
    let mut adapters = BTreeMap::new();
    for (key, a) in raw.adapters {
        // The same rule as the plugin host's manifest ids (`plugin-host/src/manifest.rs` `check_id`): the key is also a
        //   folder name in the store.
        check_key("adapter key", &key)?;
        check_relative_path(&format!("adapters.{key}.dir"), &a.dir)?;
        check_relative_path(&format!("adapters.{key}.bin"), &a.bin)?;
        adapters.insert(
            key,
            AdapterLock {
                dir: a.dir,
                bin: a.bin,
                omit_optional: a.omit_optional,
            },
        );
    }
    Ok(PluginLock {
        registry: Registry(registry),
        adapters,
    })
}

/// A TOML error as its position and a fixed phrase for its kind. The error's own text quotes the offending source line,
/// and serde's messages quote keys and values — any of them may hold a credential, so none of it is kept. The kind is
/// read from serde's message wording only to pick the phrase.
pub(crate) fn toml_error(text: &str, e: &toml::de::Error) -> LockError {
    let message = e.message();
    let kind = [
        ("unknown field", "unknown key"),
        ("missing field", "missing key"),
        ("invalid type", "wrong type"),
        ("invalid value", "invalid value"),
        ("invalid length", "invalid value"),
        ("duplicate", "duplicate key"),
    ]
    .iter()
    .find(|(prefix, _)| message.starts_with(prefix))
    .map_or("syntax error", |&(_, phrase)| phrase);
    match e.span() {
        Some(span) => {
            let before = text.get(..span.start).unwrap_or(text);
            let line = before.matches('\n').count() + 1;
            let column = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
            LockError::Parse(format!("line {line}, column {column}: {kind}"))
        }
        None => LockError::Parse(format!("line ?, column ?: {kind}")),
    }
}

/// A download base: `https` (or `http` on a loopback IP when `loopback_http`), no credentials, query or fragment,
/// and a path ending in `/` so relative names join under it.
pub(crate) fn check_base_url(
    field: &str,
    raw: &str,
    loopback_http: bool,
) -> Result<Url, LockError> {
    let bad = |why| LockError::Url {
        field: field.to_owned(),
        why,
    };
    let url = Url::parse(raw).map_err(|_| bad("not a URL"))?;
    match url.scheme() {
        "https" => {}
        "http" if loopback_http && is_loopback_ip(&url) => {}
        "http" if loopback_http => return Err(bad("http is accepted only on a loopback IP")),
        _ => return Err(bad("not https")),
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(bad("carries credentials"));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(bad("has a query or fragment"));
    }
    if !url.path().ends_with('/') {
        return Err(bad("does not end in '/'"));
    }
    Ok(url)
}

/// A literal loopback IP only — a name such as `localhost` resolves through the hosts file.
pub(crate) fn is_loopback_ip(url: &Url) -> bool {
    match url.host() {
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    }
}

/// A one-segment key — a platform key, an adapter key or a plugin id (the same charset as the plugin host's manifest ids,
/// `plugin-host/src/manifest.rs` `check_id`) — that is also a folder name in the store.
pub(crate) fn check_key(what: &'static str, key: &str) -> Result<(), LockError> {
    let mut chars = key.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    let rest_ok =
        chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    if first_ok && rest_ok && key.len() <= 64 && is_portable_segment(key) {
        Ok(())
    } else {
        Err(LockError::Key { what })
    }
}

fn check_version(version: &str) -> Result<(), LockError> {
    let parts: Vec<&str> = version.split('.').collect();
    if parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
    {
        Ok(())
    } else {
        Err(LockError::Version)
    }
}

/// A relative, `/`-separated path that stays inside its folder on every OS: no `\`, no `:` (a Windows drive or stream),
/// and no segment that is empty, `.`, `..`, holds a control character or fails [`is_portable_segment`].
pub(crate) fn check_relative_path(field: &str, path: &str) -> Result<(), LockError> {
    let bad = |why| LockError::Path {
        field: field.to_owned(),
        why,
    };
    if path.contains(':') {
        return Err(bad("names a drive or stream"));
    }
    if path.contains('\\') {
        return Err(bad("has a '\\'; the format separates with '/'"));
    }
    for segment in path.split('/') {
        match segment {
            "" => return Err(bad("is absolute or has an empty segment")),
            "." | ".." => return Err(bad("leaves or re-enters its folder")),
            s if s.chars().any(char::is_control) => return Err(bad("has a control character")),
            s if !is_portable_segment(s) => {
                return Err(bad("names a Windows device or ends in '.' or ' '"))
            }
            _ => {}
        }
    }
    Ok(())
}

/// A name every OS creates and reads back as written: at most 255 UTF-16 units (Windows' per-component limit), not a
/// Windows device name (`nul`, `com1.txt` — the platform crate's rule), not ending in `.` or ` ` (which Windows strips),
/// and free of control characters and `< > : " | ? *`. Applied on every OS, because a lock and the store layout it names
/// travel between hosts.
pub(crate) fn is_portable_segment(segment: &str) -> bool {
    segment.encode_utf16().count() <= 255
        && !is_reserved_device_name(segment)
        && !segment.ends_with(['.', ' '])
        && !segment
            .chars()
            .any(|c| c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*'))
}

pub(crate) fn parse_sha256(hex: &str) -> Option<[u8; 32]> {
    // `from_str_radix` alone would take a leading `+`.
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// Reads an adapter's `package.json` or `package-lock.json` up to [`MAX_NPM_FILE_BYTES`]; over it = `InvalidData`.
pub fn read_npm_file(path: &Path) -> io::Result<Vec<u8>> {
    engram_dashboard_base::file::read_capped_bytes(std::fs::File::open(path)?, MAX_NPM_FILE_BYTES)
}

/// Why an adapter's `package.json` / `package-lock.json` pair was refused. `entry` = the lock's `packages` key.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NpmRefusal {
    #[error("{file} is not the JSON shape npm writes")]
    NotJson { file: &'static str },
    /// `key`, like every JSON key or path below that failed its own check, is [`shown`] form.
    #[error("package.json has {key:?}; only name, version, private and dependencies are allowed")]
    PackageJsonKey { key: String },
    #[error("package.json names a dependency {name:?} that is not a package name")]
    DependencyName { name: String },
    #[error("package.json dependency {name:?} is not a registry version range")]
    DependencySpec { name: String },
    #[error(
        "{entry:?} depends on {name:?} through a spec that is not a registry range or npm alias"
    )]
    EntryDependencySpec { entry: String, name: String },
    #[error("{entry:?} names a dependency that is not a package name")]
    EntryDependencyName { entry: String },
    #[error("{entry:?} has {key:?}, which a registry entry does not carry")]
    EntryKey { entry: String, key: String },
    #[error("package.json dependencies differ from the lock root's")]
    DependencyMismatch,
    #[error("dependency {name:?} has no node_modules entry in the lock")]
    DependencyMissingEntry { name: String },
    #[error("lockfileVersion {found} is not 3")]
    LockfileVersion { found: String },
    #[error("the lock has no packages root")]
    NoPackages,
    #[error("the lock root has {key:?}; only name, version and dependencies are allowed")]
    RootKey { key: String },
    #[error("{entry:?} differs from another entry only in letter case")]
    CaseCollision { entry: String },
    #[error("{entry:?} is not a node_modules entry (a directory or workspace)")]
    NotRegistryEntry { entry: String },
    #[error("{entry:?} resolves to git")]
    Git { entry: String },
    #[error("{entry:?} resolves to a file")]
    File { entry: String },
    #[error("{entry:?} has no resolved URL")]
    MissingResolved { entry: String },
    #[error("{entry:?} resolves to something that is not a URL")]
    BadUrl { entry: String },
    #[error("{entry:?} resolves outside the registry's origin")]
    ForeignOrigin { entry: String },
    #[error("{entry:?} resolves to a URL with credentials, a query or a fragment")]
    UrlExtras { entry: String },
    #[error("{entry:?} does not resolve to a .tgz")]
    NotTarball { entry: String },
    #[error("{entry:?} has no integrity")]
    MissingIntegrity { entry: String },
    #[error("{entry:?} has no sha512 integrity")]
    NoSha512 { entry: String },
    #[error("{entry:?} has a malformed sha512 integrity")]
    MalformedSha512 { entry: String },
    #[error("{entry:?} has a malformed {field}")]
    BadField { entry: String, field: &'static str },
}

/// An adapter's lock, validated: every entry npm can install, with what the store needs to fetch it. `Debug` shows the
/// entries as `<path>@<version>`, never their URLs.
#[derive(Clone, PartialEq, Eq)]
pub struct NpmLock {
    entries: Vec<LockEntry>,
}

impl std::fmt::Debug for NpmLock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list()
            .entries(
                self.entries
                    .iter()
                    .map(|e| format!("{}@{}", e.path, e.version)),
            )
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq)]
struct LockEntry {
    path: String,
    version: String,
    url: Url,
    sha512: [u8; 64],
    optional: bool,
    os: Vec<String>,
    cpu: Vec<String>,
}

/// One tarball the store fetches before npm runs: the lock entry, its version, its URL and the sha512 the bytes must match.
/// `Debug` shows `<entry>@<version>` and the URL's origin, never its path.
#[derive(Clone, PartialEq, Eq)]
pub struct Tarball {
    pub entry: String,
    /// A plain SemVer version, as the lock pins it.
    pub version: String,
    pub url: Url,
    pub sha512: [u8; 64],
}

impl std::fmt::Debug for Tarball {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tarball")
            .field("entry", &format!("{}@{}", self.entry, self.version))
            .field("origin", &self.url.origin().ascii_serialization())
            .finish_non_exhaustive()
    }
}

/// The host as npm's `os` / `cpu` lock fields name it (`process.platform` / `process.arch`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpmHost {
    pub os: String,
    pub cpu: String,
}

impl NpmHost {
    /// From a platform key (`<os>-<arch>` in Node's dist names, whose only difference from npm's is `win` = `win32`).
    pub fn for_platform_key(key: &str) -> Option<NpmHost> {
        let (os, cpu) = key.split_once('-')?;
        let os = if os == "win" { "win32" } else { os };
        Some(NpmHost {
            os: os.to_owned(),
            cpu: cpu.to_owned(),
        })
    }

    /// `<os>-<cpu>` — what an adapter's ready marker records as the host it was installed for.
    pub fn id(&self) -> String {
        format!("{}-{}", self.os, self.cpu)
    }
}

impl NpmLock {
    /// The tarballs npm needs for this host: every entry; optional entries only without
    /// `omit_optional` and only when their `os` and `cpu` match. `libc` is not read, so on Linux this is a superset of
    /// what npm installs — the spare tarballs sit unused in the install's own cache.
    pub fn fetch_set(&self, omit_optional: bool, host: &NpmHost) -> Vec<Tarball> {
        self.entries
            .iter()
            .filter(|e| {
                !e.optional
                    || (!omit_optional
                        && matches_host(&e.os, &host.os)
                        && matches_host(&e.cpu, &host.cpu))
            })
            .map(|e| Tarball {
                entry: e.path.clone(),
                version: e.version.clone(),
                url: e.url.clone(),
                sha512: e.sha512,
            })
            .collect()
    }
}

/// npm's `os` / `cpu` rule (npm-install-checks `checkList`): an empty list or the single entry `any` allows all; a
/// `!value` entry refuses that value; any plain entries form the allow list.
fn matches_host(list: &[String], value: &str) -> bool {
    if list == ["any"] {
        return true;
    }
    if list.iter().any(|v| v.strip_prefix('!') == Some(value)) {
        return false;
    }
    let mut allowed = list.iter().filter(|v| !v.starts_with('!')).peekable();
    allowed.peek().is_none() || allowed.any(|v| v == value)
}

const PACKAGE_JSON_KEYS: [&str; 4] = ["name", "version", "private", "dependencies"];
const LOCK_ROOT_KEYS: [&str; 3] = ["name", "version", "dependencies"];

/// Validates an adapter's `package.json` and `package-lock.json` together — the bytes that npm will read, staged first, so
/// nothing changes them between this check and the install. npm builds its tree from `package.json` before it compares the
/// lock, so both are held to the registry-only rule.
// ADR-0469
pub fn validate_npm_pair(
    package_json: &[u8],
    package_lock: &[u8],
    registry: &Registry,
) -> Result<NpmLock, NpmRefusal> {
    let manifest = json_object(package_json, "package.json")?;
    if let Some(key) = manifest
        .keys()
        .find(|k| !PACKAGE_JSON_KEYS.contains(&k.as_str()))
    {
        return Err(NpmRefusal::PackageJsonKey { key: shown(key) });
    }
    let dependencies = string_map(manifest.get("dependencies")).ok_or(NpmRefusal::NotJson {
        file: "package.json",
    })?;
    if let Some(name) = dependencies.keys().find(|n| !is_package_name(n)) {
        return Err(NpmRefusal::DependencyName { name: shown(name) });
    }
    if let Some(name) = dependencies
        .iter()
        .find(|(_, spec)| !is_registry_range(spec))
        .map(|(n, _)| n)
    {
        return Err(NpmRefusal::DependencySpec { name: shown(name) });
    }

    let lock = json_object(package_lock, "package-lock.json")?;
    match lock.get("lockfileVersion") {
        Some(Value::Number(n)) if n.as_u64() == Some(3) => {}
        other => {
            return Err(NpmRefusal::LockfileVersion {
                found: match other {
                    None => "missing".to_owned(),
                    Some(Value::Number(n)) => n.to_string(),
                    Some(v) => json_kind(v).to_owned(),
                },
            })
        }
    }
    let packages = lock
        .get("packages")
        .and_then(Value::as_object)
        .ok_or(NpmRefusal::NoPackages)?;
    let root = packages
        .get("")
        .and_then(Value::as_object)
        .ok_or(NpmRefusal::NoPackages)?;
    if let Some(key) = root.keys().find(|k| !LOCK_ROOT_KEYS.contains(&k.as_str())) {
        return Err(NpmRefusal::RootKey { key: shown(key) });
    }
    if string_map(root.get("dependencies")).as_ref() != Some(&dependencies) {
        return Err(NpmRefusal::DependencyMismatch);
    }
    if let Some(name) = dependencies
        .keys()
        .find(|n| !packages.contains_key(&format!("node_modules/{n}")))
    {
        return Err(NpmRefusal::DependencyMissingEntry { name: shown(name) });
    }

    let mut entries = Vec::with_capacity(packages.len());
    // Two paths that differ only in letter case are one folder on Windows and macOS: npm would install one over the other.
    let mut folded = std::collections::HashSet::new();
    for (path, entry) in packages.iter().filter(|(path, _)| !path.is_empty()) {
        entries.push(check_entry(path, entry, registry.url())?);
        if !folded.insert(path.to_ascii_lowercase()) {
            return Err(NpmRefusal::CaseCollision { entry: shown(path) });
        }
    }
    Ok(NpmLock { entries })
}

/// The keys npm writes for a registry entry. Everything else — `inBundle`, `link`, `acceptDependencies`,
/// `bundleDependencies`, `workspaces`, … — changes how npm reads the entry, so it refuses the pair: an allow list, not a
/// list of known tricks.
// ADR-0469
const ENTRY_KEYS: [&str; 21] = [
    "version",
    "resolved",
    "integrity",
    "license",
    "engines",
    "os",
    "cpu",
    "libc",
    "bin",
    "dependencies",
    "optionalDependencies",
    "peerDependencies",
    "peerDependenciesMeta",
    "optional",
    "peer",
    "dev",
    "devOptional",
    "funding",
    "deprecated",
    "hasInstallScript",
    "name",
];

fn check_entry(path: &str, entry: &Value, registry: &Url) -> Result<LockEntry, NpmRefusal> {
    let entry_err = || shown(path);
    let bad_field = |field| NpmRefusal::BadField {
        entry: shown(path),
        field,
    };
    if !is_node_modules_path(path) {
        return Err(NpmRefusal::NotRegistryEntry { entry: shown(path) });
    }
    let entry = entry.as_object().ok_or_else(|| bad_field("entry"))?;
    if let Some(key) = entry.keys().find(|k| !ENTRY_KEYS.contains(&k.as_str())) {
        return Err(NpmRefusal::EntryKey {
            entry: entry_err(),
            key: shown(key),
        });
    }
    let flag = |name| match entry.get(name) {
        None => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(bad_field(name)),
    };
    for name in ["peer", "dev", "devOptional", "hasInstallScript"] {
        flag(name)?;
    }
    let optional = flag("optional")?;
    let version = match entry.get("version").and_then(Value::as_str) {
        Some(version) if is_plain_version(version) => version.to_owned(),
        _ => return Err(bad_field("version")),
    };
    // npm writes `name` for an aliased package (the entry folder is the alias, `name` the real package).
    if entry
        .get("name")
        .is_some_and(|n| !n.as_str().is_some_and(is_package_name))
    {
        return Err(bad_field("name"));
    }
    let os = string_list(entry.get("os")).ok_or_else(|| bad_field("os"))?;
    let cpu = string_list(entry.get("cpu")).ok_or_else(|| bad_field("cpu"))?;
    for field in [
        "dependencies",
        "optionalDependencies",
        "peerDependencies",
        "peerDependenciesMeta",
    ] {
        let map = match entry.get(field) {
            None => continue,
            Some(Value::Object(map)) => map,
            Some(_) => return Err(bad_field(field)),
        };
        for (name, value) in map {
            if !is_package_name(name) {
                return Err(NpmRefusal::EntryDependencyName { entry: entry_err() });
            }
            match value {
                Value::Object(_) if field == "peerDependenciesMeta" => {}
                Value::String(spec) if field != "peerDependenciesMeta" => {
                    if !is_entry_spec(spec) {
                        return Err(NpmRefusal::EntryDependencySpec {
                            entry: entry_err(),
                            name: shown(name),
                        });
                    }
                }
                _ => return Err(bad_field(field)),
            }
        }
    }
    let url = check_resolved(path, entry.get("resolved"), registry)?;
    let integrity = match entry.get("integrity") {
        None => return Err(NpmRefusal::MissingIntegrity { entry: entry_err() }),
        Some(Value::String(s)) => s,
        Some(_) => return Err(bad_field("integrity")),
    };
    Ok(LockEntry {
        path: path.to_owned(),
        version,
        url,
        sha512: parse_sha512_integrity(path, integrity)?,
        optional,
        os,
        cpu,
    })
}

/// A plain SemVer 2.0 version — what a registry entry pins: `<major>.<minor>.<patch>` with an optional `-<prerelease>`
/// and `+<build>` of dot-separated, non-empty `[0-9A-Za-z-]` identifiers; numeric core and prerelease identifiers have no
/// leading zero. A range, tag or URL is not a version.
pub(crate) fn is_plain_version(version: &str) -> bool {
    let (rest, build) = match version.split_once('+') {
        Some((rest, build)) => (rest, Some(build)),
        None => (version, None),
    };
    let (core, pre) = match rest.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (rest, None),
    };
    let numeric = |s: &str| {
        !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) && (s == "0" || !s.starts_with('0'))
    };
    let ident = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    let numbers: Vec<&str> = core.split('.').collect();
    numbers.len() == 3
        && numbers.iter().all(|n| numeric(n))
        && pre.is_none_or(|p| {
            p.split('.')
                .all(|id| ident(id) && (!id.bytes().all(|b| b.is_ascii_digit()) || numeric(id)))
        })
        && build.is_none_or(|b| b.split('.').all(ident))
}

fn check_resolved(path: &str, resolved: Option<&Value>, registry: &Url) -> Result<Url, NpmRefusal> {
    let entry = || shown(path);
    let raw = match resolved {
        None => return Err(NpmRefusal::MissingResolved { entry: entry() }),
        Some(Value::String(s)) => s,
        Some(_) => {
            return Err(NpmRefusal::BadField {
                entry: entry(),
                field: "resolved",
            })
        }
    };
    if raw.starts_with("git+") || raw.starts_with("git:") {
        return Err(NpmRefusal::Git { entry: entry() });
    }
    if raw.starts_with("file:") {
        return Err(NpmRefusal::File { entry: entry() });
    }
    let url = Url::parse(raw).map_err(|_| NpmRefusal::BadUrl { entry: entry() })?;
    // The scheme first: a `blob:` URL's origin is its inner URL's. `http` only when the registry is http, which only the
    //   loopback test allowance lets through.
    match url.scheme() {
        "https" => {}
        "http" if registry.scheme() == "http" => {}
        _ => return Err(NpmRefusal::ForeignOrigin { entry: entry() }),
    }
    // `origin()` compares scheme, host and the effective port (443 when an https URL names none).
    if url.origin() != registry.origin() {
        return Err(NpmRefusal::ForeignOrigin { entry: entry() });
    }
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(NpmRefusal::UrlExtras { entry: entry() });
    }
    if !url.path().ends_with(".tgz") {
        return Err(NpmRefusal::NotTarball { entry: entry() });
    }
    Ok(url)
}

/// The one `sha512-<base64>` hash of an SRI string, decoding to exactly 64 bytes. Hashes of other algorithms beside it are
/// ignored; none, or more than one sha512, refuses the entry.
fn parse_sha512_integrity(path: &str, integrity: &str) -> Result<[u8; 64], NpmRefusal> {
    let entry = || shown(path);
    let mut sha512 = integrity
        .split_whitespace()
        .filter_map(|h| h.strip_prefix("sha512-"));
    let encoded = sha512
        .next()
        .ok_or_else(|| NpmRefusal::NoSha512 { entry: entry() })?;
    if sha512.next().is_some() {
        return Err(NpmRefusal::MalformedSha512 { entry: entry() });
    }
    base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()
        .and_then(|bytes| <[u8; 64]>::try_from(bytes).ok())
        .ok_or_else(|| NpmRefusal::MalformedSha512 { entry: entry() })
}

/// `node_modules/<name>`, nested any number of times; `<name>` is a package name (one segment or `@scope/name`) whose
/// segments are portable folder names and never `node_modules` itself. Anything else is a directory or workspace entry.
fn is_node_modules_path(path: &str) -> bool {
    let mut segments = path.split('/');
    let mut any = false;
    while let Some(head) = segments.next() {
        if head != "node_modules" {
            return false;
        }
        let Some(first) = segments.next() else {
            return false;
        };
        let name = if first.starts_with('@') {
            match segments.next() {
                Some(second) => format!("{first}/{second}"),
                None => return false,
            }
        } else {
            first.to_owned()
        };
        let segments_ok = name.split('/').all(|s| {
            let bare = s.trim_start_matches('@');
            is_portable_segment(s)
                && !bare.eq_ignore_ascii_case("node_modules")
                && !bare.eq_ignore_ascii_case("favicon.ico")
        });
        if !segments_ok || !is_package_name(&name) {
            return false;
        }
        any = true;
    }
    any
}

/// A dependency spec npm resolves from the registry: a version or range. Git and hosted-git shorthands, URLs, `file:`,
/// `link:`, aliases and paths all hold a `:` or a separator, or start with `.`; npm-package-arg also reads a bare spec
/// ending in a tarball extension (any case) as a file.
fn is_registry_range(spec: &str) -> bool {
    const TARBALL_ENDS: [&str; 5] = [".tgz", ".tar.gz", ".tar", ".tar.zst", ".tzst"];
    let lower = spec.to_ascii_lowercase();
    !spec.contains([':', '/', '\\'])
        && !spec.starts_with('.')
        && !TARBALL_ENDS.iter().any(|end| lower.ends_with(end))
}

/// A lock entry's dependency spec: a registry range, or an npm alias `npm:<name>@<range>` whose range is one too.
fn is_entry_spec(spec: &str) -> bool {
    if is_registry_range(spec) {
        return true;
    }
    spec.strip_prefix("npm:")
        .and_then(|alias| alias.rsplit_once('@'))
        .is_some_and(|(name, range)| {
            is_package_name(name) && !range.is_empty() && is_registry_range(range)
        })
}

/// A name that already exists on the registry may be named: validate-npm-package-name's **old-package** validity
/// (`validForOldPackages` — its errors, not the warnings that only stop new packages), read in version 7.0.2 (the copy npm
/// 11.19.1 ships). Lock entries pin published packages, and the new-package rules would refuse real dependencies — core
/// module names such as `events`, legacy capitals such as `JSONStream`, `~` in a name.
/// - Not empty, no leading or trailing whitespace, not starting with `.`, `-` or `_` (the whole name, so `@scope/_tool`
///   passes); for `@scope/name` the part after the slash not starting with `.` either.
/// - URL-safe per `encodeURIComponent` (`A-Z a-z 0-9 - _ . ! ~ * ' ( )`): the whole name, or scope and name separately.
/// - Not `node_modules` or `favicon.ico` (any case) — here also as the part after a scope's slash, because every name is
///   a folder under `node_modules/`.
fn is_package_name(name: &str) -> bool {
    let url_safe = |s: &str| {
        !s.is_empty()
            && s.chars().all(|c| {
                c.is_ascii_alphanumeric()
                    || matches!(c, '-' | '_' | '.' | '!' | '~' | '*' | '\'' | '(' | ')')
            })
    };
    let excluded =
        |s: &str| s.eq_ignore_ascii_case("node_modules") || s.eq_ignore_ascii_case("favicon.ico");
    if name.is_empty() || name.trim() != name || name.starts_with(['.', '-', '_']) {
        return false;
    }
    match name.strip_prefix('@') {
        Some(scoped) => scoped.split_once('/').is_some_and(|(scope, pkg)| {
            url_safe(scope) && url_safe(pkg) && !pkg.starts_with('.') && !excluded(pkg)
        }),
        None => url_safe(name) && !excluded(name),
    }
}

/// A lock's key, entry path or dependency name, or an archive entry's path, as an error may show it: a fixed placeholder
/// unless every character is one of `A-Z a-z 0-9 - _ . @ / ~` (so never a URL — no `:`); then the first 64 characters,
/// with `…` when cut.
pub(crate) fn shown(raw: &str) -> String {
    let plain = raw
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '@' | '/' | '~'));
    if !plain {
        return "(not shown)".to_owned();
    }
    match raw.char_indices().nth(64) {
        Some((cut, _)) => format!("{}…", &raw[..cut]),
        None => raw.to_owned(),
    }
}

fn json_object(bytes: &[u8], file: &'static str) -> Result<Map<String, Value>, NpmRefusal> {
    match serde_json::from_slice(bytes) {
        Ok(Value::Object(map)) => Ok(map),
        _ => Err(NpmRefusal::NotJson { file }),
    }
}

/// The JSON type, for an error that must not repeat the value.
fn json_kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

/// A missing map reads as empty; a map with a non-string value is `None`.
fn string_map(value: Option<&Value>) -> Option<BTreeMap<String, String>> {
    match value {
        None => Some(BTreeMap::new()),
        Some(Value::Object(map)) => map
            .iter()
            .map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_owned())))
            .collect(),
        Some(_) => None,
    }
}

/// A missing list reads as empty; anything but a list of strings is `None`.
fn string_list(value: Option<&Value>) -> Option<Vec<String>> {
    match value {
        None => Some(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| v.as_str().map(str::to_owned))
            .collect(),
        Some(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::PathBuf;

    fn repo_file(rel: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(rel)
    }

    const HOST: &str = r#"
[node]
version = "24.23.0"
base_url = "https://nodejs.org/dist/"

[node.artifacts.win-x64]
file = "node-v24.23.0-win-x64.zip"
sha256 = "7f8cb5585b380e593928948c25f94dedea987f5f5a8d51fbbf3b2a1511cc8772"
node = "node.exe"
npm_cli = "node_modules/npm/bin/npm-cli.js"
"#;

    fn host_with(from: &str, to: &str) -> Result<HostLock, LockError> {
        assert!(HOST.contains(from), "{from}");
        parse_host_lock(&HOST.replacen(from, to, 1), false)
    }

    const PLUGIN: &str = r#"
registry = "https://registry.npmjs.org/"

[adapters.one]
dir = "runtime/one"
bin = "node_modules/one/dist/index.js"
"#;

    fn plugin_with(from: &str, to: &str) -> Result<PluginLock, LockError> {
        assert!(PLUGIN.contains(from), "{from}");
        parse_plugin_lock(&PLUGIN.replacen(from, to, 1), false)
    }

    #[test]
    fn host_lock_reads_version_base_and_each_artifact() {
        let lock = parse_host_lock(HOST, false).unwrap();
        assert_eq!(lock.version, "24.23.0");
        assert_eq!(lock.base_url.as_str(), "https://nodejs.org/dist/");
        let artifact = &lock.artifacts["win-x64"];
        assert_eq!(artifact.file, "node-v24.23.0-win-x64.zip");
        assert_eq!(artifact.sha256[0], 0x7f);
        assert_eq!(artifact.sha256[31], 0x72);
        assert_eq!(artifact.npm_cli, "node_modules/npm/bin/npm-cli.js");
    }

    #[test]
    fn host_lock_refuses_an_unknown_key_at_every_level() {
        for (from, to) in [
            ("[node]", "extra = 1\n[node]"),
            ("version =", "mirror = \"x\"\nversion ="),
            ("npm_cli =", "npx = \"x\"\nnpm_cli ="),
        ] {
            match host_with(from, to) {
                Err(LockError::Parse(e)) => assert!(e.ends_with(": unknown key"), "{e}"),
                other => panic!("{to}: {other:?}"),
            }
        }
    }

    #[test]
    fn host_lock_refuses_a_sha256_that_is_not_64_hex_digits() {
        let good = "7f8cb5585b380e593928948c25f94dedea987f5f5a8d51fbbf3b2a1511cc8772";
        let plus = "+0".repeat(32);
        for bad in [
            plus.as_str(),
            &good[..63],
            &format!("{}g", &good[..63]),
            &format!("{good}0"),
            "é7f8cb5585b380e593928948c25f94dedea987f5f5a8d51fbbf3b2a1511cc87",
        ] {
            assert_eq!(
                host_with(good, bad),
                Err(LockError::Hash {
                    field: "node.artifacts.win-x64.sha256".into()
                }),
                "{bad}"
            );
        }
    }

    #[test]
    fn host_lock_refuses_http_unless_test_support_allows_it_on_a_loopback_ip() {
        let http = "http://127.0.0.1:8080/dist/";
        let text = HOST.replace("https://nodejs.org/dist/", http);
        assert!(matches!(
            parse_host_lock(&text, false),
            Err(LockError::Url {
                why: "not https",
                ..
            })
        ));
        assert_eq!(
            parse_host_lock(&text, true).unwrap().base_url.as_str(),
            http
        );
        for not_loopback in [
            "http://nodejs.org/dist/",
            "http://localhost:8080/dist/",
            "http://10.0.0.1/dist/",
        ] {
            let text = HOST.replace("https://nodejs.org/dist/", not_loopback);
            assert!(
                matches!(parse_host_lock(&text, true), Err(LockError::Url { .. })),
                "{not_loopback}"
            );
        }
        assert!(parse_host_lock(
            &HOST.replace("https://nodejs.org/dist/", "http://[::1]:9/"),
            true
        )
        .is_ok());
    }

    #[test]
    fn this_build_takes_loopback_http_exactly_when_test_support_is_on() {
        let text = HOST.replace("https://nodejs.org/dist/", "http://127.0.0.1:8080/dist/");
        assert_eq!(
            HostLock::parse(&text).is_ok(),
            cfg!(feature = "test-support")
        );
    }

    #[test]
    fn host_lock_refuses_a_base_url_with_credentials_a_query_or_no_trailing_slash() {
        for bad in [
            "https://u:p@nodejs.org/dist/",
            "https://nodejs.org/dist/?x=1",
            "https://nodejs.org/dist",
            "nodejs.org/dist/",
        ] {
            assert!(
                matches!(
                    host_with("https://nodejs.org/dist/", bad),
                    Err(LockError::Url { .. })
                ),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_url_error_does_not_repeat_the_url() {
        let e = host_with(
            "https://nodejs.org/dist/",
            "https://user:secret@nodejs.org/dist/",
        )
        .unwrap_err();
        assert!(!e.to_string().contains("secret"), "{e}");
    }

    #[test]
    fn host_lock_refuses_paths_that_leave_their_folder() {
        for bad in [
            "../node.exe",
            "/node.exe",
            "\\node.exe",
            "bin/../../node",
            "bin\\..\\node",
            "C:/node.exe",
            "bin//node",
            "./node",
            "",
            "bin\\node",
            "bin/nul.txt",
            "bin./node",
            "bin /node",
        ] {
            assert!(
                matches!(
                    host_with("\"node.exe\"", &format!("{bad:?}")),
                    Err(LockError::Path { .. })
                ),
                "{bad}"
            );
        }
    }

    #[test]
    fn host_lock_refuses_an_archive_name_other_than_its_keys_and_versions() {
        for bad in [
            "dist/node-v24.23.0-win-x64.zip",
            "node-v24.23.0-linux-x64.tar.gz",
            "node-v24.22.0-win-x64.zip",
            "node-v24.23.0-win-x64.tar.xz",
            "node-v24.23.0-win-x64.7z",
        ] {
            assert!(
                matches!(
                    host_with("\"node-v24.23.0-win-x64.zip\"", &format!("{bad:?}")),
                    Err(LockError::Path {
                        why:
                            "is not node-v<version>-<key>.zip (win-* keys) or .tar.gz (other keys)",
                        ..
                    })
                ),
                "{bad}"
            );
        }
    }

    #[test]
    fn debug_shows_origins_never_url_paths() {
        let mut lock = HostLock::parse(HOST).expect("host lock");
        lock.base_url = Url::parse("https://mirror.example/SECRET-TOKEN/dist/").unwrap();
        let text = format!("{lock:?}");
        assert!(
            !text.contains("SECRET-TOKEN") && text.contains("https://mirror.example"),
            "{text}"
        );
        let tarball = Tarball {
            entry: "node_modules/pkg".into(),
            version: "1.0.0".into(),
            url: Url::parse("https://mirror.example/SECRET-TOKEN/pkg/-/pkg-1.0.0.tgz").unwrap(),
            sha512: [0; 64],
        };
        let text = format!("{tarball:?}");
        assert!(
            !text.contains("SECRET-TOKEN") && text.contains("node_modules/pkg@1.0.0"),
            "{text}"
        );
        let registry = Registry(Url::parse("https://mirror.example/SECRET-TOKEN/").unwrap());
        assert!(!format!("{registry:?}").contains("SECRET-TOKEN"));
    }

    #[test]
    fn host_lock_takes_a_zip_only_for_windows_keys_and_a_tar_gz_only_for_the_others() {
        let row = |key: &str, file: &str| {
            format!(
                "[node]\nversion = \"24.23.0\"\nbase_url = \"https://nodejs.org/dist/\"\n[node.artifacts.{key}]\nfile = \"{file}\"\nsha256 = \"{}\"\nnode = \"node\"\nnpm_cli = \"npm-cli.js\"\n",
                "0".repeat(64)
            )
        };
        assert!(HostLock::parse(&row("win-x64", "node-v24.23.0-win-x64.zip")).is_ok());
        assert!(HostLock::parse(&row("linux-x64", "node-v24.23.0-linux-x64.tar.gz")).is_ok());
        for (key, file) in [
            ("win-x64", "node-v24.23.0-win-x64.tar.gz"),
            ("linux-x64", "node-v24.23.0-linux-x64.zip"),
            ("darwin-arm64", "node-v24.23.0-darwin-arm64.zip"),
        ] {
            assert!(
                matches!(
                    HostLock::parse(&row(key, file)),
                    Err(LockError::Path { .. })
                ),
                "{key}: {file}"
            );
        }
    }

    #[test]
    fn a_toml_error_names_the_line_but_never_repeats_its_text() {
        let syntax = PLUGIN.replace(
            "registry = \"https://registry.npmjs.org/\"",
            "registry = https://u:TOKEN@registry.npmjs.org/",
        );
        let typed = PLUGIN.replace(
            "dir = \"runtime/one\"",
            "dir = \"runtime/one\"\nomit_optional = \"https://u:TOKEN@registry.npmjs.org/\"",
        );
        let quoted_key = PLUGIN.replace(
            "registry =",
            "\"https://u:TOKEN@registry.npmjs.org/\" = 1\nregistry =",
        );
        let escaped = PLUGIN.replace(
            "dir = \"runtime/one\"",
            "dir = \"runtime/one\"\nomit_optional = \"a\\\"https://u:TOKEN@h/\\\"b\"",
        );
        for (text, phrase) in [
            (syntax, "syntax error"),
            (typed, "wrong type"),
            (quoted_key, "unknown key"),
            (escaped, "wrong type"),
        ] {
            let e = parse_plugin_lock(&text, false).unwrap_err().to_string();
            assert!(!e.contains("TOKEN"), "{e}");
            assert!(e.starts_with("line ") && e.ends_with(phrase), "{e}");
        }
    }

    #[test]
    fn host_lock_refuses_a_platform_key_outside_the_charset() {
        for bad in ["Win-X64", "-win", "win x64", "\"win.x64\""] {
            let key = if bad.starts_with('"') {
                bad.to_owned()
            } else {
                format!("{bad:?}")
            };
            assert!(
                matches!(
                    host_with("win-x64]", &format!("{key}]")),
                    Err(LockError::Key {
                        what: "platform key",
                        ..
                    })
                ),
                "{bad}"
            );
        }
    }

    #[test]
    fn host_lock_refuses_a_version_that_is_not_three_numbers() {
        for bad in ["24.23", "v24.23.0", "24.23.0-rc1", "24..0"] {
            assert_eq!(
                host_with("\"24.23.0\"", &format!("{bad:?}")),
                Err(LockError::Version)
            );
        }
    }

    #[test]
    fn the_committed_host_lock_parses_and_pins_every_key_the_platform_crate_can_answer() {
        let lock =
            HostLock::parse(&std::fs::read_to_string(repo_file("runtime.lock.toml")).unwrap())
                .unwrap();
        assert_eq!(lock.base_url.scheme(), "https");
        let keys: Vec<&str> = engram_dashboard_platform::os::runtime_platform_keys().collect();
        assert!(!keys.is_empty());
        for key in &keys {
            let artifact = lock
                .artifacts
                .get(*key)
                .unwrap_or_else(|| panic!("no artifact for {key}"));
            assert!(
                artifact.file.contains(&lock.version) && artifact.file.contains(key),
                "{}",
                artifact.file
            );
        }
        assert_eq!(
            lock.artifacts.len(),
            keys.len(),
            "an artifact no host can pick"
        );
    }

    #[test]
    fn a_host_without_a_platform_key_is_unavailable_naming_its_os_and_arch() {
        let lock = parse_host_lock(HOST, false).unwrap();
        let reason = |state| match state {
            EntryState::Unavailable { reason } => reason,
            other => panic!("{other:?}"),
        };
        let none = lock
            .artifact_for_host(None, "linux", "aarch64")
            .unwrap_err();
        assert!(reason(none).contains("linux-aarch64"));
        let unpinned = lock
            .artifact_for_host(Some("linux-x64"), "linux", "x86_64")
            .unwrap_err();
        assert!(reason(unpinned).contains("linux-x86_64"));
        let (key, artifact) = lock
            .artifact_for_host(Some("win-x64"), "windows", "x86_64")
            .unwrap();
        assert_eq!((key, artifact.node.as_str()), ("win-x64", "node.exe"));
    }

    #[test]
    fn plugin_lock_defaults_the_registry_and_omit_optional() {
        let lock = parse_plugin_lock(
            &PLUGIN.replace("registry = \"https://registry.npmjs.org/\"", ""),
            false,
        )
        .unwrap();
        assert_eq!(lock.registry.url().as_str(), DEFAULT_REGISTRY);
        assert!(lock.adapters["one"].omit_optional);
        let off = plugin_with(
            "bin = \"node_modules/one/dist/index.js\"",
            "bin = \"node_modules/one/dist/index.js\"\nomit_optional = false",
        )
        .unwrap();
        assert!(!off.adapters["one"].omit_optional);
    }

    #[test]
    fn plugin_lock_refuses_an_unknown_key() {
        for (from, to) in [
            ("registry =", "mirror = \"x\"\nregistry ="),
            ("dir =", "scripts = true\ndir ="),
            // No Node floor in this format (ADR-0469): a `node` key is unknown like any other.
            ("dir =", "node = 22\ndir ="),
        ] {
            assert!(
                matches!(plugin_with(from, to), Err(LockError::Parse(e)) if e.ends_with(": unknown key")),
                "{to}"
            );
        }
    }

    #[test]
    fn plugin_lock_refuses_an_http_registry_without_test_support() {
        let text = PLUGIN.replace("https://registry.npmjs.org/", "http://127.0.0.1:4873/");
        assert!(
            matches!(parse_plugin_lock(&text, false), Err(LockError::Url { field, .. }) if field == "registry")
        );
        assert!(parse_plugin_lock(&text, true).is_ok());
    }

    #[test]
    fn plugin_lock_refuses_a_dir_or_bin_that_leaves_its_folder() {
        assert!(matches!(
            plugin_with("\"runtime/one\"", "\"../one\""),
            Err(LockError::Path { .. })
        ));
        assert!(matches!(
            plugin_with("\"node_modules/one/dist/index.js\"", "\"C:\\\\index.js\""),
            Err(LockError::Path { .. })
        ));
        assert!(matches!(
            plugin_with("\"node_modules/one/dist/index.js\"", "\"dist\\\\index.js\""),
            Err(LockError::Path { .. })
        ));
        for bad in [
            "dist/entry?.js",
            "dist/a<b.js",
            "dist/a|b.js",
            "dist/a*.js",
            "dist/\\\"a\\\".js",
        ] {
            assert!(
                matches!(
                    plugin_with("\"node_modules/one/dist/index.js\"", &format!("\"{bad}\"")),
                    Err(LockError::Path { .. })
                ),
                "{bad}"
            );
        }
    }

    #[test]
    fn plugin_lock_refuses_an_adapter_key_outside_the_charset() {
        for bad in [
            "\"One\"",
            "\"one.two\"",
            "\"-one\"",
            "\"\"",
            "nul",
            "com1",
            "\"lpt9\"",
        ] {
            assert!(
                matches!(
                    plugin_with("[adapters.one]", &format!("[adapters.{bad}]")),
                    Err(LockError::Key {
                        what: "adapter key",
                        ..
                    })
                ),
                "{bad}"
            );
        }
        assert!(plugin_with("[adapters.one]", "[adapters.one_2-b]").is_ok());
    }

    fn builtin_plugin() -> PathBuf {
        repo_file("plugins/builtin-agent-harnesses")
    }

    #[test]
    fn the_builtin_plugin_lock_names_exactly_the_adapters_its_manifest_names() {
        let lock = PluginLock::parse(
            &std::fs::read_to_string(builtin_plugin().join("runtime.lock.toml")).unwrap(),
        )
        .unwrap();
        let manifest: toml::Table =
            toml::from_str(&std::fs::read_to_string(builtin_plugin().join("plugin.toml")).unwrap())
                .unwrap();
        let named: std::collections::BTreeSet<&str> = manifest["agent_harnesses"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|h| h.get("chat")?.get("adapter")?.as_str())
            .collect();
        assert_eq!(named, lock.adapters.keys().map(String::as_str).collect());
        assert_eq!(named.len(), 2);
    }

    #[test]
    fn the_two_committed_builtin_npm_locks_pass_validation() {
        let plugin = builtin_plugin();
        let lock =
            PluginLock::parse(&std::fs::read_to_string(plugin.join("runtime.lock.toml")).unwrap())
                .unwrap();
        let win = NpmHost::for_platform_key("win-x64").unwrap();
        for (key, adapter) in &lock.adapters {
            let dir = plugin.join(&adapter.dir);
            let manifest = read_npm_file(&dir.join("package.json")).unwrap();
            let npm_lock = read_npm_file(&dir.join("package-lock.json")).unwrap();
            let validated = validate_npm_pair(&manifest, &npm_lock, &lock.registry)
                .unwrap_or_else(|e| panic!("{key}: {e}"));
            let pinned = validated.fetch_set(adapter.omit_optional, &win);
            let all = validated.fetch_set(false, &win);
            assert!(!pinned.is_empty(), "{key}");
            // The optional entries are the CLI's per-platform packages: one matches this host.
            assert_eq!(all.len(), pinned.len() + 1, "{key}");
            assert!(adapter.bin.starts_with("node_modules/"), "{key}");
        }
    }

    // ── package.json + package-lock.json ──

    fn sha512_of(byte: u8) -> String {
        format!(
            "sha512-{}",
            base64::engine::general_purpose::STANDARD.encode([byte; 64])
        )
    }

    fn registry() -> Registry {
        Registry(Url::parse(DEFAULT_REGISTRY).unwrap())
    }

    fn manifest() -> Value {
        json!({"name": "x", "version": "0.0.0", "private": true, "dependencies": {"a": "1.0.0"}})
    }

    fn lock() -> Value {
        json!({
            "name": "x",
            "lockfileVersion": 3,
            "requires": true,
            "packages": {
                "": {"name": "x", "version": "0.0.0", "dependencies": {"a": "1.0.0"}},
                "node_modules/a": {
                    "version": "1.0.0",
                    "resolved": "https://registry.npmjs.org/a/-/a-1.0.0.tgz",
                    "integrity": sha512_of(1),
                },
            },
        })
    }

    fn validate(manifest: &Value, lock: &Value) -> Result<NpmLock, NpmRefusal> {
        validate_npm_pair(
            manifest.to_string().as_bytes(),
            lock.to_string().as_bytes(),
            &registry(),
        )
    }

    fn with_entry(field: &str, value: Value) -> Value {
        let mut l = lock();
        l["packages"]["node_modules/a"][field] = value;
        l
    }

    fn without_entry_field(field: &str) -> Value {
        let mut l = lock();
        l["packages"]["node_modules/a"]
            .as_object_mut()
            .unwrap()
            .remove(field);
        l
    }

    fn a() -> String {
        "node_modules/a".to_owned()
    }

    #[test]
    fn a_registry_pair_passes_and_fetches_its_tarball() {
        let fetch = validate(&manifest(), &lock())
            .unwrap()
            .fetch_set(true, &NpmHost::for_platform_key("win-x64").unwrap());
        assert_eq!(fetch.len(), 1);
        assert_eq!(fetch[0].entry, "node_modules/a");
        assert_eq!(
            fetch[0].url.as_str(),
            "https://registry.npmjs.org/a/-/a-1.0.0.tgz"
        );
        assert_eq!(fetch[0].sha512, [1; 64]);
    }

    #[test]
    fn the_validator_refuses_git_file_and_link_entries() {
        let git = with_entry(
            "resolved",
            json!("git+ssh://git@github.com/o/a.git#0123abc"),
        );
        assert_eq!(
            validate(&manifest(), &git).unwrap_err(),
            NpmRefusal::Git { entry: a() }
        );
        let file = with_entry("resolved", json!("file:../a"));
        assert_eq!(
            validate(&manifest(), &file).unwrap_err(),
            NpmRefusal::File { entry: a() }
        );
        let link = with_entry("link", json!(true));
        assert_eq!(
            validate(&manifest(), &link).unwrap_err(),
            NpmRefusal::EntryKey {
                entry: a(),
                key: "link".into()
            }
        );
    }

    #[test]
    fn the_validator_refuses_a_directory_or_workspace_entry() {
        for key in [
            "packages/a",
            "node_modules",
            "node_modules/@scope",
            "node_modules/../a",
            "node_modules/a/lib",
        ] {
            let mut l = lock();
            l["packages"][key] = json!({"resolved": "https://registry.npmjs.org/a/-/a-1.0.0.tgz", "integrity": sha512_of(1)});
            assert_eq!(
                validate(&manifest(), &l).unwrap_err(),
                NpmRefusal::NotRegistryEntry { entry: key.into() },
                "{key}"
            );
        }
    }

    #[test]
    fn the_validator_refuses_a_tarball_off_the_registry_origin() {
        for url in [
            "https://evil.example/a/-/a-1.0.0.tgz",
            "https://registry.npmjs.org:8443/a/-/a-1.0.0.tgz",
            "http://registry.npmjs.org/a/-/a-1.0.0.tgz",
            "https://registry.npmjs.org.evil.example/a/-/a-1.0.0.tgz",
        ] {
            assert_eq!(
                validate(&manifest(), &with_entry("resolved", json!(url))).unwrap_err(),
                NpmRefusal::ForeignOrigin { entry: a() },
                "{url}"
            );
        }
        // The effective port: 443 named or not is the same origin.
        assert!(validate(
            &manifest(),
            &with_entry(
                "resolved",
                json!("https://registry.npmjs.org:443/a/-/a-1.0.0.tgz")
            )
        )
        .is_ok());
    }

    #[test]
    fn the_validator_refuses_credentials_a_query_or_a_non_tarball() {
        for url in [
            "https://u:p@registry.npmjs.org/a/-/a-1.0.0.tgz",
            "https://registry.npmjs.org/a/-/a-1.0.0.tgz?x=1",
        ] {
            assert_eq!(
                validate(&manifest(), &with_entry("resolved", json!(url))).unwrap_err(),
                NpmRefusal::UrlExtras { entry: a() }
            );
        }
        let page = with_entry("resolved", json!("https://registry.npmjs.org/a"));
        assert_eq!(
            validate(&manifest(), &page).unwrap_err(),
            NpmRefusal::NotTarball { entry: a() }
        );
        assert_eq!(
            validate(&manifest(), &without_entry_field("resolved")).unwrap_err(),
            NpmRefusal::MissingResolved { entry: a() }
        );
    }

    #[test]
    fn the_validator_refuses_a_missing_sha1_only_or_malformed_integrity() {
        assert_eq!(
            validate(&manifest(), &without_entry_field("integrity")).unwrap_err(),
            NpmRefusal::MissingIntegrity { entry: a() }
        );
        let sha1 = with_entry("integrity", json!("sha1-2jmj7l5rSw0yVb/vlWAYkK/YBwk="));
        assert_eq!(
            validate(&manifest(), &sha1).unwrap_err(),
            NpmRefusal::NoSha512 { entry: a() }
        );
        let short = format!(
            "sha512-{}",
            base64::engine::general_purpose::STANDARD.encode([1u8; 63])
        );
        let two = format!("{} {}", sha512_of(1), sha512_of(2));
        for bad in [short.as_str(), "sha512-not*base64", "sha512-", two.as_str()] {
            assert_eq!(
                validate(&manifest(), &with_entry("integrity", json!(bad))).unwrap_err(),
                NpmRefusal::MalformedSha512 { entry: a() },
                "{bad}"
            );
        }
        // A sha1 beside the sha512 is ignored.
        let both = with_entry(
            "integrity",
            json!(format!(
                "sha1-2jmj7l5rSw0yVb/vlWAYkK/YBwk= {}",
                sha512_of(3)
            )),
        );
        assert_eq!(
            validate(&manifest(), &both)
                .unwrap()
                .fetch_set(true, &NpmHost::for_platform_key("linux-x64").unwrap())[0]
                .sha512,
            [3; 64]
        );
    }

    #[test]
    fn the_validator_refuses_a_lockfile_version_other_than_3() {
        for v in [json!(2), json!("3"), Value::Null] {
            let mut l = lock();
            l["lockfileVersion"] = v.clone();
            assert!(
                matches!(
                    validate(&manifest(), &l),
                    Err(NpmRefusal::LockfileVersion { .. })
                ),
                "{v}"
            );
        }
        let mut l = lock();
        l.as_object_mut().unwrap().remove("lockfileVersion");
        assert_eq!(
            validate(&manifest(), &l).unwrap_err(),
            NpmRefusal::LockfileVersion {
                found: "missing".into()
            }
        );
    }

    #[test]
    fn the_validator_refuses_package_json_keys_beyond_the_four() {
        for key in [
            "scripts",
            "devDependencies",
            "optionalDependencies",
            "peerDependencies",
            "overrides",
            "workspaces",
            "bundleDependencies",
        ] {
            let mut m = manifest();
            m[key] = json!({});
            assert_eq!(
                validate(&m, &lock()).unwrap_err(),
                NpmRefusal::PackageJsonKey { key: key.into() }
            );
        }
    }

    #[test]
    fn the_validator_refuses_dependencies_that_differ_from_the_lock_root() {
        let mut m = manifest();
        m["dependencies"]["a"] = json!("1.0.1");
        assert_eq!(
            validate(&m, &lock()).unwrap_err(),
            NpmRefusal::DependencyMismatch
        );
        let mut m = manifest();
        m["dependencies"]["b"] = json!("1.0.0");
        assert_eq!(
            validate(&m, &lock()).unwrap_err(),
            NpmRefusal::DependencyMismatch
        );
        let mut m = manifest();
        m.as_object_mut().unwrap().remove("dependencies");
        assert_eq!(
            validate(&m, &lock()).unwrap_err(),
            NpmRefusal::DependencyMismatch
        );
    }

    #[test]
    fn the_validator_refuses_a_dependency_without_its_node_modules_entry() {
        let mut m = manifest();
        m["dependencies"]["b"] = json!("1.0.0");
        let mut l = lock();
        l["packages"][""]["dependencies"]["b"] = json!("1.0.0");
        assert_eq!(
            validate(&m, &l).unwrap_err(),
            NpmRefusal::DependencyMissingEntry { name: "b".into() }
        );
    }

    #[test]
    fn the_validator_refuses_a_dependency_spec_npm_would_not_take_from_the_registry() {
        for spec in [
            "github:o/a",
            "o/a",
            "git+https://github.com/o/a.git",
            "file:../a",
            "../a",
            "https://x/a.tgz",
            "npm:b@1",
            "workspace:*",
            "link:../a",
            "a.tgz",
            "a.TAR.GZ",
            "a.tzst",
            "a.tar",
            "a.tar.zst",
        ] {
            let mut m = manifest();
            m["dependencies"]["a"] = json!(spec);
            assert_eq!(
                validate(&m, &lock()).unwrap_err(),
                NpmRefusal::DependencySpec { name: "a".into() },
                "{spec}"
            );
        }
    }

    #[test]
    fn the_validator_refuses_extra_keys_in_the_lock_root() {
        let mut l = lock();
        l["packages"][""]["devDependencies"] = json!({});
        assert_eq!(
            validate(&manifest(), &l).unwrap_err(),
            NpmRefusal::RootKey {
                key: "devDependencies".into()
            }
        );
    }

    #[test]
    fn an_entry_key_outside_the_allow_list_refuses_the_pair() {
        for key in [
            "inBundle",
            "acceptDependencies",
            "bundleDependencies",
            "workspaces",
            "link",
            "extraneous",
        ] {
            assert_eq!(
                validate(&manifest(), &with_entry(key, json!(true))).unwrap_err(),
                NpmRefusal::EntryKey {
                    entry: a(),
                    key: key.into()
                },
                "{key}"
            );
        }
        // Nested too: a bundled child is not taken on its parent's word.
        let mut l = lock();
        l["packages"]["node_modules/a/node_modules/b"] =
            json!({"version": "1.0.0", "inBundle": true});
        assert_eq!(
            validate(&manifest(), &l).unwrap_err(),
            NpmRefusal::EntryKey {
                entry: "node_modules/a/node_modules/b".into(),
                key: "inBundle".into()
            }
        );
    }

    #[test]
    fn every_entry_needs_its_own_url_and_sha512_and_is_fetched() {
        let b = "node_modules/a/node_modules/b";
        let mut l = lock();
        l["packages"][b] = json!({"version": "1.0.0"});
        assert_eq!(
            validate(&manifest(), &l).unwrap_err(),
            NpmRefusal::MissingResolved { entry: b.into() }
        );
        l["packages"][b] = json!({
            "version": "1.0.0",
            "resolved": "https://registry.npmjs.org/b/-/b-1.0.0.tgz",
            "integrity": sha512_of(4),
        });
        let fetch = validate(&manifest(), &l)
            .unwrap()
            .fetch_set(true, &NpmHost::for_platform_key("win-x64").unwrap());
        assert_eq!(
            fetch.iter().map(|t| t.entry.as_str()).collect::<Vec<_>>(),
            ["node_modules/a", b]
        );
    }

    #[test]
    fn an_entry_version_must_be_a_plain_semver_version() {
        for good in [
            "1.0.0",
            "0.172.0-win32-x64",
            "1.2.3-rc.1+build.5",
            "1.2.3-0",
            "1.2.3+001",
            "1.2.3-alpha-1.0a",
        ] {
            assert!(
                validate(&manifest(), &with_entry("version", json!(good))).is_ok(),
                "{good}"
            );
        }
        let bad_version = NpmRefusal::BadField {
            entry: a(),
            field: "version",
        };
        for bad in [
            json!("^1.0.0"),
            json!("latest"),
            json!("01.2.3"),
            json!("1.02.3"),
            json!("1.2.3-01"),
            json!("1.2.3-rc..1"),
            json!("1.2.3+."),
            json!("1.2.3+"),
            json!("1.2.3-rc_1"),
            json!("1.2.3+b.c_d"),
            json!("1.0"),
            json!("v1.0.0"),
            json!("1.0.0-"),
            json!("1.0.0+a/b"),
            json!("https://x/a.tgz"),
            json!(1),
        ] {
            assert_eq!(
                validate(&manifest(), &with_entry("version", bad.clone())).unwrap_err(),
                bad_version,
                "{bad}"
            );
        }
        assert_eq!(
            validate(&manifest(), &without_entry_field("version")).unwrap_err(),
            bad_version
        );
    }

    #[test]
    fn an_entry_name_and_its_dependency_keys_must_be_package_names() {
        assert!(validate(&manifest(), &with_entry("name", json!("@openai/codex"))).is_ok());
        for bad in [json!("../x"), json!(".x"), json!(5)] {
            assert_eq!(
                validate(&manifest(), &with_entry("name", bad.clone())).unwrap_err(),
                NpmRefusal::BadField {
                    entry: a(),
                    field: "name"
                },
                "{bad}"
            );
        }
        for (field, map) in [
            ("dependencies", json!({"../b": "1.0.0"})),
            ("optionalDependencies", json!({"_b": "1.0.0"})),
            ("peerDependencies", json!({"node_modules": "1.0.0"})),
            ("peerDependenciesMeta", json!({"@s": {"optional": true}})),
        ] {
            assert_eq!(
                validate(&manifest(), &with_entry(field, map)).unwrap_err(),
                NpmRefusal::EntryDependencyName { entry: a() },
                "{field}"
            );
        }
        let meta = with_entry("peerDependenciesMeta", json!({"b": {"optional": true}}));
        assert!(validate(&manifest(), &meta).is_ok());
        let meta_string = with_entry("peerDependenciesMeta", json!({"b": "x"}));
        assert_eq!(
            validate(&manifest(), &meta_string).unwrap_err(),
            NpmRefusal::BadField {
                entry: a(),
                field: "peerDependenciesMeta"
            }
        );
    }

    #[test]
    fn package_names_follow_old_package_validity() {
        let long = "x".repeat(215);
        for good in [
            "a",
            "events",
            "buffer",
            "punycode",
            "JSONStream",
            "@team~x/pkg",
            "@scope/_tool",
            "@s/b.c-d_e",
            "a~b",
            long.as_str(),
        ] {
            assert!(is_package_name(good), "{good}");
        }
        for bad in [
            "",
            "_x",
            ".x",
            "-x",
            " x",
            "x ",
            "@scope/.tool",
            "@s",
            "@s/",
            "@/a",
            "@s/a/b",
            "a b",
            "a/b",
            "a@b",
            "a:b",
            "node_modules",
            "Node_Modules",
            "favicon.ico",
            "@scope/favicon.ico",
            "@scope/node_modules",
        ] {
            assert!(!is_package_name(bad), "{bad}");
        }
    }

    #[test]
    fn a_refused_path_or_key_is_shown_only_when_it_is_a_short_plain_word() {
        let mut l = lock();
        l["packages"]["node_modules/https://u:TOKEN@x/a"] = json!({});
        let e = validate(&manifest(), &l).unwrap_err();
        assert_eq!(
            e,
            NpmRefusal::NotRegistryEntry {
                entry: "(not shown)".into()
            }
        );
        let token_key = with_entry("https://u:TOKEN@x/", json!(true));
        let e = validate(&manifest(), &token_key).unwrap_err();
        assert!(!e.to_string().contains("TOKEN"), "{e}");
        assert!(matches!(e, NpmRefusal::EntryKey { .. }), "{e:?}");
        let mut m = manifest();
        m["https://u:TOKEN@x/"] = json!(1);
        assert!(!validate(&m, &lock())
            .unwrap_err()
            .to_string()
            .contains("TOKEN"));
        let mut m = manifest();
        m["dependencies"] = json!({"https://u:TOKEN@x/": "1.0.0"});
        let e = validate(&m, &lock()).unwrap_err();
        assert!(!e.to_string().contains("TOKEN"), "{e}");
        assert!(matches!(e, NpmRefusal::DependencyName { .. }), "{e:?}");
        assert_eq!(shown(&"a".repeat(65)), format!("{}…", "a".repeat(64)));
        assert_eq!(shown("inBundle"), "inBundle");
    }

    #[test]
    fn a_lock_file_error_names_the_field_never_the_value() {
        let e = plugin_with("\"runtime/one\"", "\"https://u:TOKEN@x/\"").unwrap_err();
        assert!(!e.to_string().contains("TOKEN"), "{e}");
        assert!(e.to_string().starts_with("adapters.one.dir"), "{e}");
        let e = host_with("\"24.23.0\"", "\"https://u:TOKEN@x/\"").unwrap_err();
        assert!(!e.to_string().contains("TOKEN"), "{e}");
        let e = plugin_with("[adapters.one]", "[adapters.\"u:TOKEN\"]").unwrap_err();
        assert!(!e.to_string().contains("TOKEN"), "{e}");
        let e = host_with("\"node-v24.23.0-win-x64.zip\"", "\"TOKEN.zip\"").unwrap_err();
        assert!(!e.to_string().contains("TOKEN"), "{e}");
    }

    #[test]
    fn package_paths_that_differ_only_in_case_refuse_the_pair() {
        let mut l = lock();
        l["packages"]["node_modules/A"] = json!({
            "version": "1.0.0",
            "resolved": "https://registry.npmjs.org/A/-/A-1.0.0.tgz",
            "integrity": sha512_of(1),
        });
        assert!(matches!(
            validate(&manifest(), &l).unwrap_err(),
            NpmRefusal::CaseCollision { .. }
        ));
    }

    #[test]
    fn a_path_segment_longer_than_255_characters_is_refused() {
        let entry = |name: &str| {
            let mut l = lock();
            l["packages"][format!("node_modules/a/node_modules/{name}")] = json!({
                "version": "1.0.0",
                "resolved": "https://registry.npmjs.org/b/-/b-1.0.0.tgz",
                "integrity": sha512_of(1),
            });
            validate(&manifest(), &l)
        };
        assert!(entry(&"b".repeat(255)).is_ok());
        assert!(matches!(
            entry(&"b".repeat(256)),
            Err(NpmRefusal::NotRegistryEntry { .. })
        ));
        let bin = |name: &str| {
            plugin_with(
                "\"node_modules/one/dist/index.js\"",
                &format!("\"node_modules/one/{name}.js\""),
            )
        };
        assert!(bin(&"x".repeat(252)).is_ok());
        assert!(matches!(bin(&"x".repeat(253)), Err(LockError::Path { .. })));
    }

    #[test]
    fn a_shown_value_is_cut_at_64_characters() {
        let long = format!("node_modules/{}", "b".repeat(300));
        let shown_long = shown(&long);
        assert_eq!(shown_long.chars().count(), 65);
        assert!(shown_long.ends_with('…'));
        assert_eq!(shown("@team~x/pkg"), "@team~x/pkg");
        assert_eq!(shown("a:b"), "(not shown)");
        let mut l = lock();
        l["packages"][long.as_str()] = json!({});
        let e = validate(&manifest(), &l).unwrap_err().to_string();
        assert!(e.chars().count() < 150, "{e}");
    }

    #[test]
    fn node_modules_is_never_a_package_folder() {
        for key in [
            "node_modules/node_modules",
            "node_modules/@s/node_modules",
            "node_modules/@node_modules/x",
            "node_modules/a/node_modules/node_modules",
            "node_modules/@s/favicon.ico",
        ] {
            let mut l = lock();
            l["packages"][key] = json!({
                "version": "1.0.0",
                "resolved": "https://registry.npmjs.org/a/-/a-1.0.0.tgz",
                "integrity": sha512_of(1),
            });
            assert_eq!(
                validate(&manifest(), &l).unwrap_err(),
                NpmRefusal::NotRegistryEntry { entry: key.into() },
                "{key}"
            );
        }
    }

    #[test]
    fn the_validator_refuses_a_blob_url_whose_inner_origin_is_the_registry() {
        let blob = with_entry(
            "resolved",
            json!("blob:https://registry.npmjs.org/a/-/a-1.0.0.tgz"),
        );
        assert_eq!(
            validate(&manifest(), &blob).unwrap_err(),
            NpmRefusal::ForeignOrigin { entry: a() }
        );
    }

    #[test]
    fn the_validator_refuses_a_windows_device_name_as_a_package_folder() {
        let mut l = lock();
        l["packages"]["node_modules/a/node_modules/con"] = json!({
            "resolved": "https://registry.npmjs.org/con/-/con-1.0.0.tgz",
            "integrity": sha512_of(1),
        });
        assert_eq!(
            validate(&manifest(), &l).unwrap_err(),
            NpmRefusal::NotRegistryEntry {
                entry: "node_modules/a/node_modules/con".into()
            }
        );
    }

    #[test]
    fn the_validator_reports_a_wrong_lockfile_version_by_type_not_by_value() {
        let mut l = lock();
        l["lockfileVersion"] = json!("x".repeat(10_000));
        assert_eq!(
            validate(&manifest(), &l).unwrap_err(),
            NpmRefusal::LockfileVersion {
                found: "a string".into()
            }
        );
    }

    #[test]
    fn an_entry_dependency_spec_outside_the_registry_is_refused() {
        for (field, spec) in [
            ("dependencies", "github:o/b"),
            ("dependencies", "git+https://github.com/o/b.git"),
            ("optionalDependencies", "file:../b"),
            ("peerDependencies", "x.tgz"),
            ("dependencies", "./b"),
            ("dependencies", "npm:b"),
            ("dependencies", "npm:.b@1.0.0"),
            ("dependencies", "npm:b@github:o/b"),
        ] {
            let l = with_entry(field, json!({ "b": spec }));
            assert_eq!(
                validate(&manifest(), &l).unwrap_err(),
                NpmRefusal::EntryDependencySpec {
                    entry: a(),
                    name: "b".into()
                },
                "{field} {spec}"
            );
        }
    }

    #[test]
    fn an_entry_dependency_may_be_an_npm_alias_of_a_registry_range() {
        for spec in [
            "npm:@s/b@1.0.0-win32-x64",
            "npm:b@^2.1.0",
            "npm:@scope/_tool@1.0.0",
            "^1 || ^2",
            "*",
        ] {
            let l = with_entry("optionalDependencies", json!({ "b": spec }));
            assert!(validate(&manifest(), &l).is_ok(), "{spec}");
        }
    }

    fn platform_lock() -> Value {
        let mut l = lock();
        let packages = l["packages"].as_object_mut().unwrap();
        for (name, os, cpu) in [
            ("win", json!(["win32"]), json!(["x64"])),
            ("win-arm", json!(["win32"]), json!(["arm64"])),
            ("linux", json!(["linux"]), json!(["x64"])),
            ("not-win", json!(["!win32"]), json!([])),
            ("all", json!([]), json!([])),
            ("any", json!(["any"]), json!(["any"])),
        ] {
            packages.insert(
                format!("node_modules/@s/{name}"),
                json!({
                    "resolved": format!("https://registry.npmjs.org/@s/{name}/-/{name}-1.0.0.tgz"),
                    "version": "1.0.0",
                    "integrity": sha512_of(2),
                    "optional": true,
                    "os": os,
                    "cpu": cpu,
                    "libc": ["glibc"],
                }),
            );
        }
        l
    }

    fn fetched(omit_optional: bool, key: &str) -> Vec<String> {
        let lock = validate(&manifest(), &platform_lock()).unwrap();
        let mut entries: Vec<String> = lock
            .fetch_set(omit_optional, &NpmHost::for_platform_key(key).unwrap())
            .into_iter()
            .map(|t| t.entry)
            .collect();
        entries.sort();
        entries
    }

    #[test]
    fn omit_optional_skips_every_optional_entry() {
        assert_eq!(fetched(true, "win-x64"), ["node_modules/a"]);
    }

    #[test]
    fn without_omit_optional_the_optional_entries_matching_the_host_os_and_cpu_are_fetched() {
        assert_eq!(
            fetched(false, "win-x64"),
            [
                "node_modules/@s/all",
                "node_modules/@s/any",
                "node_modules/@s/win",
                "node_modules/a"
            ]
        );
        // libc is not read: the glibc-only entry is fetched on any linux-x64.
        assert_eq!(
            fetched(false, "linux-x64"),
            [
                "node_modules/@s/all",
                "node_modules/@s/any",
                "node_modules/@s/linux",
                "node_modules/@s/not-win",
                "node_modules/a"
            ]
        );
    }

    #[test]
    fn npm_host_names_windows_as_npm_does() {
        assert_eq!(
            NpmHost::for_platform_key("win-x64"),
            Some(NpmHost {
                os: "win32".into(),
                cpu: "x64".into()
            })
        );
        assert_eq!(
            NpmHost::for_platform_key("darwin-arm64"),
            Some(NpmHost {
                os: "darwin".into(),
                cpu: "arm64".into()
            })
        );
    }

    #[test]
    fn read_npm_file_refuses_a_file_over_the_cap() {
        let dir = std::env::temp_dir().join(format!("engram-npm-cap-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let at_cap = dir.join("at.json");
        let over = dir.join("over.json");
        std::fs::write(&at_cap, vec![b' '; MAX_NPM_FILE_BYTES as usize]).unwrap();
        std::fs::write(&over, vec![b' '; MAX_NPM_FILE_BYTES as usize + 1]).unwrap();
        let at_len = read_npm_file(&at_cap).map(|b| b.len());
        let over_kind = read_npm_file(&over).map_err(|e| e.kind());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(at_len.unwrap(), MAX_NPM_FILE_BYTES as usize);
        assert_eq!(over_kind.unwrap_err(), io::ErrorKind::InvalidData);
    }
}
