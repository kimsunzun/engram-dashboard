//! Unpacking the verified Node.js archive into a staging folder (ADR-0469): a zip or a tar.gz, the format named by the host
//! lock's file name, with the archive's single top folder stripped.
//!
//! Refused before anything is written outside the archive's own files and folders:
//! - an entry path or link target that is absolute, holds a non-ASCII character, a `\`, an empty segment, `.` or `..`,
//!   or a segment the store's portable-name rule refuses, and an entry outside the single top folder;
//! - a symbolic link whose target leaves the staging folder or passes through another link of the archive, a hard link to
//!   anything but a regular file of the archive, and in a zip any symbolic link (the Node.js Windows zips hold none);
//! - device, FIFO and other special tar entries;
//! - an entry under a path the archive makes a link, and a link at a path another entry also takes (letter case folded).
//!
//! Every link is created after every file and folder, so no write goes through one; and before each file, folder or link
//! is created, neither `staging` nor any folder between it and the new path may already be a link on disk (defence in
//! depth). A cancel is checked
//! right before every create, write chunk, link and folder, and before the success return.
//!
//! Caller's part: `staging` is an empty folder only this unpack writes to, and the caller removes it after an error, which
//! can leave it half filled.
// ADR-0469

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Seek};
use std::path::{Path, PathBuf};

use flate2::read::GzDecoder;
use tar::EntryType;

use super::cancel::Cancel;
use super::lock::{is_portable_segment, shown};

/// The archive formats the host lock may name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveFormat {
    Zip,
    TarGz,
}

