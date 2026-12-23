//! The only place that knows the keybindings file (`<shell config folder>\keybindings.json`) — name, location, envelope, the bounded
//!   read and the atomic replace. Rows are kept as JSON values and never looked into.
//! - The read is bounded at [`MAX_BYTES`] and tells "over the cap" ([`Read::Overflow`]) apart from text that is not UTF-8 or not JSON
//!   (both [`Disk::Unusable`]) — the settings read seam (`file::read_file_capped`) reports both as `InvalidData`, so it is not reused.
//! - The recovery copy is made from the bytes the caller checked, at the one name base `file::copy_aside` uses — not by
//!   `file::copy_aside`, which copies whatever is on disk at that moment and replaces an earlier copy at once. It is staged first
//!   (a synced `<name>.corrupt.staged` file, never swept) and moved over `<name>.corrupt` only after the new file is in place.
//! - Every read first scans the top-level `$version` keys without decoding the rest ([`scanned_version`]); any one above this build's
//!   makes the file newer — so neither a duplicate key nor a document this build cannot decode lets an older app overwrite it.
// ADR-0527 · ADR-0529

use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use engram_dashboard_base::file::{self, Parsed, WriteOutcome};
use engram_dashboard_platform::fs::rename_no_replace;
use serde_json::{Map, Value};

use super::KeybindingsFile;
use crate::file_hooks::OS_HOOKS;

const FILE_NAME: &str = "keybindings.json";
// The set-aside name base `file` decides (`ASIDE_SUFFIX` in `engram-dashboard-base/src/file.rs`); its `sweep_temps` knows the temp
//   names a write to it leaves — change both together.
const RECOVERY_SUFFIX: &str = ".corrupt";
const VERSION_KEY: &str = "$version";
const VERSION: u64 = 1;
const BINDINGS_KEY: &str = "bindings";
/// Read cap = write cap, on the raw bytes (BOM and envelope included) — the settings file's line (real size of a few hundred rows is a
/// few KiB). A file over it is [`KeybindingsFile::Oversized`]; a replacement over it is refused before anything is written.
pub(super) const MAX_BYTES: u64 = 64 * 1024;

// The shape (a `bindings` array) is checked by [`classify`], which keeps the rows it found.
const SPEC: file::Spec = file::Spec {
    version_key: VERSION_KEY,
    current: VERSION,
    cap: MAX_BYTES,
    shape: file::any_shape,
};

/// One bounded read of the file.
#[derive(Debug)]
pub enum Read {
    Missing,
    /// The whole file, at most [`MAX_BYTES`].
    Bytes(Vec<u8>),
    /// More than [`MAX_BYTES`] — only `MAX_BYTES + 1` bytes were read.
    Overflow,
    /// The read itself failed (permission, a lock past the retry budget, other IO).
    Failed(io::Error),
}

/// IO seam for the keybindings file — tests run with an in-memory fake (`fake::MemFiles`). Called only while holding the service's
/// disk lock.
// ADR-0012
pub trait KeybindingsFiles: Send {
    /// Bounded at [`MAX_BYTES`] ([`read_bounded`]).
    fn read(&self) -> Read;
    /// Writes `text` to a temp file beside the target, syncs it, then asks `skip` before the rename (before each lock retry too):
    /// `true` = the temp file is removed and the target is left as it was ([`WriteOutcome::Skipped`]). On `Err` the target is left
    /// as it was too. Same contract as base `file::write_atomic_unless`.
    fn replace(&self, text: &[u8], skip: &dyn Fn() -> bool) -> io::Result<WriteOutcome>;
    /// Writes `bytes` to a new synced file beside `<name>.corrupt` and returns its place — `<name>.corrupt` itself and any existing
    /// file are not touched. On `Err` nothing is left behind. The staged file must never be swept (it can hold the only copy).
    fn stage_recovery_copy(&self, bytes: &[u8]) -> io::Result<PathBuf>;
    /// Moves a staged copy over `<name>.corrupt` (replacing an earlier copy) and returns that place. On `Err` the staged file is
    /// left where it was.
    fn commit_recovery_copy(&self, staged: &Path) -> io::Result<PathBuf>;
    /// Removes a staged copy that will not be committed.
    fn discard_recovery_copy(&self, staged: &Path) -> io::Result<()>;
    fn origin(&self) -> String;
}

