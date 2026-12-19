//! Reference spellings. An asset is named by [`LibPath`] (a `/` path from the virtual library root, its first name a
//! mount — ADR-0396), the built-in mount `built-in` included: a built-in file is named by its path there, which is its
//! path in the shipped folder (`built-in/presets/default.yaml` — ADR-0520 decision 2). [`AssetRef`] is what a preset
//! item or an attached preset points at. The spelling before that mount, `engram:/<id>`, is refused with a clue, never
//! rewritten (ADR-0398). [`WellKnown`] names the built-in paths other features look up. A preset's folder entry is not
//! an asset: [`FolderRef`] holds an absolute folder path as the file spells it and its normalized form.
//!
//! Equality on these types is spelling equality. Whether two library paths name the same item is the OS rule: compare
//! their `catalog::key`s. A `LibPath` has no disk path of its own: only `mounts.rs` joins one to a mount's folder
//! (`MountPath`).
// ADR-0315
// TRD S25 step-7 §3-3

use std::path::{Path, PathBuf};

use engram_dashboard_agent::profile::DEFAULT_PRESET_PATH;
use engram_dashboard_platform::fs::{
    is_reserved_device_name, normalize_folder, path_key, NotAbsolute,
};
use relative_path::RelativePathBuf;

use crate::catalog::{key, ItemKind};
use crate::mounts::BUILTIN_MOUNT;

/// The built-in spelling before the `built-in` mount — refused with a clue (ADR-0400 decision 20).
const OLD_BUILTIN_SCHEME: &str = "engram:/";

/// Why a reference spelling was refused.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PathError {
    #[error("empty path")]
    Empty,
    #[error("path starts with '/'")]
    LeadingSlash,
    #[error("path ends with '/'")]
    TrailingSlash,
    #[error("empty name between two '/'")]
    EmptyName,
    #[error("'.' or '..' as a name")]
    DotName,
    #[error("a name ends in '.' or a space")]
    NameEndsInDotOrSpace,
    #[error("name {0:?} is a Windows reserved device name")]
    ReservedDeviceName(String),
    #[error("character {0:?} is not allowed")]
    ForbiddenChar(char),
    /// `engram:/<id>` — the payload is the spelling to write instead: the file path of that built-in in the mount
    /// `built-in` (`built-in/<id>` for an id that was never one).
    #[error("'engram:/' is the old built-in spelling; write {0:?}")]
    OldBuiltinSpelling(String),
    #[error("path is not under the library root")]
    NotUnderRoot,
    #[error("path is not valid UTF-8")]
    NotUtf8,
}

/// A library reference: the path of an asset from the virtual root (its first name a mount), `/`-separated. Valid
/// by construction — UTF-8, at least one name, no leading or trailing `/`, no empty name, no `.` or `..` name, no name ending in `.` or a space,
/// no Win32 reserved device name, no `\`, `:` or control character.
///
/// The trailing `.` / space rule and the reserved-name rule hold on every OS. Win32 trims a trailing `.` or space, so
/// `rules/a.md.` would open `rules\a.md` and `.. ` would name a different entry than the one spelled; a reserved device
/// name (platform `fs::is_reserved_device_name` — `rules/CON`, `nul.md`, `COM1.txt`, `COM¹.md`) would make
/// `MountPath::to_path` open a device. Both amend ADR-0315 decision 2 (ADR-0362).
// ADR-0362
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LibPath(RelativePathBuf);