impl ArchiveFormat {
    /// From the file name's ending: `.zip` or `.tar.gz`; anything else is `None`.
    pub fn of_file(name: &str) -> Option<ArchiveFormat> {
        if name.ends_with(".zip") {
            Some(ArchiveFormat::Zip)
        } else if name.ends_with(".tar.gz") {
            Some(ArchiveFormat::TarGz)
        } else {
            None
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum UnpackError {
    /// `entry` is the archive's path for it through `shown`.
    #[error("archive entry {entry:?} refused: {why}")]
    Refused { entry: String, why: &'static str },
    /// Only the error's kind is kept: the tar crate's I/O messages quote archive entry names and local paths.
    #[error("{what}: {kind}")]
    Io {
        what: &'static str,
        kind: io::ErrorKind,
    },
    #[error("not a readable zip archive")]
    Zip,
    #[error("cancelled")]
    Cancelled,
}

pub fn unpack(
    format: ArchiveFormat,
    archive: &Path,
    staging: &Path,
    cancel: &Cancel,
) -> Result<(), UnpackError> {
    match format {
        ArchiveFormat::Zip => unpack_zip(archive, staging, cancel),
        ArchiveFormat::TarGz => unpack_tar_gz(archive, staging, cancel),
    }
}

pub fn unpack_zip(archive: &Path, staging: &Path, cancel: &Cancel) -> Result<(), UnpackError> {
    go_on(cancel)?;
    let file = File::open(archive).map_err(io_error("open the archive"))?;
    unpack_zip_from(BufReader::new(file), staging, cancel)
}

fn unpack_zip_from(
    source: impl Read + Seek,
    staging: &Path,
    cancel: &Cancel,
) -> Result<(), UnpackError> {
    let mut zip = zip::ZipArchive::new(source).map_err(|_| UnpackError::Zip)?;
    let mut tree = Tree::new(staging, cancel);
    for index in 0..zip.len() {
        go_on(cancel)?;
        let mut entry = zip.by_index(index).map_err(|_| UnpackError::Zip)?;
        let raw = entry.name().map_err(|_| UnpackError::Zip)?.into_owned();
        if entry.is_symlink() {
            return Err(refused(
                &raw,
                "is a symbolic link; a zip is unpacked without links",
            ));
        }
        if entry.is_dir() {
            tree.add_dir(&raw)?;
            continue;
        }
        let dest = tree.add_file(&raw)?;
        go_on(cancel)?;
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&dest)
            .map_err(io_error("create a file"))?;
        copy_entry(&mut entry, &mut out, cancel)?;
    }
    go_on(cancel)
}

/// Copies one entry's content in the chunks `io::copy` reads, checking the cancel before each and once more at the end:
/// a cancel that arrived during the read that met the end must not count as a finished entry.
fn copy_entry(
    source: &mut impl Read,
    out: &mut impl io::Write,
    cancel: &Cancel,
) -> Result<(), UnpackError> {
    io::copy(&mut Cancellable::new(source, cancel), out)
        .map_err(io_or_cancel(cancel, "write a file"))?;
    go_on(cancel)
}

/// `Cancelled` once the cancel is set — the check that precedes every create, write, link and the success return.
fn go_on(cancel: &Cancel) -> Result<(), UnpackError> {
    if cancel.is_cancelled() {
        Err(UnpackError::Cancelled)
    } else {
        Ok(())
    }
}

pub fn unpack_tar_gz(archive: &Path, staging: &Path, cancel: &Cancel) -> Result<(), UnpackError> {
    unpack_tar_gz_from(|| File::open(archive).map(BufReader::new), staging, cancel)
}

/// `open` is called once per pass (twice when the archive has symbolic links).
fn unpack_tar_gz_from<R: Read>(
    open: impl Fn() -> io::Result<R>,
    staging: &Path,
    cancel: &Cancel,
) -> Result<(), UnpackError> {
    let read_error = io_or_cancel(cancel, "read the archive");
    let mut tree = Tree::new(staging, cancel);
    let mut symlinks = HashMap::new();
    let mut tar = open_tar(&open, cancel)?;
    for (index, entry) in tar.entries().map_err(&read_error)?.enumerate() {
        go_on(cancel)?;
        let mut entry = entry.map_err(&read_error)?;
        let raw = utf8(&entry.path_bytes())?;
        match entry.header().entry_type() {
            EntryType::Regular | EntryType::Continuous => {
                let dest = tree.add_file(&raw)?;
                go_on(cancel)?;
                // tar's own unpack keeps the mode bits (the executable bit of `bin/node`); the path is ours, checked above.
                //   It reads the content through `Cancellable`, so a cancel ends it between chunks.
                entry
                    .unpack(&dest)
                    .map_err(io_or_cancel(cancel, "write a file"))?;
            }
            EntryType::Directory => tree.add_dir(&raw)?,
            EntryType::Symlink => {
                let target = link_name(&entry, &raw)?;
                tree.add_link(&raw, Link::Symbolic(target.clone()))?;
                symlinks.insert(index, target);
            }
            EntryType::Link => {
                let target = link_name(&entry, &raw)?;
                let target = match tree.split(&target) {
                    Ok(Some(path)) => path,
                    Ok(None) | Err(_) => {
                        return Err(refused(
                            &raw,
                            "is a hard link to a path outside the archive's files",
                        ))
                    }
                };
                tree.add_link(&raw, Link::Hard(target))?;
            }
            // A pax global header: metadata for the entries after it, not an entry.
            EntryType::XGlobalHeader => {}
            _ => return Err(refused(&raw, "is a device, FIFO or other special entry")),
        }
    }
    tree.check_links()?;
    tree.create_hard_links()?;
    if symlinks.is_empty() {
        return go_on(cancel);
    }
    // A second pass creates the symbolic links: tar's unpack makes them on each OS, and only now, after every file and
    //   folder, can none be written through.
    let mut tar = open_tar(&open, cancel)?;
    for (index, entry) in tar.entries().map_err(&read_error)?.enumerate() {
        go_on(cancel)?;
        let Some(target) = symlinks.remove(&index) else {
            continue;
        };
        let mut entry = entry.map_err(&read_error)?;
        let raw = utf8(&entry.path_bytes())?;
        if entry.header().entry_type() != EntryType::Symlink || link_name(&entry, &raw)? != target {
            return Err(refused(&raw, "changed between the two passes"));
        }
        let dest = tree.dest(&raw)?;
        go_on(cancel)?;
        entry
            .unpack(&dest)
            .map_err(io_or_cancel(cancel, "create a symbolic link"))?;
    }
    go_on(cancel)
}

fn open_tar<'a, R: Read>(
    open: &impl Fn() -> io::Result<R>,
    cancel: &'a Cancel,
) -> Result<tar::Archive<Cancellable<'a, GzDecoder<R>>>, UnpackError> {
    go_on(cancel)?;
    let source = open().map_err(io_error("open the archive"))?;
    let mut tar = tar::Archive::new(Cancellable::new(GzDecoder::new(source), cancel));
    tar.set_overwrite(false);
    tar.set_preserve_permissions(false);
    tar.set_unpack_xattrs(false);
    Ok(tar)
}

fn link_name<R: io::Read>(entry: &tar::Entry<'_, R>, raw: &str) -> Result<String, UnpackError> {
    match entry.link_name_bytes() {
        Some(bytes) => utf8(&bytes),
        None => Err(refused(raw, "is a link without a target")),
    }
}

fn utf8(bytes: &[u8]) -> Result<String, UnpackError> {
    String::from_utf8(bytes.to_vec()).map_err(|_| UnpackError::Refused {
        entry: "(not shown)".into(),
        why: "has a name that is not UTF-8",
    })
}

fn refused(raw: &str, why: &'static str) -> UnpackError {
    UnpackError::Refused {
        entry: shown(raw),
        why,
    }
}

fn io_error(what: &'static str) -> impl Fn(io::Error) -> UnpackError {
    move |source| UnpackError::Io {
        what,
        kind: source.kind(),
    }
}

/// An I/O error, or `Cancelled` when the error came from [`Cancellable`].
fn io_or_cancel<'a>(
    cancel: &'a Cancel,
    what: &'static str,
) -> impl Fn(io::Error) -> UnpackError + 'a {
    move |source| {
        if cancel.is_cancelled() {
            UnpackError::Cancelled
        } else {
            UnpackError::Io {
                what,
                kind: source.kind(),
            }
        }
    }
}

/// A reader that fails once the cancel is set, checked before each read — the chunks `io::copy` and tar ask for are
/// at most a few KiB, so a cancel ends a long entry within one chunk.
struct Cancellable<'a, R> {
    inner: R,
    cancel: &'a Cancel,
}

impl<'a, R> Cancellable<'a, R> {
    fn new(inner: R, cancel: &'a Cancel) -> Cancellable<'a, R> {
        Cancellable { inner, cancel }
    }
}

impl<R: Read> Read for Cancellable<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.cancel.is_cancelled() {
            return Err(io::Error::other("cancelled"));
        }
        self.inner.read(buf)
    }
}

