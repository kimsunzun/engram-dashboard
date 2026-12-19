//! The built-in copy: the shipped originals (the distribution's `defaults\` folder) are copied into one editable copy
//! (the folder of the mount `built-in`), and a digest record kept in the daemon state folder says what Engram last put
//! at each path ([`sync`] — run by the daemon at every start, before the library service is made).
//!
//! - **One identity per shipped file**: its path inside the shipped folder, which is its path inside the mount and the
//!   key of its record entry (`presets/default.yaml`).
//! - **The record** ([`DIGEST_RECORD_FILE`]): per path, the lowercase-hex SHA-256 of the shipped bytes Engram last put
//!   there, or `null` = the user's file, never replaced on its own. Entries are kept for good: a recorded path missing
//!   from the copy is one the user deleted (the tombstone), and a path the current release no longer ships keeps its
//!   entry, so a later release that ships it again does not bring a deleted file back.
//! - **Never blocks** (ADR-0361 decision 2): no shipped folder, one that cannot be read, a file that cannot be read or
//!   written, or a record that cannot be read logs one line each and the sync goes on with what it can; the next start
//!   runs it again. Each file is written whole (an atomic write) and the record once, after the files.
//! - **Known limits** (T-222): a sync stopped part-way is not repaired as one step — each file is whole and one equal to
//!   the shipped bytes is recorded at the next start (rule 1); a record that cannot be read brings deleted shipped files
//!   back; a user edit whose bytes equal a later release's shipped file is recorded as untouched (rule 1 cannot tell them
//!   apart).
// ADR-0361
// ADR-0515
// ADR-0520

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use engram_dashboard_agent::launch::escape_controls;
use engram_dashboard_agent::persistence::LOAD_HOOKS;
use engram_dashboard_base::file::{
    self, copy_aside, write_atomic, Claim, Loaded, Parsed, Spec, WritePolicy,
};
use serde_json::{json, Map, Value};

use crate::launch::sha256_hex;
use crate::mounts::MountPath;
use crate::store::OS_HOOKS;

/// The digest record's file name, joined onto the daemon state folder (ADR-0264 decision 4: a file name one store uses
/// belongs to that store).
pub const DIGEST_RECORD_FILE: &str = "built-in-digests.json";

const SPEC: Spec = Spec {
    version_key: "schema_version",
    current: 1,
    cap: 1024 * 1024,
    shape,
};

/// The record's entries: path inside the mount → the digest Engram last put there, `None` = the user's file.
type Entries = BTreeMap<String, Option<String>>;

fn shape(_version: u64, doc: &Map<String, Value>) -> Result<(), String> {
    entries_of(doc).map(drop)
}

/// The entries of a record document; anything but an object of path → hex string or `null` is corrupt.
fn entries_of(doc: &Map<String, Value>) -> Result<Entries, String> {
    let Some(Value::Object(files)) = doc.get("files") else {
        return Err("`files` is not an object".to_owned());
    };
    files
        .iter()
        .map(|(path, digest)| {
            MountPath::parse(path).map_err(|why| format!("entry {path:?}: {why}"))?;
            match digest {
                Value::Null => Ok((path.clone(), None)),
                Value::String(hex) => Ok((path.clone(), Some(hex.clone()))),
                _ => Err(format!("entry {path:?} is neither a digest nor null")),
            }
        })
        .collect()
}

/// One shipped file: its path inside the shipped folder (`/`-separated), its bytes and their digest.
struct Shipped {
    path: String,
    bytes: Vec<u8>,
    digest: String,
}