/// Production implementation — `<dir>\keybindings.json`.
pub struct FsKeybindingsFiles {
    path: PathBuf,
}

impl FsKeybindingsFiles {
    pub fn in_dir(dir: &Path) -> Self {
        Self {
            path: dir.join(FILE_NAME),
        }
    }

    fn recovery_path(&self) -> PathBuf {
        let mut name = self.path.as_os_str().to_os_string();
        name.push(RECOVERY_SUFFIX);
        PathBuf::from(name)
    }
}

const STAGED_SUFFIX: &str = ".staged";

impl KeybindingsFiles for FsKeybindingsFiles {
    // The open and the read go through the lock retry, as in `file::read_file_capped`.
    fn read(&self) -> Read {
        let mut bytes = None;
        let attempt = (OS_HOOKS.retry)(&mut || {
            bytes = Some(read_bounded(std::fs::File::open(&self.path)?, MAX_BYTES)?);
            Ok(())
        });
        match (attempt, bytes) {
            (Err(e), _) if e.kind() == io::ErrorKind::NotFound => Read::Missing,
            (Err(e), _) => Read::Failed(e),
            (Ok(()), Some(Some(bytes))) => Read::Bytes(bytes),
            (Ok(()), Some(None)) => Read::Overflow,
            (Ok(()), None) => Read::Failed(io::Error::other("the retry never called the attempt")),
        }
    }

    fn replace(&self, text: &[u8], skip: &dyn Fn() -> bool) -> io::Result<WriteOutcome> {
        file::write_atomic_unless(&self.path, text, OS_HOOKS, skip)
    }