#[derive(Clone, PartialEq, Eq)]
enum Link {
    /// The target as the archive writes it, relative to the link's folder.
    Symbolic(String),
    /// The target's path after the strip, `/`-separated.
    Hard(String),
}

#[derive(Clone, PartialEq, Eq)]
enum Kind {
    Dir,
    File,
    Link(Link),
}

/// What the archive put where, by path after the strip (`/`-separated), and the single top folder.
struct Tree<'a> {
    staging: PathBuf,
    cancel: &'a Cancel,
    top: Option<String>,
    entries: HashMap<String, Kind>,
    /// The raw archive path of each link, for its error.
    link_names: HashMap<String, String>,
}

impl<'a> Tree<'a> {
    fn new(staging: &Path, cancel: &'a Cancel) -> Tree<'a> {
        Tree {
            staging: staging.to_owned(),
            cancel,
            top: None,
            entries: HashMap::new(),
            link_names: HashMap::new(),
        }
    }

    /// The path after the strip, or `None` for the top folder itself; the first entry fixes the top folder.
    fn split(&mut self, raw: &str) -> Result<Option<String>, &'static str> {
        if raw.contains('\\') {
            return Err("has a '\\'");
        }
        if raw.starts_with('/') {
            return Err("is an absolute path");
        }
        let mut segments = raw.strip_suffix('/').unwrap_or(raw).split('/');
        let first = segments.next().unwrap_or_default();
        check_segment(first)?;
        match &self.top {
            None => self.top = Some(first.to_owned()),
            Some(top) if top == first => {}
            Some(_) => return Err("is outside the archive's single top folder"),
        }
        let rest: Vec<&str> = segments.collect();
        if rest.is_empty() {
            return Ok(None);
        }
        for segment in &rest {
            check_segment(segment)?;
        }
        Ok(Some(rest.join("/")))
    }

    fn add(&mut self, raw: &str, kind: Kind) -> Result<Option<String>, UnpackError> {
        let path = self.split(raw).map_err(|why| refused(raw, why))?;
        let Some(path) = path else {
            return match kind {
                Kind::Dir => Ok(None),
                _ => Err(refused(raw, "is the top folder but not a folder")),
            };
        };
        match self.entries.get(&path) {
            Some(Kind::Dir) if kind == Kind::Dir => return Ok(Some(path)),
            Some(_) => return Err(refused(raw, "appears twice")),
            None => {}
        }
        if let Kind::Link(_) = &kind {
            self.link_names.insert(path.clone(), raw.to_owned());
        }
        self.entries.insert(path.clone(), kind);
        Ok(Some(path))
    }

    fn add_dir(&mut self, raw: &str) -> Result<(), UnpackError> {
        if let Some(path) = self.add(raw, Kind::Dir)? {
            self.no_link_on_disk_above(&format!("{path}/x"))?;
            go_on(self.cancel)?;
            fs::create_dir_all(self.path_of(&path)).map_err(io_error("create a folder"))?;
        }
        Ok(())
    }

    /// Records a regular file and returns where to write it, its folder created.
    fn add_file(&mut self, raw: &str) -> Result<PathBuf, UnpackError> {
        let path = self.add(raw, Kind::File)?;
        let path = path.ok_or_else(|| refused(raw, "is the top folder but not a folder"))?;
        self.prepare(&path)
    }

    fn add_link(&mut self, raw: &str, link: Link) -> Result<(), UnpackError> {
        self.add(raw, Kind::Link(link))?
            .map(|_| ())
            .ok_or_else(|| refused(raw, "is the top folder but not a folder"))
    }

    /// Where an already recorded entry goes, its folder created.
    fn dest(&mut self, raw: &str) -> Result<PathBuf, UnpackError> {
        let path = self
            .split(raw)
            .ok()
            .flatten()
            .filter(|path| self.entries.contains_key(path))
            .ok_or_else(|| refused(raw, "changed between the two passes"))?;
        self.prepare(&path)
    }

    fn prepare(&self, path: &str) -> Result<PathBuf, UnpackError> {
        self.no_link_on_disk_above(path)?;
        let dest = self.path_of(path);
        if let Some(folder) = dest.parent() {
            go_on(self.cancel)?;
            fs::create_dir_all(folder).map_err(io_error("create a folder"))?;
        }
        #[cfg(test)]
        tests::AFTER_PREPARE.with(|hook| {
            if let Some(hook) = &*hook.borrow() {
                hook(path);
            }
        });
        Ok(dest)
    }

    /// Neither `staging` itself nor any folder between it and `path` is a link (a symbolic link or a junction) on disk.
    /// The archive's own links do not exist yet when files are written; this guards against one that does anyway.
    /// Between this check and the create, the caller's contract holds: only this unpack writes into `staging`.
    // ADR-0469
    fn no_link_on_disk_above(&self, path: &str) -> Result<(), UnpackError> {
        let segments: Vec<&str> = path.split('/').collect();
        let mut at = self.staging.clone();
        let folders = std::iter::once(None).chain(
            segments[..segments.len().saturating_sub(1)]
                .iter()
                .map(Some),
        );
        for segment in folders {
            if let Some(segment) = segment {
                at.push(segment);
            }
            match fs::symlink_metadata(&at) {
                Ok(meta) if meta.file_type().is_symlink() => {
                    return Err(refused(path, "is under a link already on disk"))
                }
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
                Err(e) => {
                    return Err(UnpackError::Io {
                        what: "inspect a folder",
                        kind: e.kind(),
                    })
                }
            }
        }
        Ok(())
    }

