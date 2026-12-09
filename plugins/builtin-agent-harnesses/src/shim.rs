//! The npm script shim a Windows install leaves on the PATH (`claude.cmd`, `codex.cmd`, their `.ps1`): what package entry it
//! launches, read from the shim and found next to it through the host's file imports — the guest has no file system of its
//! own. Both chat launches follow it: claude to the script its adapter runs under its own Node (fork F8), codex on to the
//! native binary its entry would start. Only a shim npm generated is followed: a hand-written `.cmd` that sets variables
//! before it starts the entry would lose them if its entry were started in its place.
// ADR-0475 decision 36

use crate::os::Os;

/// File names the host imports read for the shim follower.
pub trait ShimReader {
    /// A UTF-8 file of at most 1 MiB (the `read-file` import).
    fn read_file(&self, path: &str) -> Result<String, String>;
    /// The names in a folder (the `list-dir` import).
    fn list_names(&self, path: &str) -> Result<Vec<String>, String>;
}

/// Whether `path` ends as an npm script shim does (`.cmd`, `.bat`, `.ps1`, any case).
pub(crate) fn is_script_shim(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    [".cmd", ".bat", ".ps1"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

/// The markers npm's shims put before a path relative to the shim's folder: `%dp0%\` (`.cmd`), `%~dp0\` (older `.cmd`)
/// and `$basedir/` (`.ps1`).
const SHIM_DIR_MARKERS: [&str; 3] = ["%dp0%\\", "%~dp0\\", "$basedir/"];

/// The last path a shim names under `node_modules` ending in `.js` or `.mjs` (a script) or `.exe`, joined to the shim's
/// folder, when the shim is npm's generated one for that path ([`generated_by_npm`]) and the file is listed there. The
/// `node.exe` next to the shim, also named relative to it, is not under `node_modules`.
pub(crate) fn shim_entry(os: Os, shim: &str, fs: &dyn ShimReader) -> Option<String> {
    let text = fs.read_file(shim).ok()?;
    let folder = parent(shim)?;
    let mut found = None;
    for marker in SHIM_DIR_MARKERS {
        let mut rest = text.as_str();
        while let Some(at) = rest.find(marker) {
            rest = &rest[at + marker.len()..];
            let relative = rest
                .split(['"', '\'', '\r', '\n'])
                .next()
                .unwrap_or_default();
            let lower = relative.to_ascii_lowercase();
            let entry = lower.contains("node_modules")
                && (relative.ends_with(".js")
                    || relative.ends_with(".mjs")
                    || lower.ends_with(".exe"));
            if entry {
                found = Some(relative.to_owned());
            }
        }
    }
    let found = found?;
    if !generated_by_npm(shim, &text, &found) {
        return None;
    }
    let relative = found.replace('/', "\\");
    let entry = os.join(folder, &relative);
    listed(os, &entry, fs).then_some(entry)
}

/// The head every `.cmd` of cmd-shim 4.0 and later starts with.
const CMD_HEAD: [&str; 8] = [
    "@ECHO off",
    "GOTO start",
    ":find_dp0",
    "SET dp0=%~dp0",
    "EXIT /b",
    ":start",
    "SETLOCAL",
    "CALL :find_dp0",
];

/// The `.cmd` cmd-shim 4.0 and later writes after [`CMD_HEAD`] for an entry `{e}` run by `node` (a script).
const CMD_SCRIPT_TAIL: [&str; 7] = [
    "IF EXIST \"%dp0%\\node.exe\" (",
    "SET \"_prog=%dp0%\\node.exe\"",
    ") ELSE (",
    "SET \"_prog=node\"",
    "SET PATHEXT=%PATHEXT:;.JS;=;%",
    ")",
    "endLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\" \"%dp0%\\{e}\" %*",
];

/// The `.cmd` cmd-shim 4.0 and later writes after [`CMD_HEAD`] for an entry `{e}` run directly (an executable).
const CMD_EXE_TAIL: [&str; 1] = ["\"%dp0%\\{e}\" %*"];

/// The `.cmd` of cmd-shim before 4.0 for a script and for an executable.
const OLD_CMD_SCRIPT: [&str; 7] = [
    "@IF EXIST \"%~dp0\\node.exe\" (",
    "\"%~dp0\\node.exe\" \"%~dp0\\{e}\" %*",
    ") ELSE (",
    "@SETLOCAL",
    "@SET PATHEXT=%PATHEXT:;.JS;=;%",
    "node \"%~dp0\\{e}\" %*",
    ")",
];
const OLD_CMD_EXE: [&str; 1] = ["@\"%~dp0\\{e}\" %*"];

/// The head every `.ps1` of cmd-shim starts with.
const PS1_HEAD: [&str; 8] = [
    "#!/usr/bin/env pwsh",
    "$basedir=Split-Path $MyInvocation.MyCommand.Definition -Parent",
    "$exe=\"\"",
    "if ($PSVersionTable.PSVersion -lt \"6.0\" -or $IsWindows) {",
    "# Fix case when both the Windows and Linux builds of Node",
    "# are installed in the same directory",
    "$exe=\".exe\"",
    "}",
];

/// The `.ps1` after [`PS1_HEAD`] for an entry `{e}` run by `node`.
const PS1_SCRIPT_TAIL: [&str; 19] = [
    "$ret=0",
    "if (Test-Path \"$basedir/node$exe\") {",
    "# Support pipeline input",
    "if ($MyInvocation.ExpectingInput) {",
    "$input | & \"$basedir/node$exe\" \"$basedir/{e}\" $args",
    "} else {",
    "& \"$basedir/node$exe\" \"$basedir/{e}\" $args",
    "}",
    "$ret=$LASTEXITCODE",
    "} else {",
    "# Support pipeline input",
    "if ($MyInvocation.ExpectingInput) {",
    "$input | & \"node$exe\" \"$basedir/{e}\" $args",
    "} else {",
    "& \"node$exe\" \"$basedir/{e}\" $args",
    "}",
    "$ret=$LASTEXITCODE",
    "}",
    "exit $ret",
];

/// The `.ps1` after [`PS1_HEAD`] for an entry `{e}` run directly.
const PS1_EXE_TAIL: [&str; 7] = [
    "# Support pipeline input",
    "if ($MyInvocation.ExpectingInput) {",
    "$input | & \"$basedir/{e}\" $args",
    "} else {",
    "& \"$basedir/{e}\" $args",
    "}",
    "exit $LASTEXITCODE",
];

/// Whether `text` is the shim npm generates for the entry it names as `relative`, and nothing more: its non-blank lines,
/// with runs of blanks folded and ASCII case ignored, are exactly one template's lines in the template's order (`.ps1`
/// templates by the shim's name, else the `.cmd` ones). A wrapper with a line of its own — a `SET CODEX_HOME=…` before the
/// entry, say — or with the template's lines moved or repeated is not.
fn generated_by_npm(shim: &str, text: &str, relative: &str) -> bool {
    let templates: Vec<Vec<&str>> = if shim.to_ascii_lowercase().ends_with(".ps1") {
        vec![
            [&PS1_HEAD[..], &PS1_SCRIPT_TAIL[..]].concat(),
            [&PS1_HEAD[..], &PS1_EXE_TAIL[..]].concat(),
        ]
    } else {
        vec![
            [&CMD_HEAD[..], &CMD_SCRIPT_TAIL[..]].concat(),
            [&CMD_HEAD[..], &CMD_EXE_TAIL[..]].concat(),
            OLD_CMD_SCRIPT.to_vec(),
            OLD_CMD_EXE.to_vec(),
        ]
    };
    let fold = |line: &str| {
        line.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase()
    };
    let lines: Vec<String> = text.lines().map(fold).filter(|l| !l.is_empty()).collect();
    templates.iter().any(|template| {
        let expected: Vec<String> = template
            .iter()
            .map(|line| fold(&line.replace("{e}", relative)))
            .filter(|l| !l.is_empty())
            .collect();
        expected == lines
    })
}

/// Whether the file `path` is listed in its folder.
pub(crate) fn listed(os: Os, path: &str, fs: &dyn ShimReader) -> bool {
    let Some((folder, name)) = path.rsplit_once(['\\', '/']) else {
        return false;
    };
    fs.list_names(folder)
        .is_ok_and(|names| names.iter().any(|listed| os.same_path(listed, name)))
}

/// The folder part of a Windows path (before its last separator).
pub(crate) fn parent(path: &str) -> Option<&str> {
    path.rfind(['\\', '/']).map(|at| &path[..at])
}

/// Files and folders a test's shim follower may read.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct Files {
    pub(crate) texts: std::collections::HashMap<String, String>,
    pub(crate) folders: std::collections::HashMap<String, Vec<String>>,
}

#[cfg(test)]
impl ShimReader for Files {
    fn read_file(&self, path: &str) -> Result<String, String> {
        self.texts
            .get(path)
            .cloned()
            .ok_or_else(|| "no such file".to_owned())
    }
    fn list_names(&self, path: &str) -> Result<Vec<String>, String> {
        self.folders
            .get(path)
            .cloned()
            .ok_or_else(|| "no such folder".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The `.cmd` cmd-shim writes for a script run by `node` (`codex.js`).
    const SCRIPT_CMD: &str = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n) ELSE (\r\n  SET \"_prog=node\"\r\n  SET PATHEXT=%PATHEXT:;.JS;=;%\r\n)\r\n\r\nendLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\"  \"%dp0%\\node_modules\\@openai\\codex\\bin\\codex.js\" %*\r\n";
    /// The `.cmd` cmd-shim writes for an executable (`claude.exe`).
    const EXE_CMD: &str = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\"%dp0%\\node_modules\\@openai\\codex\\bin\\codex.exe\"   %*\r\n";
    /// The `.cmd` of cmd-shim before 4.0.
    const OLD_CMD: &str = "@IF EXIST \"%~dp0\\node.exe\" (\r\n  \"%~dp0\\node.exe\"  \"%~dp0\\node_modules\\@openai\\codex\\bin\\codex.js\" %*\r\n) ELSE (\r\n  @SETLOCAL\r\n  @SET PATHEXT=%PATHEXT:;.JS;=;%\r\n  node  \"%~dp0\\node_modules\\@openai\\codex\\bin\\codex.js\" %*\r\n)";
    /// The `.ps1` cmd-shim writes for a script run by `node`.
    const SCRIPT_PS1: &str = "#!/usr/bin/env pwsh\n$basedir=Split-Path $MyInvocation.MyCommand.Definition -Parent\n\n$exe=\"\"\nif ($PSVersionTable.PSVersion -lt \"6.0\" -or $IsWindows) {\n  # Fix case when both the Windows and Linux builds of Node\n  # are installed in the same directory\n  $exe=\".exe\"\n}\n$ret=0\nif (Test-Path \"$basedir/node$exe\") {\n  # Support pipeline input\n  if ($MyInvocation.ExpectingInput) {\n    $input | & \"$basedir/node$exe\"  \"$basedir/node_modules/@openai/codex/bin/codex.js\" $args\n  } else {\n    & \"$basedir/node$exe\"  \"$basedir/node_modules/@openai/codex/bin/codex.js\" $args\n  }\n  $ret=$LASTEXITCODE\n} else {\n  # Support pipeline input\n  if ($MyInvocation.ExpectingInput) {\n    $input | & \"node$exe\"  \"$basedir/node_modules/@openai/codex/bin/codex.js\" $args\n  } else {\n    & \"node$exe\"  \"$basedir/node_modules/@openai/codex/bin/codex.js\" $args\n  }\n  $ret=$LASTEXITCODE\n}\nexit $ret\n";
    /// The `.ps1` cmd-shim writes for an executable.
    const EXE_PS1: &str = "#!/usr/bin/env pwsh\n$basedir=Split-Path $MyInvocation.MyCommand.Definition -Parent\n\n$exe=\"\"\nif ($PSVersionTable.PSVersion -lt \"6.0\" -or $IsWindows) {\n  # Fix case when both the Windows and Linux builds of Node\n  # are installed in the same directory\n  $exe=\".exe\"\n}\n# Support pipeline input\nif ($MyInvocation.ExpectingInput) {\n  $input | & \"$basedir/node_modules/@openai/codex/bin/codex.exe\"   $args\n} else {\n  & \"$basedir/node_modules/@openai/codex/bin/codex.exe\"   $args\n}\nexit $LASTEXITCODE\n";

    fn install(shim: &str, text: &str) -> Files {
        let mut files = Files::default();
        files.texts.insert(shim.to_owned(), text.to_owned());
        files.folders.insert(
            r"C:\npm\node_modules\@openai\codex\bin".to_owned(),
            vec!["codex.js".to_owned(), "codex.exe".to_owned()],
        );
        files
    }

    /// Each shim npm's cmd-shim generates is followed to the entry it names.
    #[test]
    fn a_generated_shim_is_followed() {
        for (shim, text, entry) in [
            (r"C:\npm\codex.cmd", SCRIPT_CMD, "codex.js"),
            (r"C:\npm\codex.cmd", EXE_CMD, "codex.exe"),
            (r"C:\npm\codex.cmd", OLD_CMD, "codex.js"),
            (r"C:\npm\codex.ps1", SCRIPT_PS1, "codex.js"),
            (r"C:\npm\codex.ps1", EXE_PS1, "codex.exe"),
        ] {
            assert_eq!(
                shim_entry(Os::Windows, shim, &install(shim, text)),
                Some(format!(r"C:\npm\node_modules\@openai\codex\bin\{entry}")),
                "{text}"
            );
        }
    }

    /// A wrapper that differs from the template — a template line moved or repeated, a variable set before the entry, an
    ///   argument for it, or a template of the other kind — is not followed: started in its place, the entry would lose what
    ///   the wrapper does.
    #[test]
    fn a_wrapper_with_a_line_of_its_own_is_not_followed() {
        let set_line = SCRIPT_CMD.replace(
            "SETLOCAL\r\n",
            "SETLOCAL\r\nSET CODEX_HOME=C:\\codex-home\r\n",
        );
        let with_argument = EXE_CMD.replace("\"   %*", "\" --profile work %*");
        let ps1_set_line =
            SCRIPT_PS1.replace("$ret=0\n", "$ret=0\n$env:CODEX_HOME=\"C:\\codex-home\"\n");
        // The template's lines out of order (`EXIT /b` moved before the launch line), or one repeated.
        let moved = SCRIPT_CMD
            .replace("EXIT /b\r\n", "")
            .replace("endLocal", "EXIT /b\r\nendLocal");
        let repeated = SCRIPT_CMD.replace("SETLOCAL\r\n", "SETLOCAL\r\nSETLOCAL\r\n");
        for (shim, text) in [
            (r"C:\npm\codex.cmd", moved.as_str()),
            (r"C:\npm\codex.cmd", repeated.as_str()),
            (r"C:\npm\codex.cmd", set_line.as_str()),
            (r"C:\npm\codex.cmd", with_argument.as_str()),
            (r"C:\npm\codex.ps1", ps1_set_line.as_str()),
            (r"C:\npm\codex.cmd", SCRIPT_PS1),
        ] {
            assert_eq!(
                shim_entry(Os::Windows, shim, &install(shim, text)),
                None,
                "{text}"
            );
        }
    }
}