    // ★Never swept★: after a crash between the target rename and the move, or a failed move, the staged file holds the only copy of
    //   the original bytes. So its name is `<name>.corrupt.staged` (then `.staged.1`, `.staged.2` …), outside base `file`'s temp
    //   shape (`file::is_temp_name` is false — `file::sweep_temps` never removes it); a name a cleanup may delete must not be used here.
    //   A taken name is skipped by a metadata probe (nothing is written for it) and there is no cap — leftovers, kept on purpose, never
    //   block recovery; `write_atomic_new` fills and syncs the first free one and never replaces an existing file (a name taken between
    //   the probe and its no-replace rename draws the next).
    fn stage_recovery_copy(&self, bytes: &[u8]) -> io::Result<PathBuf> {
        let copy = self.recovery_path();
        for draw in 0u64.. {
            let mut name = copy.as_os_str().to_os_string();
            name.push(STAGED_SUFFIX);
            if draw > 0 {
                name.push(format!(".{draw}"));
            }
            let staged = PathBuf::from(name);
            match std::fs::symlink_metadata(&staged) {
                Ok(_) => continue,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
            match file::write_atomic_new(&staged, bytes, OS_HOOKS, rename_no_replace) {
                Ok(()) => return Ok(staged),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::other("every staged name is taken"))
    }

    fn commit_recovery_copy(&self, staged: &Path) -> io::Result<PathBuf> {
        let copy = self.recovery_path();
        (OS_HOOKS.retry)(&mut || std::fs::rename(staged, &copy))?;
        if let Some(dir) = copy.parent() {
            // Like base `file`'s atomic writes: the rename stands even if the folder sync fails.
            let _ = (OS_HOOKS.sync_dir)(dir);
        }
        Ok(copy)
    }

    fn discard_recovery_copy(&self, staged: &Path) -> io::Result<()> {
        std::fs::remove_file(staged)
    }

    fn origin(&self) -> String {
        self.path.display().to_string()
    }
}

/// Reads `source` up to `cap + 1` bytes — `None` = over `cap` (nothing past `cap + 1` is read, so a huge file costs no memory).
pub(super) fn read_bounded(source: impl io::Read, cap: u64) -> io::Result<Option<Vec<u8>>> {
    let mut buf = Vec::new();
    source.take(cap.saturating_add(1)).read_to_end(&mut buf)?;
    Ok((buf.len() as u64 <= cap).then_some(buf))
}

/// What the shell last saw on disk — the bytes it last read or wrote, or that there was no file, a file over the cap, or a failed read.
/// A write compares a fresh read with it: any difference means the file changed outside this shell's own writes (ADR-0529 decision 3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Observation {
    Absent,
    Bytes(Vec<u8>),
    Overflow,
    Unknown,
}

impl Observation {
    pub(super) fn bytes(&self) -> Option<&[u8]> {
        match self {
            Observation::Bytes(bytes) => Some(bytes),
            Observation::Absent | Observation::Overflow | Observation::Unknown => None,
        }
    }
}

/// The file classified as at load.
#[derive(Debug)]
pub(super) enum Disk {
    /// `doc` = the whole top-level object as read (`$version`, `bindings` and any other key); `rows` = its `bindings` array.
    Usable {
        doc: Map<String, Value>,
        rows: Vec<Value>,
    },
    Missing,
    Newer {
        found: u64,
    },
    Unusable {
        reason: String,
    },
    Oversized,
    Unreadable(io::Error),
}

impl Disk {
    pub(super) fn file(&self) -> KeybindingsFile {
        match self {
            Disk::Usable { .. } => KeybindingsFile::Ok,
            Disk::Missing => KeybindingsFile::Missing,
            Disk::Newer { .. } => KeybindingsFile::Newer,
            Disk::Unusable { .. } => KeybindingsFile::Unusable,
            Disk::Oversized => KeybindingsFile::Oversized,
            Disk::Unreadable(_) => KeybindingsFile::Unreadable,
        }
    }

    /// The rows to publish — for [`Disk::Unreadable`] the rows applied now (`applied`) stay; the other non-usable states apply none.
    pub(super) fn rows(&self, applied: &[Value]) -> Vec<Value> {
        match self {
            Disk::Usable { rows, .. } => rows.clone(),
            Disk::Unreadable(_) => applied.to_vec(),
            Disk::Missing | Disk::Newer { .. } | Disk::Unusable { .. } | Disk::Oversized => {
                Vec::new()
            }
        }
    }

    /// What a log line says about this state — never file content (`file::parse` reasons carry no value).
    pub(super) fn note(&self) -> FileNote {
        match self {
            Disk::Usable { .. } => FileNote::Ok,
            Disk::Missing => FileNote::Missing,
            Disk::Newer { found } => FileNote::Newer { found: *found },
            Disk::Unusable { reason } => FileNote::Unusable {
                reason: reason.clone(),
            },
            Disk::Oversized => FileNote::Oversized,
            Disk::Unreadable(e) => FileNote::Unreadable {
                error: e.to_string(),
            },
        }
    }
}

/// A file state as a log line carries it ([`Disk::note`]) — kept from the load until the logger is up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum FileNote {
    Ok,
    Missing,
    Newer { found: u64 },
    Unusable { reason: String },
    Oversized,
    Unreadable { error: String },
}

pub(super) fn classify(read: Read) -> (Observation, Disk) {
    match read {
        Read::Missing => (Observation::Absent, Disk::Missing),
        Read::Overflow => (Observation::Overflow, Disk::Oversized),
        Read::Failed(e) => (Observation::Unknown, Disk::Unreadable(e)),
        Read::Bytes(bytes) => {
            // ADR-0527 decision 2: an older app never overwrites a newer file — any top-level `$version` above this build's, duplicates
            //   included, makes it newer, whether or not the whole document decodes (too deep, not UTF-8, malformed later on).
            let disk = match scanned_version(&bytes) {
                Some(found) => Disk::Newer { found },
                None => decode(&bytes),
            };
            (Observation::Bytes(bytes), disk)
        }
    }
}