impl LibPath {
    pub fn parse(text: &str) -> Result<Self, PathError> {
        if text.is_empty() {
            return Err(PathError::Empty);
        }
        if text.starts_with('/') {
            return Err(PathError::LeadingSlash);
        }
        if text.ends_with('/') {
            return Err(PathError::TrailingSlash);
        }
        if let Some(c) = text
            .chars()
            .find(|&c| c == '\\' || c == ':' || c.is_control())
        {
            return Err(PathError::ForbiddenChar(c));
        }
        for name in text.split('/') {
            match name {
                "" => return Err(PathError::EmptyName),
                "." | ".." => return Err(PathError::DotName),
                _ if name.ends_with(['.', ' ']) => return Err(PathError::NameEndsInDotOrSpace),
                _ if is_reserved_device_name(name) => {
                    return Err(PathError::ReservedDeviceName(name.to_owned()))
                }
                _ => {}
            }
        }
        Ok(Self(RelativePathBuf::from(text)))
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    /// The folder holding this asset; `None` = a one-name path (a mount, at the top of the virtual root).
    pub fn parent(&self) -> Option<LibPath> {
        self.as_str()
            .rsplit_once('/')
            .map(|(parent, _)| Self(RelativePathBuf::from(parent)))
    }

    /// The last name.
    pub fn file_name(&self) -> &str {
        self.as_str()
            .rsplit_once('/')
            .map_or(self.as_str(), |(_, name)| name)
    }

    /// This path with the leading names `from` replaced by `to` — a move of `from` to `to` (a file or a folder) carries
    /// this reference along. `None` = `self` is not `from` or below it. The leading names are matched name by name by
    /// the platform path key (on Windows `Team/rules/a.md` is below `team/rules`); the answer is `to` as spelled
    /// followed by the rest of `self` as spelled.
    // ADR-0362
    pub fn replace_prefix(&self, from: &LibPath, to: &LibPath) -> Option<LibPath> {
        let mut names = self.names();
        for want in from.names() {
            let have = names.next()?;
            if path_key(Path::new(have)) != path_key(Path::new(want)) {
                return None;
            }
        }
        let mut moved = to.as_str().to_owned();
        for name in names {
            moved.push('/');
            moved.push_str(name);
        }
        Some(Self(RelativePathBuf::from(moved)))
    }

    fn names(&self) -> std::str::Split<'_, char> {
        self.as_str().split('/')
    }
}

/// A well-known path: a shipped file of the mount `built-in` that other features look up by its path — the Default slot
/// expands the default preset, the priming goes first in the merged instructions, the default settings apply. Each is an
/// ordinary library path the user may edit, move or delete; a resolution that reaches one that is missing, unreadable or
/// of another kind tells `builtin-unavailable` and goes on without it (ADR-0361).
// ADR-0520 decisions 2 and 6
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WellKnown {
    /// `built-in/presets/default.yaml` — the preset of the Default slot (agent `DEFAULT_PRESET_PATH`).
    DefaultPreset,
    /// `built-in/instructions/priming.md` — the priming instruction.
    Priming,
    /// `built-in/settings/default.yaml` — the default settings.
    DefaultSettings,
}

impl WellKnown {
    pub const ALL: [WellKnown; 3] = [
        WellKnown::DefaultPreset,
        WellKnown::Priming,
        WellKnown::DefaultSettings,
    ];

    /// Its spelling — a path in the mount `built-in` equal to the shipped file's path in `defaults\`.
    pub fn spelling(self) -> &'static str {
        match self {
            WellKnown::DefaultPreset => DEFAULT_PRESET_PATH,
            WellKnown::Priming => "built-in/instructions/priming.md",
            WellKnown::DefaultSettings => "built-in/settings/default.yaml",
        }
    }

    pub fn path(self) -> LibPath {
        LibPath::parse(self.spelling()).expect("a well-known spelling is a library path")
    }

    /// The well-known path `path` names, by catalog key (the platform rule).
    pub fn of(path: &LibPath) -> Option<WellKnown> {
        let want = key(path);
        Self::ALL
            .into_iter()
            .find(|known| key(&known.path()) == want)
    }

    /// The kind of item its role needs.
    pub fn kind(self) -> ItemKind {
        match self {
            WellKnown::DefaultPreset => ItemKind::Preset,
            WellKnown::Priming => ItemKind::Instruction,
            WellKnown::DefaultSettings => ItemKind::Settings,
        }
    }
}

/// What a preset item or an attached preset points at — a library path; one in the mount `built-in` is no different
/// (ADR-0520 decision 2).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum AssetRef {
    Library(LibPath),
}