    fn path_of(&self, path: &str) -> PathBuf {
        path.split('/')
            .fold(self.staging.clone(), |dir, segment| dir.join(segment))
    }

    /// The link rules of the module header, over the whole archive: no entry under a link, no two entries at one
    /// letter-case-folded path when either is a link, each symbolic link's target inside the staging folder without
    /// passing through another link, each hard link to a regular file.
    // ADR-0469
    fn check_links(&self) -> Result<(), UnpackError> {
        let fold = |path: &str| path.to_ascii_lowercase();
        let links: HashSet<String> = self
            .entries
            .iter()
            .filter(|(_, kind)| matches!(kind, Kind::Link(_)))
            .map(|(path, _)| fold(path))
            .collect();
        if links.is_empty() {
            return Ok(());
        }
        let mut seen = HashMap::new();
        let mut ancestors = HashSet::new();
        for path in self.entries.keys() {
            *seen.entry(fold(path)).or_insert(0usize) += 1;
            let mut end = 0;
            while let Some(slash) = path[end..].find('/') {
                end += slash;
                ancestors.insert(fold(&path[..end]));
                end += 1;
            }
        }
        for (path, kind) in &self.entries {
            let Kind::Link(link) = kind else {
                continue;
            };
            let raw = self
                .link_names
                .get(path)
                .map_or(path.as_str(), String::as_str);
            let folded = fold(path);
            if ancestors.contains(&folded) {
                return Err(refused(raw, "is a link with archive entries under it"));
            }
            if seen.get(&folded).copied().unwrap_or(0) > 1 {
                return Err(refused(raw, "is a link at a path another entry also takes"));
            }
            match link {
                Link::Symbolic(target) => {
                    check_symlink_target(path, target, &links).map_err(|why| refused(raw, why))?
                }
                Link::Hard(target) => {
                    if self.entries.get(target) != Some(&Kind::File) {
                        return Err(refused(
                            raw,
                            "is a hard link to something that is not a file of the archive",
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    fn create_hard_links(&self) -> Result<(), UnpackError> {
        for (path, kind) in &self.entries {
            if let Kind::Link(Link::Hard(target)) = kind {
                let dest = self.prepare(path)?;
                go_on(self.cancel)?;
                fs::hard_link(self.path_of(target), dest)
                    .map_err(io_error("create a hard link"))?;
            }
        }
        Ok(())
    }
}

/// One segment of an entry path: not empty, `.` or `..`, and a name every OS creates as written.
fn check_segment(segment: &str) -> Result<(), &'static str> {
    match segment {
        "" => Err("has an empty segment"),
        "." | ".." => Err("leaves or re-enters its folder"),
        // ADR-0469: Node.js archives name only ASCII paths. A non-ASCII name could fold or normalize (É/é, NFC/NFD) to
        //   another entry's folder on a case- or normalization-insensitive file system, which the ASCII case folding of
        //   the link checks would miss.
        s if !s.is_ascii() => Err("has a non-ASCII name"),
        s if !is_portable_segment(s) => Err("has a name some OS cannot create"),
        _ => Ok(()),
    }
}

/// Resolves `target` from the folder of the link at `path`, segment by segment, the way the OS will: it must never climb
/// above the staging folder, and no segment but the last may be a link of the archive — the OS would follow that link,
/// which this lexical walk cannot.
fn check_symlink_target(
    path: &str,
    target: &str,
    links: &HashSet<String>,
) -> Result<(), &'static str> {
    if target.is_empty() {
        return Err("is a symbolic link without a target");
    }
    if !target.is_ascii() {
        return Err("is a symbolic link to a non-ASCII name");
    }
    if target.starts_with('/') || target.contains(['\\', ':']) {
        return Err("is a symbolic link to an absolute path");
    }
    let mut at: Vec<&str> = path.split('/').collect();
    at.pop();
    let segments: Vec<&str> = target.split('/').collect();
    for (i, segment) in segments.iter().enumerate() {
        match *segment {
            "" | "." => continue,
            ".." => {
                if at.pop().is_none() {
                    return Err("is a symbolic link that leaves the staging folder");
                }
            }
            name => {
                if !is_portable_segment(name) {
                    return Err("is a symbolic link to a name some OS cannot create");
                }
                at.push(name);
                let last = segments[i + 1..].iter().all(|s| s.is_empty() || *s == ".");
                if !last && links.contains(&at.join("/").to_ascii_lowercase()) {
                    return Err("is a symbolic link through another link of the archive");
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    type PrepareHook = Box<dyn Fn(&str)>;

    thread_local! {
        /// Called with each path `Tree::prepare` readied, on the thread that prepared it.
        pub(super) static AFTER_PREPARE: std::cell::RefCell<Option<PrepareHook>> =
            const { std::cell::RefCell::new(None) };
    }
    use std::sync::atomic::{AtomicUsize, Ordering};

    use flate2::write::GzEncoder;
    use flate2::Compression;

    struct Scratch {
        root: PathBuf,
        staging: PathBuf,
    }

    impl Scratch {
        fn new(tag: &str) -> Scratch {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let root = std::env::temp_dir().join(format!(
                "engram-unpack-{tag}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let staging = root.join("staging");
            fs::create_dir_all(&staging).expect("staging folder");
            Scratch { root, staging }
        }

        fn archive(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let path = self.root.join(name);
            fs::write(&path, bytes).expect("archive file");
            path
        }

        fn gone(&self, relative: &str) -> bool {
            fs::symlink_metadata(self.root.join(relative))
                .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    enum Entry<'a> {
        Dir(&'a str),
        File(&'a str, &'a [u8]),
        Symlink(&'a str, &'a str),
        Hard(&'a str, &'a str),
        Fifo(&'a str),
    }

    /// Writes the headers byte for byte: `tar::Builder`'s path setters refuse `..` and absolute names.
    fn tar_gz(entries: &[Entry<'_>]) -> Vec<u8> {
        fn raw(field: &mut [u8; 100], text: &str) {
            field.fill(0);
            field[..text.len()].copy_from_slice(text.as_bytes());
        }
        let mut builder = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
        for entry in entries {
            let mut header = tar::Header::new_gnu();
            let (name, kind, data, link): (&str, EntryType, &[u8], Option<&str>) = match entry {
                Entry::Dir(name) => (name, EntryType::Directory, b"", None),
                Entry::File(name, data) => (name, EntryType::Regular, data, None),
                Entry::Symlink(name, target) => (name, EntryType::Symlink, b"", Some(target)),
                Entry::Hard(name, target) => (name, EntryType::Link, b"", Some(target)),
                Entry::Fifo(name) => (name, EntryType::Fifo, b"", None),
            };
            raw(&mut header.as_old_mut().name, name);
            if let Some(link) = link {
                raw(&mut header.as_old_mut().linkname, link);
            }
            header.set_entry_type(kind);
            header.set_size(data.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            builder.append(&header, data).expect("tar entry");
        }
        builder.into_inner().expect("tar").finish().expect("gzip")
    }

    fn zip(entries: &[Entry<'_>]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for entry in entries {
            match entry {
                Entry::Dir(name) => writer.add_directory(*name, options).expect("zip folder"),
                Entry::File(name, data) => {
                    writer.start_file(*name, options).expect("zip file");
                    writer.write_all(data).expect("zip data");
                }
                Entry::Symlink(name, target) => writer
                    .add_symlink(*name, *target, options)
                    .expect("zip link"),
                Entry::Hard(..) | Entry::Fifo(_) => unreachable!("a zip has no such entry"),
            }
        }
        writer.finish().expect("zip").into_inner()
    }

    fn unpack_tar(scratch: &Scratch, entries: &[Entry<'_>]) -> Result<(), UnpackError> {
        let archive = scratch.archive("a.tar.gz", &tar_gz(entries));
        unpack_tar_gz(&archive, &scratch.staging, &Cancel::new())
    }

    fn unpack_zip_of(scratch: &Scratch, entries: &[Entry<'_>]) -> Result<(), UnpackError> {
        let archive = scratch.archive("a.zip", &zip(entries));
        unpack_zip(&archive, &scratch.staging, &Cancel::new())
    }

    fn refusal(result: Result<(), UnpackError>) -> &'static str {
        match result {
            Err(UnpackError::Refused { why, .. }) => why,
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    #[test]
    fn the_format_comes_from_the_file_name() {
        assert_eq!(
            ArchiveFormat::of_file("node-v24.23.0-win-x64.zip"),
            Some(ArchiveFormat::Zip)
        );
        assert_eq!(
            ArchiveFormat::of_file("node-v24.23.0-linux-x64.tar.gz"),
            Some(ArchiveFormat::TarGz)
        );
        assert_eq!(
            ArchiveFormat::of_file("node-v24.23.0-linux-x64.tar.xz"),
            None
        );
    }

    #[test]
    fn a_zip_unpacks_without_its_top_folder() {
        let scratch = Scratch::new("zip");
        unpack_zip_of(
            &scratch,
            &[
                Entry::Dir("top/"),
                Entry::File("top/node.exe", b"node"),
                Entry::File("top/node_modules/npm/bin/npm-cli.js", b"npm"),
            ],
        )
        .expect("unpack");
        assert_eq!(fs::read(scratch.staging.join("node.exe")).unwrap(), b"node");
        assert_eq!(
            fs::read(scratch.staging.join("node_modules/npm/bin/npm-cli.js")).unwrap(),
            b"npm"
        );
        assert!(scratch.gone("staging/top"));
    }

    #[test]
    fn a_tar_gz_unpacks_without_its_top_folder_and_keeps_an_in_tree_hard_link() {
        let scratch = Scratch::new("tar");
        unpack_tar(
            &scratch,
            &[
                Entry::Dir("top/"),
                Entry::File("top/bin/node", b"node"),
                Entry::Hard("top/bin/node-copy", "top/bin/node"),
            ],
        )
        .expect("unpack");
        assert_eq!(fs::read(scratch.staging.join("bin/node")).unwrap(), b"node");
        assert_eq!(
            fs::read(scratch.staging.join("bin/node-copy")).unwrap(),
            b"node"
        );
    }

    #[test]
    fn zip_slip_is_refused() {
        for name in ["top/../../evil.txt", "top/a/../../../evil.txt"] {
            let scratch = Scratch::new("slip");
            let why = refusal(unpack_zip_of(&scratch, &[Entry::File(name, b"x")]));
            assert_eq!(why, "leaves or re-enters its folder", "{name}");
            assert!(
                scratch.gone("evil.txt") && scratch.gone("../evil.txt"),
                "{name}"
            );
        }
        let scratch = Scratch::new("slip-tar");
        let why = refusal(unpack_tar(
            &scratch,
            &[Entry::File("top/../evil.txt", b"x")],
        ));
        assert_eq!(why, "leaves or re-enters its folder");
        assert!(scratch.gone("evil.txt"));
    }

    #[test]
    fn an_absolute_or_drive_path_is_refused() {
        let scratch = Scratch::new("abs");
        assert_eq!(
            refusal(unpack_tar(&scratch, &[Entry::File("/top/evil.txt", b"x")])),
            "is an absolute path"
        );
        let scratch = Scratch::new("abs-zip");
        assert_eq!(
            refusal(unpack_zip_of(
                &scratch,
                &[Entry::File("/top/evil.txt", b"x")]
            )),
            "is an absolute path"
        );
        let scratch = Scratch::new("drive");
        assert_eq!(
            refusal(unpack_zip_of(
                &scratch,
                &[Entry::File("C:/top/evil.txt", b"x")]
            )),
            "has a name some OS cannot create"
        );
        let scratch = Scratch::new("backslash");
        assert_eq!(
            refusal(unpack_zip_of(
                &scratch,
                &[Entry::File("top\\..\\evil.txt", b"x")]
            )),
            "has a '\\'"
        );
    }

    #[test]
    fn an_entry_outside_the_single_top_folder_is_refused() {
        let scratch = Scratch::new("tops");
        let why = refusal(unpack_zip_of(
            &scratch,
            &[
                Entry::File("top/a.txt", b"a"),
                Entry::File("other/b.txt", b"b"),
            ],
        ));
        assert_eq!(why, "is outside the archive's single top folder");
    }

    #[test]
    fn an_escaping_symlink_is_refused_and_not_created() {
        for target in [
            "../outside",
            "sub/../../outside",
            "/etc/passwd",
            "C:/Windows",
        ] {
            let scratch = Scratch::new("symlink");
            let why = refusal(unpack_tar(
                &scratch,
                &[Entry::Dir("top/sub/"), Entry::Symlink("top/link", target)],
            ));
            assert!(why.starts_with("is a symbolic link"), "{target}: {why}");
            assert!(scratch.gone("staging/link"), "{target}");
        }
    }

    #[test]
    fn an_escaping_hard_link_is_refused_and_not_created() {
        for target in [
            "top/../outside",
            "other/file",
            "/etc/passwd",
            "top/missing",
            "top/sub",
        ] {
            let scratch = Scratch::new("hard");
            let why = refusal(unpack_tar(
                &scratch,
                &[
                    Entry::Dir("top/sub/"),
                    Entry::File("top/file", b"f"),
                    Entry::Hard("top/link", target),
                ],
            ));
            assert!(why.starts_with("is a hard link"), "{target}: {why}");
            assert!(scratch.gone("staging/link"), "{target}");
        }
    }

    #[test]
    fn a_file_written_through_an_archive_made_symlink_is_refused() {
        let link_first = [
            Entry::Dir("top/sub/"),
            Entry::Symlink("top/link", "sub"),
            Entry::File("top/link/evil.txt", b"x"),
        ];
        let file_first = [
            Entry::Dir("top/sub/"),
            Entry::File("top/link/evil.txt", b"x"),
            Entry::Symlink("top/link", "sub"),
        ];
        let case_folded = [
            Entry::Dir("top/sub/"),
            Entry::Symlink("top/Link", "sub"),
            Entry::File("top/link/evil.txt", b"x"),
        ];
        for entries in [&link_first[..], &file_first[..], &case_folded[..]] {
            let scratch = Scratch::new("through");
            let why = refusal(unpack_tar(&scratch, entries));
            assert_eq!(why, "is a link with archive entries under it");
            assert!(
                scratch.gone("staging/sub/evil.txt"),
                "nothing reached the link's target"
            );
        }
    }

    #[test]
    fn a_symlink_through_another_link_is_refused() {
        let scratch = Scratch::new("chain");
        let why = refusal(unpack_tar(
            &scratch,
            &[
                Entry::Dir("top/a/b/"),
                Entry::Symlink("top/a/b/up", "../.."),
                Entry::Symlink("top/out", "a/b/up/.."),
            ],
        ));
        assert_eq!(
            why,
            "is a symbolic link through another link of the archive"
        );
    }

    #[test]
    fn a_link_at_the_path_of_another_entry_is_refused() {
        let scratch = Scratch::new("twice");
        let why = refusal(unpack_tar(
            &scratch,
            &[
                Entry::File("top/bin/node", b"n"),
                Entry::Symlink("top/bin/Node", "node"),
            ],
        ));
        assert_eq!(why, "is a link at a path another entry also takes");
    }

    #[test]
    fn a_zip_symlink_and_a_special_tar_entry_are_refused() {
        let scratch = Scratch::new("zip-link");
        let why = refusal(unpack_zip_of(
            &scratch,
            &[Entry::File("top/a", b"a"), Entry::Symlink("top/l", "a")],
        ));
        assert_eq!(why, "is a symbolic link; a zip is unpacked without links");
        let scratch = Scratch::new("fifo");
        let why = refusal(unpack_tar(&scratch, &[Entry::Fifo("top/pipe")]));
        assert_eq!(why, "is a device, FIFO or other special entry");
    }

    #[test]
    fn an_in_tree_symlink_is_kept_from_a_tar() {
        let scratch = Scratch::new("in-tree");
        // A symbolic link on Windows needs developer mode or the privilege; where neither is there, nothing can be checked.
        #[allow(deprecated)]
        if let Err(e) = fs::soft_link("missing-target", scratch.root.join("probe")) {
            eprintln!("cannot create a symbolic link here, skipping: {e}");
            return;
        }
        unpack_tar(
            &scratch,
            &[
                Entry::File("top/lib/cli.js", b"cli"),
                Entry::Symlink("top/bin/npm", "../lib/cli.js"),
            ],
        )
        .expect("unpack");
        assert_eq!(
            fs::read_link(scratch.staging.join("bin/npm")).expect("a link"),
            Path::new("../lib/cli.js")
        );
    }

    #[test]
    fn a_non_ascii_alias_pair_or_link_target_is_refused() {
        let scratch = Scratch::new("non-ascii");
        let why = refusal(unpack_tar(
            &scratch,
            &[
                Entry::Dir("top/sub/"),
                Entry::Symlink("top/\u{c9}", "sub"),
                Entry::File("top/\u{e9}/evil.txt", b"x"),
            ],
        ));
        assert_eq!(why, "has a non-ASCII name");
        let scratch = Scratch::new("non-ascii-target");
        let why = refusal(unpack_tar(
            &scratch,
            &[
                Entry::Dir("top/sub/"),
                Entry::Symlink("top/link", "s\u{fc}b"),
            ],
        ));
        assert_eq!(why, "is a symbolic link to a non-ASCII name");
        let scratch = Scratch::new("non-ascii-zip");
        let why = refusal(unpack_zip_of(
            &scratch,
            &[Entry::File("top/caf\u{e9}.txt", b"x")],
        ));
        assert_eq!(why, "has a non-ASCII name");
    }

    #[test]
    fn a_link_already_on_disk_under_staging_is_not_written_through() {
        let scratch = Scratch::new("on-disk");
        let outside = scratch.root.join("outside");
        fs::create_dir(&outside).expect("outside folder");
        // A junction on Windows (no privilege needed), a symbolic link elsewhere.
        engram_dashboard_platform::fs::link_dir(&outside, &scratch.staging.join("pre"))
            .expect("a folder link");
        let why = refusal(unpack_tar(
            &scratch,
            &[Entry::File("top/pre/evil.txt", b"x")],
        ));
        assert_eq!(why, "is under a link already on disk");
        let why = refusal(unpack_zip_of(&scratch, &[Entry::Dir("top/pre/deeper/")]));
        assert_eq!(why, "is under a link already on disk");
        assert!(
            fs::read_dir(&outside).unwrap().next().is_none(),
            "nothing written outside"
        );
    }

    /// Passes `inner` through and sets `cancel` once `after` bytes have been read — a cancel in the middle of an entry.
    struct CancelAfter<R> {
        inner: R,
        cancel: Cancel,
        after: usize,
        read: usize,
    }

    impl<R: Read> Read for CancelAfter<R> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = self.inner.read(buf)?;
            self.read += n;
            if self.read >= self.after {
                self.cancel.cancel();
            }
            Ok(n)
        }
    }

    impl<R: Seek> Seek for CancelAfter<R> {
        fn seek(&mut self, pos: io::SeekFrom) -> io::Result<u64> {
            self.inner.seek(pos)
        }
    }

    const BIG: usize = 1024 * 1024;

    #[test]
    fn cancel_in_the_middle_of_a_large_zip_entry_ends_it() {
        let scratch = Scratch::new("cancel-zip-entry");
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        writer.start_file("top/big", stored).expect("zip file");
        writer.write_all(&vec![7u8; BIG]).expect("zip data");
        let bytes = writer.finish().expect("zip").into_inner();
        let cancel = Cancel::new();
        // The central directory is read first and is small; half the entry in, the cancel is set.
        let source = CancelAfter {
            inner: Cursor::new(bytes),
            cancel: cancel.clone(),
            after: BIG / 2,
            read: 0,
        };
        assert!(matches!(
            unpack_zip_from(source, &scratch.staging, &cancel),
            Err(UnpackError::Cancelled)
        ));
        let written = fs::metadata(scratch.staging.join("big")).map_or(0, |m| m.len());
        assert!(written < BIG as u64, "the entry stopped early: {written}");
    }

    #[test]
    fn cancel_in_the_middle_of_a_large_tar_entry_ends_it() {
        let scratch = Scratch::new("cancel-tar-entry");
        let mut builder = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::none()));
        let mut header = tar::Header::new_gnu();
        header.set_path("top/big").expect("path");
        header.set_size(BIG as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append(&header, &vec![7u8; BIG][..])
            .expect("tar entry");
        let bytes = builder.into_inner().expect("tar").finish().expect("gzip");
        let cancel = Cancel::new();
        let open = || {
            Ok(CancelAfter {
                inner: Cursor::new(bytes.clone()),
                cancel: cancel.clone(),
                after: BIG / 2,
                read: 0,
            })
        };
        assert!(matches!(
            unpack_tar_gz_from(open, &scratch.staging, &cancel),
            Err(UnpackError::Cancelled)
        ));
        let written = fs::metadata(scratch.staging.join("big")).map_or(0, |m| m.len());
        assert!(written < BIG as u64, "the entry stopped early: {written}");
    }

    #[test]
    fn a_cancel_during_the_read_that_ends_an_entry_is_not_a_finished_entry() {
        /// Gives its bytes, then sets the cancel in the same read that reports the end.
        struct CancelAtEnd<'a> {
            bytes: &'a [u8],
            cancel: Cancel,
        }
        impl Read for CancelAtEnd<'_> {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                let n = self.bytes.read(buf)?;
                if n == 0 {
                    self.cancel.cancel();
                }
                Ok(n)
            }
        }
        let cancel = Cancel::new();
        let mut source = CancelAtEnd {
            bytes: b"content",
            cancel: cancel.clone(),
        };
        let mut out = Vec::new();
        assert!(matches!(
            copy_entry(&mut source, &mut out, &cancel),
            Err(UnpackError::Cancelled)
        ));
    }

    /// Cancels when `prepare` has readied `at` — inside the preparation of the operation under test, so only the check
    /// between that preparation and the operation itself can stop it.
    fn cancel_when_prepared(at: &'static str, cancel: &Cancel) -> HookGuard {
        let cancel = cancel.clone();
        AFTER_PREPARE.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move |path: &str| {
                if path == at {
                    cancel.cancel();
                }
            }))
        });
        HookGuard
    }

    struct HookGuard;

    impl Drop for HookGuard {
        fn drop(&mut self) {
            AFTER_PREPARE.with(|hook| *hook.borrow_mut() = None);
        }
    }

    #[test]
    fn a_cancel_while_a_hard_link_is_prepared_creates_no_link() {
        let scratch = Scratch::new("cancel-hard");
        let cancel = Cancel::new();
        let _hook = cancel_when_prepared("hard", &cancel);
        let archive = scratch.archive(
            "a.tar.gz",
            &tar_gz(&[
                Entry::File("top/file", b"f"),
                Entry::Hard("top/hard", "top/file"),
            ]),
        );
        assert!(matches!(
            unpack_tar_gz(&archive, &scratch.staging, &cancel),
            Err(UnpackError::Cancelled)
        ));
        assert!(scratch.gone("staging/hard"));
    }

    #[test]
    fn a_cancel_while_a_symbolic_link_is_prepared_creates_no_link() {
        let scratch = Scratch::new("cancel-symlink");
        let cancel = Cancel::new();
        let _hook = cancel_when_prepared("l", &cancel);
        let archive = scratch.archive(
            "a.tar.gz",
            &tar_gz(&[Entry::File("top/a", b"a"), Entry::Symlink("top/l", "a")]),
        );
        assert!(matches!(
            unpack_tar_gz(&archive, &scratch.staging, &cancel),
            Err(UnpackError::Cancelled)
        ));
        assert!(scratch.gone("staging/l"));
    }

    #[test]
    fn a_cancel_while_a_file_is_prepared_creates_no_file() {
        let scratch = Scratch::new("cancel-file");
        let cancel = Cancel::new();
        let _hook = cancel_when_prepared("dir/a", &cancel);
        let archive = scratch.archive("a.zip", &zip(&[Entry::File("top/dir/a", b"a")]));
        assert!(matches!(
            unpack_zip(&archive, &scratch.staging, &cancel),
            Err(UnpackError::Cancelled)
        ));
        assert!(scratch.gone("staging/dir/a"));
        let scratch = Scratch::new("cancel-tar-file");
        let cancel = Cancel::new();
        let _hook = cancel_when_prepared("dir/a", &cancel);
        let archive = scratch.archive("a.tar.gz", &tar_gz(&[Entry::File("top/dir/a", b"a")]));
        assert!(matches!(
            unpack_tar_gz(&archive, &scratch.staging, &cancel),
            Err(UnpackError::Cancelled)
        ));
        assert!(scratch.gone("staging/dir/a"));
    }

    #[test]
    fn a_staging_folder_that_is_itself_a_link_is_refused() {
        let scratch = Scratch::new("staging-link");
        let empty = scratch.root.join("empty");
        fs::create_dir(&empty).expect("empty folder");
        let linked = scratch.root.join("linked-staging");
        // A junction on Windows (no privilege needed), a symbolic link elsewhere.
        engram_dashboard_platform::fs::link_dir(&empty, &linked).expect("a folder link");
        let archive = scratch.archive("a.zip", &zip(&[Entry::File("top/a.txt", b"a")]));
        let why = refusal(unpack_zip(&archive, &linked, &Cancel::new()));
        assert_eq!(why, "is under a link already on disk");
        assert!(
            fs::read_dir(&empty).unwrap().next().is_none(),
            "nothing written through it"
        );
    }

    #[test]
    fn a_cancelled_unpack_writes_nothing() {
        let scratch = Scratch::new("cancel");
        let archive = scratch.archive("a.zip", &zip(&[Entry::File("top/a", b"a")]));
        let cancel = Cancel::new();
        cancel.cancel();
        assert!(matches!(
            unpack_zip(&archive, &scratch.staging, &cancel),
            Err(UnpackError::Cancelled)
        ));
        assert!(scratch.gone("staging/a"));
    }
}