/// The full decode of a file with no top-level `$version` above this build's.
fn decode(bytes: &[u8]) -> Disk {
    match std::str::from_utf8(bytes) {
        Err(_) => Disk::Unusable {
            reason: "not UTF-8".to_string(),
        },
        Ok(text) => match file::parse(text, &SPEC) {
            // ADR-0527 decision 2: an object with a `bindings` array; the rows inside are not looked at.
            Parsed::Usable { doc, .. } => match doc.get(BINDINGS_KEY) {
                Some(Value::Array(rows)) => {
                    let rows = rows.clone();
                    Disk::Usable { doc, rows }
                }
                Some(_) => Disk::Unusable {
                    reason: "`bindings` is not an array".to_string(),
                },
                None => Disk::Unusable {
                    reason: "no `bindings` array".to_string(),
                },
            },
            Parsed::Unusable(reason) => Disk::Unusable { reason },
            Parsed::Newer { found } => Disk::Newer { found },
        },
    }
}

/// The highest top-level `$version` above this build's, read without decoding the rest — runs on every read, before the full decode.
/// A purely lexical walk over the top-level object: keys are unescaped by the scanner itself ([`Scan::key_is`] — a lone surrogate
/// escape is fine), strings and containers are skipped by matching quotes and brackets (no recursion, so no depth limit), and a scalar
/// is the maximal run of bytes up to the first delimiter (JSON whitespace, `,`, `}`, `]` or the end of the bytes) that must be, whole,
/// a JSON number or literal by the grammar ([`Scan::scalar`]) — never parsed. A `$version` value counts only as such a whole number
/// run; anything else in the run (`2x`, `2.0.1`, `2e0e1`) is malformed. Nothing but a `$version` number reaches a decoder, so no
/// unrelated member can stop the walk short of a later `$version`; it stops only at a syntax error and keeps what it recorded before.
/// `None` = none found, or none above this build's.
fn scanned_version(bytes: &[u8]) -> Option<u64> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let mut scan = Scan { bytes, at: 0 };
    let mut newest = None;
    scan.white();
    if !scan.eat(b'{') {
        return None;
    }
    loop {
        scan.white();
        let start = scan.at;
        if !scan.string() {
            return newest;
        }
        let Some(is_version) = Scan::key_is(&bytes[start + 1..scan.at - 1], VERSION_KEY) else {
            return newest;
        };
        scan.white();
        if !scan.eat(b':') {
            return newest;
        }
        scan.white();
        match scan.peek() {
            // Not a number, so never a version above this build's.
            Some(b'"' | b'{' | b'[') => {
                if !scan.value() {
                    return newest;
                }
            }
            _ => match scan.scalar() {
                Some(Scalar::Number(run)) if is_version => {
                    if let Some(found) = newer_version(run) {
                        newest = newest.max(Some(found));
                    }
                }
                Some(_) => {}
                None => return newest,
            },
        }
        // A version recorded above stays even when the structure after it is broken (EOF, `]`).
        scan.white();
        if !scan.eat(b',') {
            return newest;
        }
    }
}

/// The version a whole number run `run` gives when it is above this build's — base `file::parse`'s version rule itself (an integer
/// value of 1 or more; `2`, `2.0` and `2e0` are all 2), on a one-key document. That document is built here, so the disk size cap is
/// not applied to it ([`VERSION_RULE`]): the cap is for the bytes read from disk, which [`read_bounded`] already held to it.
fn newer_version(run: &[u8]) -> Option<u64> {
    let run = std::str::from_utf8(run).ok()?;
    match file::parse(&format!("{{\"{VERSION_KEY}\":{run}}}"), &VERSION_RULE) {
        Parsed::Newer { found } => Some(found),
        Parsed::Usable { .. } | Parsed::Unusable(_) => None,
    }
}