impl AssetRef {
    /// A [`LibPath`] spelling. `engram:/<id>` = `OldBuiltinSpelling` naming the file path of that built-in in the mount
    /// `built-in`. The short spellings of the closed built-in set (`built-in/default`, `built-in/priming`,
    /// `built-in/settings/default`) have no reader of their own (ADR-0398): they are ordinary paths, absent unless a file
    /// is there.
    // ADR-0400 decision 20
    // ADR-0520 decision 2
    pub fn parse(text: &str) -> Result<Self, PathError> {
        if let Some(rest) = text.strip_prefix(OLD_BUILTIN_SCHEME) {
            let clue = match rest {
                "default" => WellKnown::DefaultPreset.spelling().to_owned(),
                "priming" => WellKnown::Priming.spelling().to_owned(),
                "settings/default" => WellKnown::DefaultSettings.spelling().to_owned(),
                _ => format!("{BUILTIN_MOUNT}/{rest}"),
            };
            return Err(PathError::OldBuiltinSpelling(clue));
        }
        LibPath::parse(text).map(AssetRef::Library)
    }

    /// The text [`AssetRef::parse`] reads back to `self`.
    pub fn spelling(&self) -> String {
        let AssetRef::Library(path) = self;
        path.as_str().to_owned()
    }
}

/// One entry of a preset's `instructions` · `settings` · `skills` · `presets` list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresetItem {
    pub target: AssetRef,
    /// The backend tag, a word the [`crate::backends::Backends`] registry knows; `None` = common to every backend.
    pub backend: Option<String>,
    /// 1-based line of the entry in the file.
    pub line: u32,
    /// Where the item was read from; `None` = a new item (not read from the file).
    pub origin: Option<ItemOrigin>,
}

/// The position of an entry in its list in the file, counting every entry of that list (also those not modeled).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ItemOrigin {
    pub index: u32,
}

/// Why a folder entry's path cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FolderPathError {
    /// A relative path — a library reference spelling included. Folder entries are absolute folder paths.
    #[error("not an absolute folder path")]
    NotAbsolute,
}

impl From<NotAbsolute> for FolderPathError {
    fn from(_: NotAbsolute) -> Self {
        FolderPathError::NotAbsolute
    }
}

/// One entry of a preset's `folders` list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderRef {
    /// The path as the file spells it — a read never rewrites the file text.
    pub raw: String,
    /// `raw` through the platform folder normalizer — the spelling the folder is keyed by.
    pub normalized: Result<PathBuf, FolderPathError>,
    /// 1-based line of the entry in the file.
    pub line: u32,
    /// Where the entry was read from; `None` = a new entry.
    pub origin: Option<ItemOrigin>,
}

impl FolderRef {
    /// The entry for `raw` with `normalized` computed from it.
    pub fn new(raw: String, line: u32, origin: Option<ItemOrigin>) -> Self {
        let normalized = normalize_folder(Path::new(&raw)).map_err(FolderPathError::from);
        Self {
            raw,
            normalized,
            line,
            origin,
        }
    }
}

#[cfg(test)]
mod tests {
    use engram_dashboard_platform::fs::same_path;

    use super::*;
    use crate::mounts::MountPath;

    fn lib(text: &str) -> LibPath {
        LibPath::parse(text).expect(text)
    }

    fn inside(text: &str) -> MountPath {
        MountPath::parse(text).expect(text)
    }

    fn reserved(name: &str) -> PathError {
        PathError::ReservedDeviceName(name.to_owned())
    }