/// Brings the copy folder `copy` up to the shipped folder `shipped` (`None` = none could be found) by the record
/// under `state_dir` (module header). Per shipped file, the first rule that matches:
///
/// 1. the copy's bytes equal the shipped bytes → untouched; recorded with their digest;
/// 2. missing from the copy and recorded → stays deleted;
/// 3. missing and not recorded → copied in, then recorded;
/// 4. present and not recorded → kept as the user's (recorded `null`);
/// 5. present and its digest is the one recorded → replaced by the shipped bytes, then recorded;
/// 6. otherwise → kept (edited).
///
/// No copy folder at all is a first copy of every shipped file under a fresh record. Never fails.
// ADR-0515 decision 3
// ADR-0520 decision 5
pub fn sync(shipped: Option<&Path>, copy: &Path, state_dir: &Path) {
    let Some(shipped) = shipped else {
        tracing::warn!("no shipped defaults folder; built-in copy not synced");
        return;
    };
    let files = match shipped_files(shipped) {
        Ok(files) => files,
        Err(e) => {
            tracing::warn!(dir = ?shipped, "shipped defaults unreadable; built-in copy not synced: {e}");
            return;
        }
    };
    let record = state_dir.join(DIGEST_RECORD_FILE);
    let fresh = match std::fs::symlink_metadata(copy) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => true,
        _ => false,
    };
    let loaded = file::load(&record, &SPEC, LOAD_HOOKS);
    let (mut entries, claim) = match (&loaded, fresh) {
        (Loaded::Parsed(Parsed::Usable { doc, .. }), false) => (
            entries_of(doc).expect("the shape check read these entries"),
            Claim::Adopted,
        ),
        (Loaded::Parsed(Parsed::Usable { .. }), true) => (Entries::new(), Claim::Adopted),
        (Loaded::Missing, _) => (Entries::new(), Claim::NotYet),
        (Loaded::Parsed(Parsed::Unusable(why)), _) => {
            tracing::warn!(path = ?record, "built-in digest record corrupt; syncing as with none: {why}");
            (Entries::new(), Claim::NotYet)
        }
        (Loaded::Parsed(Parsed::Newer { found }), _) => {
            tracing::warn!(path = ?record, found, "built-in digest record newer; syncing as with none");
            (Entries::new(), Claim::NotYet)
        }
        (Loaded::Failed(e), _) => {
            tracing::warn!(path = ?record, "built-in digest record unreadable; syncing as with none: {e}");
            (Entries::new(), Claim::NotYet)
        }
    };
    let before = entries.clone();
    for file in &files {
        sync_one(file, copy, &mut entries);
    }
    // A lost copy folder is a reset: the fresh record replaces the old one even when nothing could be copied, so its
    //   tombstones do not keep the next start from copying.
    if entries != before || fresh {
        save(&record, &entries, claim);
    }
}