/// [`SPEC`]'s version rule without its size cap — only for the one-key documents [`newer_version`] builds.
const VERSION_RULE: file::Spec = file::Spec {
    cap: u64::MAX,
    ..SPEC
};

/// A scalar [`Scan::scalar`] read.
enum Scalar<'a> {
    /// The run, a whole JSON number.
    Number(&'a [u8]),
    Literal,
}

/// A byte cursor for [`scanned_version`] — every step answers whether it found what it expected.
struct Scan<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Scan<'a> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn eat(&mut self, byte: u8) -> bool {
        let found = self.peek() == Some(byte);
        if found {
            self.at += 1;
        }
        found
    }

    fn white(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    /// A string with its quotes; an escape skips the byte after the backslash.
    fn string(&mut self) -> bool {
        if !self.eat(b'"') {
            return false;
        }
        while let Some(byte) = self.peek() {
            self.at += 1;
            match byte {
                b'"' => return true,
                b'\\' => self.at += 1,
                _ => {}
            }
        }
        false
    }

    /// A string, or an object or array to its matching bracket (strings inside skipped; a mismatched bracket is malformed).
    fn value(&mut self) -> bool {
        match self.peek() {
            Some(b'"') => self.string(),
            Some(b'{' | b'[') => {
                // The closers still owed, innermost last — a heap stack, so nesting depth costs no recursion.
                let mut owed = Vec::new();
                while let Some(byte) = self.peek() {
                    match byte {
                        b'"' => {
                            if !self.string() {
                                return false;
                            }
                            continue;
                        }
                        b'{' => owed.push(b'}'),
                        b'[' => owed.push(b']'),
                        b'}' | b']' => {
                            if owed.pop() != Some(byte) {
                                return false;
                            }
                            if owed.is_empty() {
                                self.at += 1;
                                return true;
                            }
                        }
                        _ => {}
                    }
                    self.at += 1;
                }
                false
            }
            _ => false,
        }
    }

    /// The scalar here: the maximal run of bytes up to the first delimiter (JSON whitespace, `,`, `}`, `]`, or the end of the bytes),
    /// which must be, whole, a JSON number or `true` / `false` / `null` — else a nested key could pass for a top-level one, or a
    /// malformed token be read by its valid prefix. `None` = malformed (a syntax error).
    fn scalar(&mut self) -> Option<Scalar<'a>> {
        let bytes: &'a [u8] = self.bytes;
        let start = self.at;
        while !matches!(
            self.peek(),
            None | Some(b' ' | b'\t' | b'\n' | b'\r' | b',' | b'}' | b']')
        ) {
            self.at += 1;
        }
        let run = &bytes[start..self.at];
        if matches!(run, b"true" | b"false" | b"null") {
            return Some(Scalar::Literal);
        }
        let mut number = Scan { bytes: run, at: 0 };
        (number.number() && number.at == run.len()).then_some(Scalar::Number(run))
    }

    fn digits(&mut self) -> usize {
        let start = self.at;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.at += 1;
        }
        self.at - start
    }

    /// The JSON number grammar — `-? (0 | [1-9][0-9]*) (. [0-9]+)? ([eE] [+-]? [0-9]+)?` — matched, never parsed, so a number no
    /// decoder can hold (`1e400`, a 400-digit integer) is skipped like any other. Matches a prefix; [`Scan::scalar`] requires the whole
    /// run.
    fn number(&mut self) -> bool {
        let start = self.at;
        self.eat(b'-');
        let whole = match self.peek() {
            Some(b'0') => {
                self.at += 1;
                true
            }
            Some(b'1'..=b'9') => self.digits() > 0,
            _ => false,
        };
        let fraction = !self.eat(b'.') || self.digits() > 0;
        let exponent = !(self.eat(b'e') || self.eat(b'E')) || {
            let _ = self.eat(b'+') || self.eat(b'-');
            self.digits() > 0
        };
        let valid = whole && fraction && exponent;
        if !valid {
            self.at = start;
        }
        valid
    }

    /// Whether the raw string body `raw` (between the quotes) unescapes to `name`, compared as UTF-16 code units — the scanner's own
    /// unescape: every well-formed escape decodes, a lone surrogate code unit included. `None` = a malformed escape or a raw control
    /// character (a syntax error).
    fn key_is(raw: &[u8], name: &str) -> Option<bool> {
        let mut units = Vec::with_capacity(raw.len());
        let mut at = 0;
        while let Some(&byte) = raw.get(at) {
            at += 1;
            let unit = match byte {
                0x00..=0x1f => return None,
                b'\\' => {
                    let escaped = *raw.get(at)?;
                    at += 1;
                    match escaped {
                        b'"' | b'\\' | b'/' => u16::from(escaped),
                        b'b' => 0x08,
                        b'f' => 0x0c,
                        b'n' => 0x0a,
                        b'r' => 0x0d,
                        b't' => 0x09,
                        b'u' => {
                            let hex = raw.get(at..at + 4)?;
                            // `from_str_radix` alone would take a sign.
                            if !hex.iter().all(u8::is_ascii_hexdigit) {
                                return None;
                            }
                            at += 4;
                            u16::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?
                        }
                        _ => return None,
                    }
                }
                // A non-ASCII byte can never match an ASCII name; it stands as a unit no name holds.
                0x80..=0xff => u16::MAX,
                ascii => u16::from(ascii),
            };
            units.push(unit);
        }
        Some(units.iter().copied().eq(name.encode_utf16()))
    }
}