    // TRD S25 step-7 §8-1 P1 path row — the refusal table.
    #[test]
    fn lib_path_refuses_each_rule() {
        let cases: &[(&str, PathError)] = &[
            ("", PathError::Empty),
            ("/a", PathError::LeadingSlash),
            ("/", PathError::LeadingSlash),
            ("a/", PathError::TrailingSlash),
            ("a//b", PathError::EmptyName),
            (".", PathError::DotName),
            ("..", PathError::DotName),
            ("a/./b", PathError::DotName),
            ("a/../b", PathError::DotName),
            ("a/..", PathError::DotName),
            ("a.md.", PathError::NameEndsInDotOrSpace),
            ("a.md ", PathError::NameEndsInDotOrSpace),
            ("x./a.md", PathError::NameEndsInDotOrSpace),
            ("x /a.md", PathError::NameEndsInDotOrSpace),
            (".. ", PathError::NameEndsInDotOrSpace),
            ("...", PathError::NameEndsInDotOrSpace),
            ("a/...", PathError::NameEndsInDotOrSpace),
            ("rules/CON", reserved("CON")),
            ("nul.md", reserved("nul.md")),
            ("COM1.txt", reserved("COM1.txt")),
            ("x/Com1 .tar.gz", reserved("Com1 .tar.gz")),
            ("COM¹.md", reserved("COM¹.md")),
            ("lpt³/a.md", reserved("lpt³")),
            ("aux.d/x.md", reserved("aux.d")),
            ("a\\b", PathError::ForbiddenChar('\\')),
            ("D:/a", PathError::ForbiddenChar(':')),
            ("engram:/default", PathError::ForbiddenChar(':')),
            ("a\nb", PathError::ForbiddenChar('\n')),
            ("a\tb", PathError::ForbiddenChar('\t')),
            ("a\u{7f}b", PathError::ForbiddenChar('\u{7f}')),
            ("a\u{85}b", PathError::ForbiddenChar('\u{85}')),
        ];
        for (text, want) in cases {
            assert_eq!(LibPath::parse(text), Err(want.clone()), "{text:?}");
        }
    }

    #[test]
    fn lib_path_accepts_names_that_only_look_odd() {
        for text in [
            "a",
            "업무/규칙.md", // hangul-ok — non-ASCII path fixture
            "a/b/c/SKILL.md",
            ".hidden/x.md",
            "a/.x",
            "a/..x",
            " lead/x.md",
            "with space/x y.md",
            "CONSOLE/x.md",
            "rules/nulx.md",
            "com10.txt",
            "COM⁴.md",
            "x.con",
        ] {
            assert_eq!(lib(text).as_str(), text);
        }
    }

    #[test]
    fn parent_and_file_name_split_at_the_last_slash() {
        let path = lib("a/b/c.md");
        assert_eq!(path.file_name(), "c.md");
        assert_eq!(path.parent(), Some(lib("a/b")));
        assert_eq!(lib("a/b").parent(), Some(lib("a")));
        assert_eq!(lib("c.md").parent(), None);
        assert_eq!(lib("c.md").file_name(), "c.md");
    }

    // Review round 1 must 1: a root that ends in a separator gets no second one.
    #[test]
    fn to_path_under_a_root_that_ends_in_a_separator_matches_join() {
        let root = std::env::temp_dir();
        let root = root.ancestors().last().expect("a root");
        let joined = root.join("a").join("b.md");
        let path = inside("a/b.md");
        assert_eq!(path.to_path(root).as_os_str(), joined.as_os_str());
        let back = MountPath::from_disk(root, &joined).expect("below the root");
        assert_eq!(back, path);
        assert_eq!(back.to_path(root).as_os_str(), joined.as_os_str());
    }

    #[test]
    fn to_path_and_from_disk_round_trip_under_a_root() {
        let root = Path::new("lib-root");
        // hangul-ok-begin — non-ASCII path fixture
        for text in ["a.md", "업무/규칙.md", "a/b/c/SKILL.md"] {
            // hangul-ok-end
            let disk = inside(text).to_path(root);
            assert!(disk.starts_with(root), "{disk:?}");
            let joined = text
                .split('/')
                .fold(root.to_path_buf(), |path, name| path.join(name));
            assert_eq!(disk.as_os_str(), joined.as_os_str(), "{text}");
            assert_eq!(
                MountPath::from_disk(root, &disk),
                Ok(inside(text)),
                "{text}"
            );
        }
    }