/// Applies the first matching rule of [`sync`] to `file`, updating its entry.
fn sync_one(file: &Shipped, copy: &Path, entries: &mut Entries) {
    let target = MountPath::parse(&file.path)
        .expect("shipped paths are checked when listed")
        .to_path(copy);
    let recorded = entries.get(&file.path).cloned();
    let replace = match std::fs::read(&target) {
        Ok(bytes) => {
            let digest = sha256_hex(&bytes);
            if digest == file.digest {
                entries.insert(file.path.clone(), Some(digest));
                return;
            }
            match recorded {
                None => {
                    entries.insert(file.path.clone(), None);
                    return;
                }
                Some(Some(last)) if last == digest => true,
                Some(_) => return,
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => match recorded {
            Some(_) => return,
            None => false,
        },
        Err(e) => {
            tracing::warn!(path = ?target, "built-in copy file unreadable; left as it is: {e}");
            return;
        }
    };
    let written = target
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| write_atomic(&target, &file.bytes, OS_HOOKS));
    match written {
        Ok(()) => {
            entries.insert(file.path.clone(), Some(file.digest.clone()));
            tracing::info!(path = %file.path, replaced = replace, "built-in copy file written");
        }
        Err(e) => {
            tracing::warn!(path = ?target, "built-in copy file write failed: {e}");
        }
    }
}

/// Writes the record by the base data-file rules: a corrupt or foreign file is copied aside first; a newer or
/// unreadable one is left alone.
fn save(record: &Path, entries: &Entries, claim: Claim) {
    let files: Map<String, Value> = entries
        .iter()
        .map(|(path, digest)| {
            (
                path.clone(),
                digest.clone().map_or(Value::Null, Value::String),
            )
        })
        .collect();
    let bytes =
        serde_json::to_vec_pretty(&json!({ "schema_version": SPEC.current, "files": files }))
            .expect("a JSON object serializes");
    match file::load(record, &SPEC, OS_HOOKS).write_policy(claim) {
        WritePolicy::Write => {}
        WritePolicy::CopyAsideFirst => match copy_aside(record, OS_HOOKS) {
            Ok(to) => tracing::warn!(to = ?to, "built-in digest record copied aside"),
            Err(e) => {
                tracing::warn!(path = ?record, "built-in digest record not saved; copy aside failed: {e}");
                return;
            }
        },
        WritePolicy::Refuse(why) => {
            tracing::warn!(path = ?record, ?why, "built-in digest record not saved");
            return;
        }
    }
    if let Err(e) = write_atomic(record, &bytes, OS_HOOKS) {
        tracing::warn!(path = ?record, "built-in digest record write failed: {e}");
    }
}

/// Every file below `dir`, by path inside it, in path order. A name the library cannot hold (not UTF-8, or refused by
/// the path rules) and a file that cannot be read are logged and left out; a folder that cannot be listed fails the
/// whole listing.
fn shipped_files(dir: &Path) -> io::Result<Vec<Shipped>> {
    let mut files = Vec::new();
    let mut folders: Vec<(PathBuf, Vec<String>)> = vec![(dir.to_path_buf(), Vec::new())];
    while let Some((folder, names)) = folders.pop() {
        for entry in std::fs::read_dir(&folder)? {
            let entry = entry?;
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                tracing::warn!(path = ?entry.path(), "shipped defaults name not UTF-8; skipped");
                continue;
            };
            let mut path = names.clone();
            path.push(name);
            let kind = entry.file_type()?;
            if kind.is_dir() {
                folders.push((entry.path(), path));
                continue;
            }
            if !kind.is_file() {
                continue;
            }
            let path = path.join("/");
            if let Err(why) = MountPath::parse(&path) {
                tracing::warn!(path = %escape_controls(&path), "shipped defaults name refused; skipped: {why}");
                continue;
            }
            match std::fs::read(entry.path()) {
                Ok(bytes) => {
                    let digest = sha256_hex(&bytes);
                    files.push(Shipped {
                        path,
                        bytes,
                        digest,
                    });
                }
                Err(e) => {
                    tracing::warn!(path = ?entry.path(), "shipped defaults file unreadable; skipped: {e}")
                }
            }
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

/// The built-in files the tests of other modules put in a built-in mount — the shape of the shipped ones.
#[cfg(test)]
pub(crate) mod fixtures {
    use std::fs;

    use tempfile::TempDir;

    use crate::mounts::MountPath;

    pub(crate) const DEFAULT_PRESET: &str = "kind: preset\nversion: 1\ndescription: the default\ninstructions:\n  - built-in/instructions/priming.md\nsettings:\n  - built-in/settings/default.yaml\n";
    pub(crate) const PRIMING: &str = "# Engram\n\nYou run inside Engram.\n";
    pub(crate) const DEFAULT_SETTINGS: &str =
        "kind: settings\nversion: 1\nclaude:\n  env:\n    DISABLE_AUTOUPDATER: \"1\"\n";

    /// Each file's path inside the built-in mount, with the files above.
    pub(crate) const FILES: [(&str, &str); 3] = [
        ("presets/default.yaml", DEFAULT_PRESET),
        ("instructions/priming.md", PRIMING),
        ("settings/default.yaml", DEFAULT_SETTINGS),
    ];

    /// A folder on disk holding `files` (path inside it, text).
    pub(crate) fn folder(files: &[(&str, &str)]) -> TempDir {
        let dir = TempDir::new().unwrap();
        for (rel, text) in files {
            let path = MountPath::parse(rel).unwrap().to_path(dir.path());
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        dir
    }

    /// A folder on disk holding the three [`FILES`].
    pub(crate) fn full() -> TempDir {
        folder(&FILES)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use engram_dashboard_agent::types::MCP_SERVER_NAME;
    use tempfile::TempDir;

    use super::*;
    use crate::backends::{AgentBackends, Backends};
    use crate::catalog::{yaml_item, ItemContent};
    use crate::path::{AssetRef, PresetItem, WellKnown};

    /// A shipped folder, a data folder (the copy is its `built-in`, not made) and a state folder, in one temp folder.
    struct Setup {
        _temp: TempDir,
        shipped: PathBuf,
        copy: PathBuf,
        state: PathBuf,
    }

    impl Setup {
        fn new(shipped: &[(&str, &str)]) -> Self {
            let temp = TempDir::new().unwrap();
            let setup = Setup {
                shipped: temp.path().join("defaults"),
                copy: temp.path().join("data").join("built-in"),
                state: temp.path().join("state"),
                _temp: temp,
            };
            fs::create_dir_all(&setup.state).unwrap();
            setup.ship(shipped);
            setup
        }

        /// Replaces the shipped folder with `files` — a new release.
        fn ship(&self, files: &[(&str, &str)]) {
            if self.shipped.exists() {
                fs::remove_dir_all(&self.shipped).unwrap();
            }
            fs::create_dir_all(&self.shipped).unwrap();
            for (rel, text) in files {
                write(&self.shipped, rel, text);
            }
        }

        fn sync(&self) {
            sync(Some(&self.shipped), &self.copy, &self.state);
        }

        fn copy_text(&self, rel: &str) -> Option<String> {
            fs::read_to_string(MountPath::parse(rel).unwrap().to_path(&self.copy)).ok()
        }

        fn edit(&self, rel: &str, text: &str) {
            write(&self.copy, rel, text);
        }

        fn delete(&self, rel: &str) {
            fs::remove_file(MountPath::parse(rel).unwrap().to_path(&self.copy)).unwrap();
        }

        fn record_path(&self) -> PathBuf {
            self.state.join(DIGEST_RECORD_FILE)
        }

        /// The record's entries, as written.
        fn record(&self) -> Entries {
            let text = fs::read_to_string(self.record_path()).unwrap();
            let Value::Object(doc) = serde_json::from_str(&text).unwrap() else {
                panic!("{text}")
            };
            entries_of(&doc).unwrap()
        }
    }

    fn write(dir: &Path, rel: &str, text: &str) {
        let path = MountPath::parse(rel).unwrap().to_path(dir);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn digest(text: &str) -> Option<String> {
        Some(sha256_hex(text.as_bytes()))
    }

    const PRESET: (&str, &str) = ("presets/default.yaml", "kind: preset\nversion: 1\n");
    const PRIMING: (&str, &str) = ("instructions/priming.md", "# Engram\n");

    #[test]
    fn a_fresh_install_copies_the_untouched_distribution_and_records_each_digest() {
        let setup = Setup::new(&[PRESET, PRIMING]);
        setup.sync();
        assert_eq!(setup.copy_text(PRESET.0).as_deref(), Some(PRESET.1));
        assert_eq!(setup.copy_text(PRIMING.0).as_deref(), Some(PRIMING.1));
        assert_eq!(
            setup.record(),
            Entries::from([
                (PRIMING.0.to_owned(), digest(PRIMING.1)),
                (PRESET.0.to_owned(), digest(PRESET.1)),
            ])
        );
    }

    #[test]
    fn rule_1_a_copy_equal_to_the_shipped_bytes_is_recorded_as_untouched() {
        let setup = Setup::new(&[PRESET]);
        setup.edit(PRESET.0, PRESET.1);
        setup.sync();
        assert_eq!(
            setup.record(),
            Entries::from([(PRESET.0.to_owned(), digest(PRESET.1))])
        );
        // Untouched, a new release replaces it (rule 5).
        setup.ship(&[(PRESET.0, "kind: preset\nversion: 1\ndescription: v2\n")]);
        setup.sync();
        assert_eq!(
            setup.copy_text(PRESET.0).as_deref(),
            Some("kind: preset\nversion: 1\ndescription: v2\n")
        );
    }

    #[test]
    fn rule_2_a_recorded_file_missing_from_the_copy_stays_deleted() {
        let setup = Setup::new(&[PRESET, PRIMING]);
        setup.sync();
        setup.delete(PRIMING.0);
        setup.sync();
        assert_eq!(setup.copy_text(PRIMING.0), None);
        assert_eq!(
            setup.record()[PRIMING.0],
            digest(PRIMING.1),
            "the tombstone is kept"
        );
    }

    #[test]
    fn rule_3_a_missing_file_not_recorded_is_copied_in() {
        let setup = Setup::new(&[PRESET]);
        setup.sync();
        setup.ship(&[PRESET, PRIMING]);
        setup.sync();
        assert_eq!(setup.copy_text(PRIMING.0).as_deref(), Some(PRIMING.1));
        assert_eq!(setup.record()[PRIMING.0], digest(PRIMING.1));
    }

    #[test]
    fn rule_4_a_present_file_not_recorded_is_kept_as_the_users() {
        let setup = Setup::new(&[PRESET]);
        setup.edit(PRESET.0, "mine\n");
        setup.sync();
        assert_eq!(setup.copy_text(PRESET.0).as_deref(), Some("mine\n"));
        assert_eq!(setup.record()[PRESET.0], None);
        // The user's file is never replaced on its own, by a later release either.
        setup.ship(&[(PRESET.0, "v2\n")]);
        setup.sync();
        assert_eq!(setup.copy_text(PRESET.0).as_deref(), Some("mine\n"));
        assert_eq!(setup.record()[PRESET.0], None);
    }

    #[test]
    fn rule_5_an_untouched_copy_is_replaced_by_the_new_shipped_bytes() {
        let setup = Setup::new(&[PRESET]);
        setup.sync();
        setup.ship(&[(PRESET.0, "v2\n")]);
        setup.sync();
        assert_eq!(setup.copy_text(PRESET.0).as_deref(), Some("v2\n"));
        assert_eq!(setup.record()[PRESET.0], digest("v2\n"));
    }

    #[test]
    fn rule_6_an_edited_copy_is_kept() {
        let setup = Setup::new(&[PRESET]);
        setup.sync();
        setup.edit(PRESET.0, "edited\n");
        setup.ship(&[(PRESET.0, "v2\n")]);
        setup.sync();
        assert_eq!(setup.copy_text(PRESET.0).as_deref(), Some("edited\n"));
        assert_eq!(
            setup.record()[PRESET.0],
            digest(PRESET.1),
            "the entry is left as it was"
        );
    }

    #[test]
    fn a_deleted_file_stays_deleted_through_a_release_without_it_and_one_with_it_again() {
        let setup = Setup::new(&[PRESET, PRIMING]);
        setup.sync();
        setup.delete(PRIMING.0);
        setup.ship(&[PRESET]);
        setup.sync();
        assert_eq!(
            setup.record()[PRIMING.0],
            digest(PRIMING.1),
            "an entry is kept for good"
        );
        setup.ship(&[PRESET, (PRIMING.0, "# Engram v2\n")]);
        setup.sync();
        assert_eq!(setup.copy_text(PRIMING.0), None);
    }

    #[test]
    fn a_lost_copy_folder_is_a_first_copy_under_a_fresh_record() {
        let setup = Setup::new(&[PRESET, PRIMING]);
        setup.sync();
        setup.delete(PRIMING.0);
        setup.sync();
        fs::remove_dir_all(&setup.copy).unwrap();
        setup.sync();
        assert_eq!(setup.copy_text(PRIMING.0).as_deref(), Some(PRIMING.1));
        assert_eq!(
            setup.record(),
            Entries::from([
                (PRIMING.0.to_owned(), digest(PRIMING.1)),
                (PRESET.0.to_owned(), digest(PRESET.1)),
            ]),
            "the old entries are gone"
        );
    }

    #[test]
    fn a_record_that_cannot_be_read_is_copied_aside_and_the_sync_runs_as_with_none() {
        let setup = Setup::new(&[PRESET, PRIMING]);
        setup.sync();
        setup.delete(PRIMING.0);
        setup.edit(PRESET.0, "edited\n");
        fs::write(setup.record_path(), "{ not json").unwrap();
        setup.sync();
        assert_eq!(
            fs::read_to_string(setup.state.join(format!("{DIGEST_RECORD_FILE}.corrupt"))).unwrap(),
            "{ not json"
        );
        assert_eq!(
            setup.copy_text(PRIMING.0).as_deref(),
            Some(PRIMING.1),
            "brought back (T-222)"
        );
        assert_eq!(setup.copy_text(PRESET.0).as_deref(), Some("edited\n"));
        assert_eq!(
            setup.record(),
            Entries::from([
                (PRIMING.0.to_owned(), digest(PRIMING.1)),
                (PRESET.0.to_owned(), None),
            ])
        );
    }

    /// The repo's `defaults\` folder, which `scripts/build-release.ps1` copies into the release.
    fn repo_defaults() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../defaults")
    }

    /// The file of the well-known path `known` in the repo's `defaults\` — its path in the mount is its path there.
    fn repo_file(known: WellKnown) -> Vec<u8> {
        let rel = known
            .spelling()
            .strip_prefix("built-in/")
            .expect("a well-known path lies in the built-in mount");
        fs::read(MountPath::parse(rel).unwrap().to_path(&repo_defaults())).unwrap()
    }

    /// Each well-known path is a file of the repo's `defaults\` of the kind its role needs, and the shipped default
    /// preset lists the priming and the default settings by their paths in the mount — a fresh copy resolves every one.
    // ADR-0520 decision 2
    // TRD S25 step-17
    #[test]
    fn the_repo_defaults_hold_every_well_known_path_and_the_default_preset_lists_them_by_path() {
        for known in [WellKnown::DefaultPreset, WellKnown::DefaultSettings] {
            let Some((kind, _)) = yaml_item(&repo_file(known), &AgentBackends) else {
                panic!("{known:?} declares a kind")
            };
            assert_eq!(kind, known.kind(), "{known:?}");
        }
        let Some((_, ItemContent::Preset { doc, .. })) =
            yaml_item(&repo_file(WellKnown::DefaultPreset), &AgentBackends)
        else {
            panic!("the default preset reads")
        };
        assert!(doc.description.is_some());
        let targets = |items: &[PresetItem]| -> Vec<AssetRef> {
            items.iter().map(|item| item.target.clone()).collect()
        };
        assert_eq!(
            targets(&doc.instructions),
            [AssetRef::Library(WellKnown::Priming.path())]
        );
        assert_eq!(
            targets(&doc.settings),
            [AssetRef::Library(WellKnown::DefaultSettings.path())]
        );
        assert!(doc.presets.is_empty() && doc.skills.is_empty() && doc.folders.is_empty());
        assert!(doc.unmodeled.is_empty() && doc.line_problems.is_empty());

        let priming = String::from_utf8(repo_file(WellKnown::Priming)).unwrap();
        assert!(!priming.trim().is_empty());

        let Some((_, ItemContent::Settings { doc, verdict })) =
            yaml_item(&repo_file(WellKnown::DefaultSettings), &AgentBackends)
        else {
            panic!("the default settings read")
        };
        assert_eq!(doc.raw.len(), 1, "{:?}", doc.raw);
        assert_eq!(doc.raw[0].name, "claude");
        assert_eq!(
            doc.raw[0].value,
            json!({
                "env": { "DISABLE_AUTOUPDATER": "1" },
                "allowedMcpServers": [{ "serverName": MCP_SERVER_NAME }],
            })
        );
        assert!(verdict.problems.is_empty());
    }

    /// The release manifest (`$ExpectedBuiltins` in `scripts/build-release.ps1`) lists exactly the files of the repo's
    /// `defaults\` — the direction no other test sees: a shipped file added to the repo but not to the manifest would
    /// leave the release without it, and the copy then never gets it.
    // TRD S25 step-17
    #[test]
    fn the_release_manifest_lists_every_file_of_the_repo_defaults() {
        let script = fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/build-release.ps1"),
        )
        .unwrap();
        let line = script
            .lines()
            .find(|line| line.trim_start().starts_with("$ExpectedBuiltins "))
            .expect("`$ExpectedBuiltins = @(...)` line");
        let mut manifest: Vec<&str> = line.split('\'').skip(1).step_by(2).collect();
        manifest.sort_unstable();
        let files = shipped_files(&repo_defaults()).unwrap();
        let repo: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(manifest, repo, "{line}");
    }

    /// The shipped priming, merged the way a launch merges it, passes the codex terminal command-line check (its
    /// characters and length) — on real launch materials a refusal there blocks every codex terminal launch. The default
    /// settings carry no codex field, so the priming is the line's only instructions and nothing else is added for a
    /// plain agent.
    // ADR-0353
    // ADR-0361
    #[test]
    fn the_shipped_priming_fits_the_codex_terminal_command_line() {
        use engram_dashboard_agent::backend::settings_check::CommandLine;
        use engram_dashboard_agent::profile::AgentOutputFormat;

        let priming = String::from_utf8(repo_file(WellKnown::Priming)).unwrap();
        let merged = crate::launch::merge_instructions(Some(&priming), &[]);
        let check = AgentBackends
            .for_word("codex")
            .expect("codex has a settings check");
        let line = CommandLine {
            mode: AgentOutputFormat::Terminal,
            cwd: Path::new(r"C:\Users\someone\work\project"),
            extra_args: &[],
            config_args: &[],
            config_origins: &[],
            hooks: &[],
            instructions: Some(&merged),
        };
        assert_eq!(check.command_line_fits(&line), Ok(vec![]));
        // ADR-0387: the count form of the launch note fits after the shipped priming, so a codex terminal agent is
        //   told how many items were left out even when no name can go on its line.
        for n in [1, 10_000] {
            let noted = crate::launch::with_note(&merged, &crate::launch::count_note(n));
            let line = CommandLine {
                instructions: Some(&noted),
                ..line
            };
            assert_eq!(check.command_line_fits(&line), Ok(vec![]), "{n}");
        }
    }

    #[test]
    fn no_shipped_folder_or_an_unreadable_one_changes_nothing() {
        let setup = Setup::new(&[PRESET]);
        sync(None, &setup.copy, &setup.state);
        fs::remove_dir_all(&setup.shipped).unwrap();
        setup.sync();
        assert!(!setup.copy.exists());
        assert!(!setup.record_path().exists());
    }
}