/// The document a write puts on disk — `base` = the usable file's top-level object (other keys kept), else a new one; `$version` and
/// `bindings` are set here.
pub(super) fn envelope(base: Option<Map<String, Value>>, rows: Vec<Value>) -> Map<String, Value> {
    let mut doc = base.unwrap_or_default();
    doc.insert(VERSION_KEY.to_string(), Value::from(VERSION));
    doc.insert(BINDINGS_KEY.to_string(), Value::Array(rows));
    doc
}

/// The exact bytes a write puts on disk — pretty JSON and a final newline, since people edit the file by hand too.
pub(super) fn render(doc: &Map<String, Value>) -> io::Result<String> {
    let mut text = serde_json::to_string_pretty(doc)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    text.push('\n');
    Ok(text)
}

#[cfg(test)]
pub(super) mod fake {
    use std::collections::VecDeque;
    use std::io;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex, MutexGuard};

    use engram_dashboard_base::file::WriteOutcome;

    use super::{read_bounded, KeybindingsFiles, Read, MAX_BYTES};

    /// Runs once inside `replace`, after the temp file is "synced" and before `skip` is asked — the store seam's hook for a change
    /// landing between the two.
    pub type BeforeRename = Box<dyn FnOnce(&mut Disk) + Send>;

    const STAGED: &str = "memory.corrupt.staged";

    #[derive(Default)]
    pub struct Disk {
        pub bytes: Option<Vec<u8>>,
        pub fail_read: bool,
        pub fail_write: bool,
        pub fail_rename: bool,
        pub fail_stage: bool,
        pub fail_commit: bool,
        /// `replace` answers `Skipped` without asking `skip` — a seam that breaks its contract.
        pub skip_without_asking: bool,
        pub writes: usize,
        /// Temp files removed because `skip` held the rename or the rename failed.
        pub discarded: usize,
        pub corrupt: Option<Vec<u8>>,
        /// The staged recovery copy, until it is committed or discarded.
        pub staged: Option<Vec<u8>>,
        pub copies: usize,
        pub staged_discarded: usize,
        pub before_rename: Option<BeforeRename>,
        /// One entry per busy rename: the rename fails on a lock, the hook runs, and `skip` is asked again (base `file`'s retry).
        pub busy_renames: VecDeque<BeforeRename>,
    }

    #[derive(Clone, Default)]
    pub struct MemFiles(Arc<Mutex<Disk>>);

    impl MemFiles {
        pub fn with_text(text: &str) -> Self {
            Self::with_bytes(text.as_bytes())
        }

        pub fn with_bytes(bytes: &[u8]) -> Self {
            let files = Self::default();
            files.disk().bytes = Some(bytes.to_vec());
            files
        }

        pub fn disk(&self) -> MutexGuard<'_, Disk> {
            self.0.lock().unwrap()
        }

        pub fn bytes(&self) -> Option<Vec<u8>> {
            self.disk().bytes.clone()
        }

        pub fn set_text(&self, text: &str) {
            self.disk().bytes = Some(text.as_bytes().to_vec());
        }

        pub fn json(&self) -> serde_json::Value {
            serde_json::from_slice(&self.bytes().expect("the file must exist")).expect("JSON")
        }

        pub fn before_rename(&self, hook: impl FnOnce(&mut Disk) + Send + 'static) {
            self.disk().before_rename = Some(Box::new(hook));
        }

        pub fn busy_rename(&self, hook: impl FnOnce(&mut Disk) + Send + 'static) {
            self.disk().busy_renames.push_back(Box::new(hook));
        }
    }

    impl KeybindingsFiles for MemFiles {
        fn read(&self) -> Read {
            let disk = self.disk();
            if disk.fail_read {
                return Read::Failed(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "fake read failure",
                ));
            }
            match &disk.bytes {
                None => Read::Missing,
                Some(bytes) => match read_bounded(&bytes[..], MAX_BYTES) {
                    Ok(Some(bytes)) => Read::Bytes(bytes),
                    Ok(None) => Read::Overflow,
                    Err(e) => Read::Failed(e),
                },
            }
        }

        fn replace(&self, text: &[u8], skip: &dyn Fn() -> bool) -> io::Result<WriteOutcome> {
            let hook = {
                let mut disk = self.disk();
                if disk.fail_write {
                    return Err(io::Error::other("fake temp write failure"));
                }
                if disk.skip_without_asking {
                    disk.discarded += 1;
                    return Ok(WriteOutcome::Skipped);
                }
                disk.before_rename.take()
            };
            if let Some(hook) = hook {
                hook(&mut self.disk());
            }
            // `skip` reads the file again, so the disk lock is not held while asking it.
            loop {
                if skip() {
                    self.disk().discarded += 1;
                    return Ok(WriteOutcome::Skipped);
                }
                let busy = self.disk().busy_renames.pop_front();
                match busy {
                    Some(hook) => hook(&mut self.disk()),
                    None => break,
                }
            }
            let mut disk = self.disk();
            if disk.fail_rename {
                disk.discarded += 1;
                return Err(io::Error::other("fake rename failure"));
            }
            disk.bytes = Some(text.to_vec());
            disk.writes += 1;
            Ok(WriteOutcome::Written)
        }

        fn stage_recovery_copy(&self, bytes: &[u8]) -> io::Result<PathBuf> {
            let mut disk = self.disk();
            if disk.fail_stage {
                return Err(io::Error::other("fake stage failure"));
            }
            disk.staged = Some(bytes.to_vec());
            Ok(PathBuf::from(STAGED))
        }

        fn commit_recovery_copy(&self, staged: &Path) -> io::Result<PathBuf> {
            assert_eq!(staged, Path::new(STAGED));
            let mut disk = self.disk();
            if disk.fail_commit {
                return Err(io::Error::other("fake commit failure"));
            }
            disk.corrupt = disk.staged.take();
            disk.copies += 1;
            Ok(PathBuf::from("memory.corrupt"))
        }

        fn discard_recovery_copy(&self, staged: &Path) -> io::Result<()> {
            assert_eq!(staged, Path::new(STAGED));
            let mut disk = self.disk();
            disk.staged = None;
            disk.staged_discarded += 1;
            Ok(())
        }

        fn origin(&self) -> String {
            "memory".to_string()
        }
    }
}