    #[test]
    fn from_disk_refuses_what_is_not_a_reference_below_the_root() {
        let root = Path::new("lib-root");
        assert_eq!(
            MountPath::from_disk(root, Path::new("other/a.md")),
            Err(PathError::NotUnderRoot)
        );
        assert_eq!(
            MountPath::from_disk(root, &root.join("..").join("a.md")),
            Err(PathError::NotUnderRoot)
        );
        assert_eq!(MountPath::from_disk(root, root), Err(PathError::Empty));
        // On Windows `join` replaces the buffer (`a:` is a drive prefix), so the path is not under the root; elsewhere
        //   `:` is a name character the parse refuses.
        assert!(matches!(
            MountPath::from_disk(root, &root.join("a:b.md")),
            Err(PathError::NotUnderRoot | PathError::ForbiddenChar(':'))
        ));
        assert_eq!(
            MountPath::from_disk(root, &root.join("rules").join("a.md.")),
            Err(PathError::NameEndsInDotOrSpace)
        );
        assert_eq!(
            MountPath::from_disk(root, &root.join("nul.md")),
            Err(reserved("nul.md"))
        );
    }

    #[test]
    fn keys_follow_the_os_rule_and_equality_follows_the_spelling() {
        let root = Path::new("lib-root");
        let (lower, upper) = (inside("rules/a.md"), inside("Rules/A.md"));
        assert_ne!(lower, upper);
        let key = |path: &MountPath| path_key(&path.to_path(root));
        assert_eq!(
            key(&lower) == key(&upper),
            same_path(&lower.to_path(root), &upper.to_path(root))
        );
        assert_ne!(key(&lower), key(&inside("rules/b.md")));
    }

    // TRD S25 step-7 §8-1 P1 path row — prefix swap.
    #[test]
    fn replace_prefix_moves_the_path_and_whatever_is_below_it() {
        let (from, to) = (lib("team/rules"), lib("archive/old rules"));
        assert_eq!(
            lib("team/rules/a.md").replace_prefix(&from, &to),
            Some(lib("archive/old rules/a.md"))
        );
        assert_eq!(
            lib("team/rules/x/SKILL.md").replace_prefix(&from, &to),
            Some(lib("archive/old rules/x/SKILL.md"))
        );
        assert_eq!(
            lib("team/rules").replace_prefix(&from, &to),
            Some(to.clone())
        );
        assert_eq!(lib("team/rules2/a.md").replace_prefix(&from, &to), None);
        assert_eq!(lib("team/a.md").replace_prefix(&from, &to), None);
        assert_eq!(lib("team").replace_prefix(&from, &to), None);
        assert_eq!(
            lib("team/rules/A.md").replace_prefix(&from, &to),
            Some(lib("archive/old rules/A.md"))
        );
        assert_eq!(
            lib("a.md").replace_prefix(&lib("a.md"), &lib("b/c.md")),
            Some(lib("b/c.md"))
        );
    }

    // Review round 1 main decision 4: the leading names match by the platform path key — on Windows a different case
    //   still matches, elsewhere it does not. The expected answer follows `path_key`, so the crate needs no OS cfg.
    #[test]
    fn replace_prefix_matches_leading_names_by_path_key_and_keeps_both_spellings() {
        let (from, to) = (lib("team/rules"), lib("Archive/Old"));
        let folds = path_key(Path::new("Team")) == path_key(Path::new("team"))
            && path_key(Path::new("RULES")) == path_key(Path::new("rules"));
        let moved = folds.then(|| lib("Archive/Old/X/a.MD"));
        assert_eq!(lib("Team/RULES/X/a.MD").replace_prefix(&from, &to), moved);
        assert_eq!(
            lib("Team/RULES").replace_prefix(&from, &to),
            folds.then(|| to.clone())
        );
        assert_eq!(lib("Team/RULES2/a.md").replace_prefix(&from, &to), None);
    }

    // ADR-0520 decision 2: a path in the mount `built-in` is an ordinary library path — the short spellings of the old
    //   closed set too; the old spelling `engram:/…` is refused with the file path in its message, not rewritten
    //   (ADR-0398).
    #[test]
    fn asset_ref_parse_reads_built_in_paths_as_library_paths_and_refuses_the_old_spelling_with_a_clue(
    ) {
        for text in [
            "built-in/presets/default.yaml",
            "Built-In/instructions/priming.md",
            "built-in/default",
            "built-in/settings",
            "built-in/mine/x.md",
            "built-in",
            "library/rules/a.md",
            // ADR-0489: the spelling before the rename has no reader of its own — it names a user mount `engram`.
            "engram/default",
        ] {
            assert_eq!(
                AssetRef::parse(text),
                Ok(AssetRef::Library(lib(text))),
                "{text}"
            );
        }
        for (old, clue) in [
            ("engram:/default", "built-in/presets/default.yaml"),
            ("engram:/priming", "built-in/instructions/priming.md"),
            ("engram:/settings/default", "built-in/settings/default.yaml"),
            ("engram:/other", "built-in/other"),
            ("engram:/", "built-in/"),
        ] {
            let refused = AssetRef::parse(old).unwrap_err();
            assert_eq!(
                refused,
                PathError::OldBuiltinSpelling(clue.to_owned()),
                "{old}"
            );
            assert!(
                refused.to_string().contains(&format!("{clue:?}")),
                "the clue names the file path: {refused}"
            );
        }
        assert_eq!(
            AssetRef::parse("engram:default"),
            Err(PathError::ForbiddenChar(':'))
        );
        assert_eq!(
            AssetRef::parse("built-in//default"),
            Err(PathError::EmptyName)
        );
        assert_eq!(AssetRef::parse("/rules/a.md"), Err(PathError::LeadingSlash));
    }

    #[test]
    fn asset_ref_spelling_reads_back_to_the_same_ref() {
        // hangul-ok-begin — non-ASCII path fixture
        for text in ["built-in/presets/default.yaml", "업무/a.md"] {
            // hangul-ok-end
            let asset = AssetRef::Library(lib(text));
            assert_eq!(
                AssetRef::parse(&asset.spelling()),
                Ok(asset.clone()),
                "{asset:?}"
            );
        }
    }

    // ADR-0520 decision 2: the well-known paths are the shipped files' paths in the mount, matched by catalog key.
    #[test]
    fn a_well_known_path_is_a_shipped_file_path_in_the_built_in_mount() {
        assert_eq!(
            WellKnown::ALL.map(WellKnown::spelling),
            [
                "built-in/presets/default.yaml",
                "built-in/instructions/priming.md",
                "built-in/settings/default.yaml"
            ]
        );
        for known in WellKnown::ALL {
            assert_eq!(WellKnown::of(&known.path()), Some(known));
        }
        assert_eq!(WellKnown::of(&lib("built-in/default")), None);
        assert_eq!(WellKnown::of(&lib("library/presets/default.yaml")), None);
        let upper = lib("BUILT-IN/presets/DEFAULT.yaml");
        assert_eq!(
            WellKnown::of(&upper).is_some(),
            key(&upper) == key(&WellKnown::DefaultPreset.path()),
            "by catalog key"
        );
    }

    #[test]
    fn folder_ref_normalizes_its_raw_spelling() {
        let relative = FolderRef::new("rules/company".to_owned(), 4, None);
        assert_eq!(relative.normalized, Err(FolderPathError::NotAbsolute));
        assert_eq!(relative.raw, "rules/company");

        let absolute = std::env::temp_dir()
            .join("Rules")
            .join("x")
            .join("..")
            .join("Company");
        let absolute = absolute.to_str().expect("a UTF-8 temp folder");
        let entry = FolderRef::new(absolute.to_owned(), 7, Some(ItemOrigin { index: 2 }));
        assert_eq!(entry.raw, absolute);
        assert_eq!(
            entry.normalized,
            normalize_folder(Path::new(absolute)).map_err(FolderPathError::from)
        );
        assert!(entry.normalized.is_ok());
        assert_eq!(
            (entry.line, entry.origin),
            (7, Some(ItemOrigin { index: 2 }))
        );
    }
}
