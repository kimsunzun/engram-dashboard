#!/usr/bin/env pwsh
# scripts/build-release.ps1 — ADR-0100 release packaging (portable-folder-only).
#
# ★ADR-0100 invariant (this script owns it) — co-location★
#   A release ships not as an installer/sidecar but as "only what is needed in one folder". The four exes, prompts/, defaults/,
#   plugins/, the host lock and runtime/ **must live together in the same directory (release/)** so that they can find each other at runtime:
#     - The running app (engram-dashboard.exe) spawns the sibling engram-dashboard-daemon.exe.
#     - The tray-only launcher (engram-tray.exe) starts the sibling engram-dashboard.exe with --hidden (ADR-0443).
#     - The daemon finds the sibling engram.exe (control-plane CLI) with locate_send_exe(current_exe().parent()) (ADR-0086 F1).
#       ★The source of truth for that file name is the agent's CLI_EXE_NAME★ — the manifest below is a hand copy of that value.
#       A mismatch usually breaks loudly: if the [[bin]] is renamed, the --bin argument of the build step below fails, and if only the constant
#       drifts, CI's shipped-file-name guard test (crates/engram-dashboard-cli/tests/engram_cli.rs) goes red.
#       ★But there is one quiet hole — stale files in the cargo output directories★: this script does not
#       clean target/release or target/release-dist, so if an exe with the old name is left over and you fix only the manifest below to that old name,
#       both the existence check and the tripwire pass and **that stale binary gets packaged as is** (even though the build did not
#       update that file). When you fix the manifest, check the output directory too.
#     - defaults/ holds the shipped originals of the asset library's built-in mount (built-in/…, the priming defaults/instructions/priming.md included),
#       found relative to find_install_root (data_dir::find_builtin_dir — ADR-0327 · ADR-0370 · ADR-0515); the daemon copies them into the
#       data folder's built-in copy at start. The file list is $ExpectedBuiltins below, which tests keep equal to the repo's defaults/
#       (asset-library defaults.rs · daemon data_dir.rs). A missing shipped file will not block a launch (builtin-unavailable — ADR-0361),
#       so the tripwire below is what keeps a release from shipping without one.
#       ★A release anchors every install resource on the exe folder★ (data_dir::install_root_of — ADR-0516): the daemon this script
#       builds with ENGRAM_RELEASE_BUILD reads prompts/, defaults/, plugins/, the host lock and runtime/ beside its exe wherever the
#       folder is unpacked — inside a checkout (launch\release of launch\build.bat), under target\ or anywhere else. Only a daemon
#       built without the variable (a checkout build) walks up to a repository's files.
#     - plugins/builtin-agent-harnesses/ ($ExpectedPluginFiles: plugin.toml, harnesses.wasm, runtime.lock.toml and each adapter's
#       runtime/<adapter>/package.json + package-lock.json) is the built-in agent harness plugin (ADR-0436): claude and
#       codex launch through it. A release daemon scans the plugins/ folder beside its exe (data_dir::find_install_plugins_dir),
#       whether or not it is there; the folder name is plugin-host BUILTIN_PLUGIN_FOLDER. scripts/build-plugins.mjs builds the module (build output, not in the
#       repository). Without the folder those ids do not exist in the release; without the module they are error rows.
#     - The runtime store (ADR-0469) installs the Node.js and the ACP adapters that built-in chat runs on from the host lock
#       <exe folder>/runtime.lock.toml ($HostLockName — the daemon's runtime_wiring::HOST_LOCK_FILE, on the anchor of defaults/)
#       and the plugin's runtime.lock.toml + the npm pair in the folder each adapter's dir key names (plugin-host demand.rs).
#       Without them every built-in chat agent fails at spawn. The daemon's data_dir.rs test scans a layout of exactly these files.
#     - runtime/ ($RuntimeDirName — runtime_wiring::BUNDLE_DIR; $ExpectedRuntimeFiles) is the built-in runtime bundle (ADR-0516): the
#       pinned Node.js archive and one archive per built-in adapter, written with bundle.toml by the runtime-bundle builder (an
#       agent-crate bin built and run below, never shipped). A release daemon copies Node and the built-in adapters from it into
#       its data folder and never downloads them — a missing or damaged runtime/ fails them with the reinstall reason.
#     - The daemon reads prompts/engram-help.md, the body of the `engram help` screen, on the exe-folder anchor on every request and serves it as /control/help
#       (ADR-0092-family externalization · ADR-0285 — engram.exe only asks the daemon for the screen and does not read this file).
#       ★There is no copy★ — in a distribution missing this file, every help call is answered with a bounce (INTERNAL). The tripwire below is the
#       device that makes that failure happen before shipping, not in front of an agent after.
#   So the manifest (EXPECTED_* in this script) is the single source of "what do we ship". When you change the manifest,
#   always re-check that the co-location invariant above is not broken. tauri.conf.json is left untouched (formal bundling is deferred).
#
# Build outputs (ADR-0516 decision 3): the shell stays in target\release ($TargetRel, which only ever holds checkout builds); the
#   daemon (built with ENGRAM_RELEASE_BUILD, set around its cargo call only), the CLI, the tray launcher and the runtime-bundle builder
#   go to <cargo target dir>\release-dist.
#
# Usage: `pwsh scripts/build-release.ps1` from anywhere in the project root. cwd does not matter (paths are relative to the script location).
#   If -OutDir sets the assembly location, output can go outside the repo too (for test convenience — used by the local\ launcher).

# param() must be the first executable statement of the script (comments and blank lines may precede it) — any statement placed above it fails parsing.
param([string]$OutDir = '')

$ErrorActionPreference = 'Stop'

# ── Path anchor (do not trust cwd — find the project root relative to the script's own location) ─────────────
$ScriptDir   = $PSScriptRoot                              # <root>/scripts
$ProjectRoot = Split-Path -Parent $ScriptDir             # <root>
# Assembly output (clean regeneration). Parameterized with -OutDir so assembly can also run outside the repo.
#   When unspecified, falls back to the old repo-root release/ (a bare call behaves as before).
#   The GetFullPath 2-arg overload makes a relative path absolute against the caller cwd — Resolve-Path throws on a path that does not exist yet,
#   and the release directory may not exist at this point, so it is not used.
if (-not [string]::IsNullOrWhiteSpace($OutDir)) {
    $ReleaseDir = [System.IO.Path]::GetFullPath($OutDir, (Get-Location).Path)
} else {
    $ReleaseDir = Join-Path $ProjectRoot 'release'
}
$PromptsSrc  = Join-Path $ProjectRoot 'prompts'
# The daemon's data_dir::BUILTIN_DIR — a daemon test reads this line.
$BuiltinDirName = 'defaults'
$BuiltinSrc  = Join-Path $ProjectRoot $BuiltinDirName
# The daemon's data_dir::PLUGINS_DIR and plugin-host BUILTIN_PLUGIN_FOLDER.
$PluginsDirName    = 'plugins'
$BuiltinPluginName = 'builtin-agent-harnesses'
$BuiltinPluginSrc  = Join-Path (Join-Path $ProjectRoot $PluginsDirName) $BuiltinPluginName
# The daemon's runtime_wiring::HOST_LOCK_FILE — copied from the project root to the top of the release.
$HostLockName = 'runtime.lock.toml'
$HostLockSrc  = Join-Path $ProjectRoot $HostLockName
# The daemon's runtime_wiring::BUNDLE_DIR — the built-in runtime bundle's folder at the top of the release.
$RuntimeDirName = 'runtime'
# $TargetRel (the cargo output release directory) is not hardcoded — it is fixed below by measuring with cargo metadata (FIX-2).

# ── manifest: the exact set that goes into the release folder (single source). exe = from target/release (the shell) or target/release-dist (daemon · CLI · tray launcher), prompt = from prompts/, built-in = from defaults/, doc = from the step (0.2) output, runtime = from the step (0) output. ──
$ExpectedExes    = @('engram-dashboard.exe', 'engram-dashboard-daemon.exe', 'engram.exe', 'engram-tray.exe')
$ExpectedPrompts = @('engram-help.md')
# Paths relative to defaults/, '/'-separated — each one's path in the built-in mount (ADR-0520 decision 2).
# ADR-0368
$ExpectedBuiltins = @('presets/default.yaml', 'instructions/priming.md', 'settings/default.yaml')
# The built-in plugin's files, '/'-separated paths relative to its folder: its manifest, the module the manifest's `wasm` key
#   names, its runtime lock and the npm pair of each adapter that lock names.
# ADR-0436
# ADR-0469
$ExpectedPluginFiles = @('plugin.toml', 'harnesses.wasm', 'runtime.lock.toml', 'runtime/claude-agent-acp/package.json', 'runtime/claude-agent-acp/package-lock.json', 'runtime/codex-acp/package.json', 'runtime/codex-acp/package-lock.json')
# The built-in runtime bundle's files, '/'-separated paths relative to runtime/: the builder's bundle.toml, the Node.js archive the
#   host lock pins for win-x64, and one archive per adapter the built-in plugin's lock names, named after the first 12 hex digits of
#   that adapter's package-lock.json SHA-256. A literal list — a daemon test checks it against the locks, so a lock bump fails until
#   it is edited.
# ADR-0516
$ExpectedRuntimeFiles = @('bundle.toml', 'node-v24.23.0-win-x64.zip', 'adapters/builtin-agent-harnesses/claude-agent-acp-1468ee9f8315.tar.gz', 'adapters/builtin-agent-harnesses/codex-acp-6bd4f8676059.tar.gz')
# ADR-0294 · ADR-0100: third-party license notices — the runtime does not read them, so they are unrelated to the co-location invariant above, and are only
#   shipped at the top level next to the exes (the manifest tripwire sees them together with the other items). Not kept in the repository — step (0.2) below regenerates them on every build.
$NoticeName      = 'THIRD_PARTY_LICENSES.txt'
$ExpectedDocs    = @($NoticeName)

function Fail([string]$msg) {
    Write-Host "[build-release] failed: $msg" -ForegroundColor Red
    exit 1
}

# Check the exit code directly at every build step ($LASTEXITCODE — native exes are not caught by $ErrorActionPreference).
# FIX-4: reset $LASTEXITCODE to 0 before entering the block. This gate depends on the implicit invariant that "the block ends with a native exe" —
#   if some step-block ever ends with a PowerShell cmdlet, the previous native
#   exit code stays and causes false positives/misses. The reset shuts out inheriting a stale exit code at the source.
function Invoke-Step([string]$label, [scriptblock]$block) {
    Write-Host "[build-release] $label ..." -ForegroundColor Cyan
    $global:LASTEXITCODE = 0
    & $block
    if ($LASTEXITCODE -ne 0) { Fail "$label (exit $LASTEXITCODE)" }
}

# The tree under $Dir against $Expected ('/'-separated relative paths): each one present, no other file, and no directory
#   that is not the parent of one of them — an empty stray folder would pass a file-only comparison. Returns the problems.
function Compare-ReleaseTree([string]$Dir, [string[]]$Expected, [string]$Label) {
    $problems = @()
    $relOf = { param($full) $full.Substring($Dir.Length + 1).Replace('\', '/') }
    $files = @(Get-ChildItem -Force -Recurse -File      -Path $Dir | ForEach-Object { & $relOf $_.FullName })
    $dirs  = @(Get-ChildItem -Force -Recurse -Directory -Path $Dir | ForEach-Object { & $relOf $_.FullName })
    $expectedDirs = @()
    foreach ($rel in $Expected) {
        for ($cut = $rel.LastIndexOf('/'); $cut -gt 0; $cut = $rel.LastIndexOf('/', $cut - 1)) {
            $expectedDirs += $rel.Substring(0, $cut)
        }
    }
    foreach ($rel in $Expected) {
        if ($files -notcontains $rel) { $problems += "missing ($Label): $rel" }
    }
    foreach ($f in $files) {
        if ($Expected -notcontains $f) { $problems += "extra ($Label file): $f" }
    }
    foreach ($d in $dirs) {
        if ($expectedDirs -notcontains $d) { $problems += "extra ($Label dir): $d" }
    }
    $problems
}

Write-Host "[build-release] ADR-0100 portable release assembly started — root=$ProjectRoot" -ForegroundColor Green
Write-Host "[build-release] assembly location (release dir) = $ReleaseDir" -ForegroundColor Green

# Safety guard: $ReleaseDir is deleted wholesale with Remove-Item -Recurse -Force in step (b) below — -OutDir is now a
#   caller-supplied path, so a mistake with a drive root or the project root would blow that folder away. Only catastrophic values (drive
#   root · ProjectRoot) are rejected and normal subfolders pass through untouched (no friction for trusted local use).
if ($ReleaseDir -eq [System.IO.Path]::GetPathRoot($ReleaseDir) -or $ReleaseDir -eq $ProjectRoot) {
    Fail "dangerous -OutDir: '$ReleaseDir' — a drive root/the project root cannot be the target of a clean regeneration (recursive delete)"
}

# ── Measure the cargo output directory (FIX-2: no assuming) ──────────────────────────────────────────────
#   `target/release` is only the default — CARGO_TARGET_DIR / .cargo/config.toml build.target-dir can
#   redirect the output elsewhere. If hardcoded, in such an environment a "stale exe at the assumed path" passes the existence check,
#   the latest build lands elsewhere, and the stale binary is shipped quietly. cargo metadata respects this redirection,
#   so target_directory is measured and fixed.
$metaJson = & cargo metadata --format-version 1 --no-deps --manifest-path (Join-Path $ProjectRoot 'Cargo.toml')
if ($LASTEXITCODE -ne 0) { Fail "cargo metadata failed (exit $LASTEXITCODE)" }
try {
    $meta = $metaJson | ConvertFrom-Json
} catch {
    Fail "failed to parse the cargo metadata output: $($_.Exception.Message)"
}
$TargetDir = $meta.target_directory
if ([string]::IsNullOrWhiteSpace($TargetDir)) { Fail 'cargo metadata has no target_directory' }

# If CARGO_BUILD_TARGET (a non-host triple) is set, the release directory becomes target/<triple>/release.
#   The target_directory in metadata does not include this triple segment, so it is inserted explicitly so that a stale binary
#   is not quietly shipped. (This script does not pass a --target flag, so it looks only at the env.)
$BuildTargetTriple = $env:CARGO_BUILD_TARGET
if (-not [string]::IsNullOrWhiteSpace($BuildTargetTriple)) {
    Write-Host "[build-release] CARGO_BUILD_TARGET=$BuildTargetTriple detected — the triple segment is applied to the release path" -ForegroundColor Yellow
    $TargetRel = Join-Path (Join-Path $TargetDir $BuildTargetTriple) 'release'
} else {
    $TargetRel = Join-Path $TargetDir 'release'
}
Write-Host "[build-release] cargo target release dir = $TargetRel" -ForegroundColor Gray

# ── release-dist: the daemon's, the CLI's and the builder's own cargo output (ADR-0516 decision 3) ─────────────────
#   The daemon is built there with ENGRAM_RELEASE_BUILD, the CLI, the tray launcher and the runtime-bundle builder by their own calls
#   without it (they share the release units). $TargetRel then only ever holds checkout builds: run-release.bat and rebuild-run-release.bat run an
#   unflagged daemon there, and a concurrent rebuild-run-release.bat cannot swap one in between the flagged build and the copy. The
#   shell stays in $TargetRel — tauri build picks its own cargo output folder. The triple segment goes in as for $TargetRel.
$ReleaseDistDir = Join-Path $TargetDir 'release-dist'
if (-not [string]::IsNullOrWhiteSpace($BuildTargetTriple)) {
    $ReleaseDistRel = Join-Path (Join-Path $ReleaseDistDir $BuildTargetTriple) 'release'
} else {
    $ReleaseDistRel = Join-Path $ReleaseDistDir 'release'
}
Write-Host "[build-release] release-dist dir (daemon, CLI, tray launcher, builder) = $ReleaseDistRel" -ForegroundColor Gray
# Where each shipped exe is built.
$ExeSourceDirs = @{ 'engram-dashboard.exe' = $TargetRel; 'engram-dashboard-daemon.exe' = $ReleaseDistRel; 'engram.exe' = $ReleaseDistRel; 'engram-tray.exe' = $ReleaseDistRel }
if (-not (Test-Path -LiteralPath $HostLockSrc -PathType Leaf)) { Fail "host runtime lock missing: $HostLockSrc" }

# ── (0) The built-in runtime bundle — before the notices, which read it (ADR-0516) ───────────────────────────
#   The runtime-bundle builder (an agent-crate bin, never shipped) installs Node.js and every adapter the built-in plugin's lock
#   names into a scratch store — verified downloads, so nodejs.org and registry.npmjs.org must be reachable —, packs them with
#   bundle.toml, checks the result and only then publishes it as $BundleOut. It refuses an existing output, so ★the previous edition
#   is deleted first★ (the stale rule of the notice below). A $BundleOut.building-* folder beside it is left alone: a killed run's
#   leftover is never read, and one may be another run's live staging.
$BundleOut = Join-Path $TargetDir 'runtime-bundle'
Invoke-Step 'cargo build runtime-bundle builder (engram-dashboard-agent)' {
    & cargo build --release --manifest-path (Join-Path $ProjectRoot 'Cargo.toml') --target-dir $ReleaseDistDir `
        -p engram-dashboard-agent --bin runtime-bundle
}
if (Test-Path -LiteralPath $BundleOut) { Remove-Item -Recurse -Force -LiteralPath $BundleOut }
Invoke-Step 'build the runtime bundle (runtime-bundle build)' {
    & (Join-Path $ReleaseDistRel 'runtime-bundle.exe') build --out $BundleOut --host-lock $HostLockSrc --plugin $BuiltinPluginSrc
}
$bundleProblems = @(Compare-ReleaseTree $BundleOut $ExpectedRuntimeFiles 'runtime bundle')
if ($bundleProblems.Count -gt 0) {
    Fail "the runtime bundle differs from `$ExpectedRuntimeFiles (a lock bump needs the list edited): $($bundleProblems -join '; ')"
}

# ── (0.2) Generate third-party notices — before the long build (ADR-0294) ──────────────────────────────────
#   Failures such as a license outside the allowed set or a package with no license text stop here, not after a build of tens of minutes. The prerequisites (cargo-about and
#   node_modules after `npm ci`) and the failure conditions are defined in the generator's header. CI runs the same generator on every push in the gates job too.
#   The output goes under the cargo output directory (outside the repository · fresh on every build). ★Delete the previous edition first★ — so that even if generation ends
#   without having updated that file, a stale notice does not pass the existence check and ship (the same kind as the stale hole for exes below).
#   It reads the bundle of stage (0) for the notices of what the bundle ships (Node.js and the adapters' npm packages — ADR-0516 decision 12).
$DocsSrc    = Join-Path $TargetDir 'third-party-licenses'
$NoticeFile = Join-Path $DocsSrc $NoticeName
if (Test-Path -LiteralPath $NoticeFile) { Remove-Item -Force -LiteralPath $NoticeFile }
Invoke-Step 'generate third-party notice (gen-third-party-licenses.mjs)' {
    & node (Join-Path $ScriptDir 'gen-third-party-licenses.mjs') $NoticeFile $BundleOut
}

# ── (0.5) The built-in plugin's module (ADR-0436) ─────────────────────────────────────────────────────────
#   ★Delete the previous module first★ — the same stale hole as the notice above: a build that ends without writing it must not
#   leave an old module to pass the existence check. Needs the wasm32-wasip2 target (`rustup target add wasm32-wasip2`).
$BuiltinModule = Join-Path $BuiltinPluginSrc 'harnesses.wasm'
if (Test-Path -LiteralPath $BuiltinModule) { Remove-Item -Force -LiteralPath $BuiltinModule }
Invoke-Step 'build plugin modules (build-plugins.mjs)' {
    & node (Join-Path $ScriptDir 'build-plugins.mjs') --locked
}

# ── (a) UI app: embed dist/ with a Tauri CLI production build (FIX-5, ADR-0100) ──────────────────
#   ★Production context invariant★: plain `cargo build --release -p engram-dashboard` (the old Option A) cannot put Tauri into
#   the production context — that exe does not embed frontendDist and loads devUrl (http://localhost:1420),
#   so when run as a release it shows only a "connection refused" screen for lack of a dev server, and the daemon does not start.
#   Only the Tauri CLI (`tauri build`) does the production context, the frontendDist embed and the beforeBuildCommand run.
#   So Option B: compile with `npm run tauri -- build --no-bundle` (= tauri build --no-bundle).
#     - tauri build itself runs the beforeBuildCommand (`npm run build`) from tauri.conf.json to bake dist/
#       first and then embeds frontendDist (../dist) into the exe → a separate npm run build step is unnecessary (removed).
#     - --no-bundle: compiles only the exe and skips MSI/NSIS installer bundling (because this is a portable-folder distribution).
#   ★--all-targets forbidden★ (see the daemon step) does not apply to tauri build — the CLI compiles only the UI app crate.
# FIX-1: unlike cargo, npm has no --manifest-path anchor, so run from the CALLER cwd it builds the wrong package.
#   Push/Pop-Location pins the working directory to $ProjectRoot so that tauri.conf.json is picked up for certain.
Invoke-Step 'tauri build UI app (npm run tauri -- build --no-bundle)' {
    Push-Location $ProjectRoot
    try { & npm run tauri -- build --no-bundle } finally { Pop-Location }
}
# Sanity check that tauri build baked and embedded the frontend via beforeBuildCommand — if dist/index.html is absent it is a sign that
#   the frontendDist embed did not happen (risk of shipping an exe with an empty frontend).
if (-not (Test-Path (Join-Path $ProjectRoot 'dist\index.html'))) {
    Fail 'dist/index.html missing — the beforeBuildCommand (frontend build) of tauri build did not produce its output (risk of a failed embed)'
}

# ── (a) Release binaries: daemon + CLI + tray launcher, into release-dist ─────────────────────────────────────────────────
#   The daemon and the CLI are **two packages** separate from the UI app (engram-dashboard-daemon · engram-dashboard-cli — ADR-0273)
#    — tauri build does not build them, so they are compiled separately, each with --target-dir $ReleaseDistDir (ADR-0516 decision 3).
#    The tray launcher (engram-dashboard-tray-launch → engram-tray.exe, ADR-0443) is a third package, built the same way with its own call.
#   Build only with an **explicit --bin** (the measurement-only bins (saturation-pilot/roundtrip-smoke)
#    are already excluded from the release graph by required-features=test-harness, but an explicit --bin shuts out any chance of them flowing in).
#   ★--all-targets forbidden★: through the unification of the daemon crate's self-dev-dependency (test-harness · test-support), the
#    yield-seam hook can get baked into the operational binary, and the daemon lib of that call is built holding even the in-process test server
#    (Cargo.toml warning · ADR-0286). The commands below do not use --all-targets.
#   ★Do not put these calls in one Invoke-Step block★: Invoke-Step looks at $LASTEXITCODE only once after the block ends
#    — the success of the later call covers up the failure of the earlier one, and the existence check below accepts a stale exe left by a previous build.
#    Nor are they merged into one cargo call (two -p) — the shipped engram.exe must be built with the CLI package's own graph (the one
#    that `-p engram-dashboard-cli` alone measures in tests), but with one call the features merge and it is built with the daemon's feature set.
#   ★ENGRAM_RELEASE_BUILD is set for the daemon's cargo call only★ (ADR-0516 decision 2): the previous value is saved, the variable set,
#    cargo run, and the previous value restored (or the variable removed) in a finally — neither the caller's shell (an interactive pwsh
#    that dot-sources or &-calls this script) nor the later steps keep it. The daemon reads it at compile time (data_dir::RELEASE_BUILD),
#    rustc records that read, so cargo rebuilds the daemon when it appears or disappears. No other script or workflow names it (a daemon test).
Invoke-Step 'cargo build daemon (engram-dashboard-daemon, release flag)' {
    $previousReleaseFlag = $env:ENGRAM_RELEASE_BUILD
    try {
        $env:ENGRAM_RELEASE_BUILD = '1'
        & cargo build --release --manifest-path (Join-Path $ProjectRoot 'Cargo.toml') --target-dir $ReleaseDistDir `
            -p engram-dashboard-daemon --bin engram-dashboard-daemon
    } finally {
        if ($null -eq $previousReleaseFlag) { Remove-Item Env:ENGRAM_RELEASE_BUILD -ErrorAction SilentlyContinue }
        else { $env:ENGRAM_RELEASE_BUILD = $previousReleaseFlag }
    }
}
Invoke-Step 'cargo build cli (engram-dashboard-cli)' {
    & cargo build --release --manifest-path (Join-Path $ProjectRoot 'Cargo.toml') --target-dir $ReleaseDistDir `
        -p engram-dashboard-cli --bin engram
}
Invoke-Step 'cargo build tray launcher (engram-dashboard-tray-launch)' {
    & cargo build --release --manifest-path (Join-Path $ProjectRoot 'Cargo.toml') --target-dir $ReleaseDistDir `
        -p engram-dashboard-tray-launch --bin engram-tray
}

# ── Confirm output exe locations (no assuming — check that the actual files exist) ───────────────────────────────────
foreach ($exe in $ExpectedExes) {
    $p = Join-Path $ExeSourceDirs[$exe] $exe
    if (-not (Test-Path $p)) { Fail "built exe missing: $p (the build did not produce this binary)" }
}
# Latin-1 maps each byte to one char, so an ordinal search of the text is a byte search.
function Test-ExeHolds([string]$exe, [string]$marker) {
    $text = [System.Text.Encoding]::Latin1.GetString([System.IO.File]::ReadAllBytes($exe))
    $text.Contains($marker, [System.StringComparison]::Ordinal)
}
# ── ADR-0469: the shipped daemon is not a runtime-fixtures build ─────────────────────────────────────────────
#   That test-only feature reads test environment variables and takes a loopback http server. Its exe holds the bytes of
#   runtime_wiring::FIXTURE_MARKER and a plain build does not; the value is read from the code, so the two cannot drift.
#   Checked on the build output here (before the long assembly) and again on the copy in the release folder (what ships).
$WiringSrc = Join-Path $ProjectRoot 'crates/engram-dashboard-daemon/src/runtime_wiring.rs'
$markerMatch = [regex]::Match((Get-Content -LiteralPath $WiringSrc -Raw), 'pub const FIXTURE_MARKER: &str =\s*"([^"]+)";')
if (-not $markerMatch.Success) { Fail "FIXTURE_MARKER not found in $WiringSrc" }
$FixtureMarker = $markerMatch.Groups[1].Value
function Assert-NoFixtureMarker([string]$exe) {
    if (Test-ExeHolds $exe $FixtureMarker) {
        Fail "$exe holds FIXTURE_MARKER — a runtime-fixtures build must not ship (build it without that feature)"
    }
}
# ── ADR-0516: the shipped daemon is a release build ─────────────────────────────────────────────────────────
#   A daemon built with ENGRAM_RELEASE_BUILD holds the bytes of data_dir::RELEASE_MARKER and a checkout build does not; the value is
#   read from the code. A checkout daemon would read the repository's files when unpacked inside a checkout and download the built-ins
#   instead of copying them from runtime/. Checked on the build output here and again on the copy in the release folder.
$DataDirSrc = Join-Path $ProjectRoot 'crates/engram-dashboard-daemon/src/data_dir.rs'
$releaseMatch = [regex]::Match((Get-Content -LiteralPath $DataDirSrc -Raw), 'const RELEASE_MARKER: &str =\s*"([^"]+)";')
if (-not $releaseMatch.Success) { Fail "RELEASE_MARKER not found in $DataDirSrc" }
$ReleaseMarker = $releaseMatch.Groups[1].Value
function Assert-ReleaseMarker([string]$exe) {
    if (-not (Test-ExeHolds $exe $ReleaseMarker)) {
        Fail "$exe lacks RELEASE_MARKER — a daemon built without the release flag (a checkout build) must not ship"
    }
}
Assert-NoFixtureMarker (Join-Path $ReleaseDistRel 'engram-dashboard-daemon.exe')
Assert-ReleaseMarker (Join-Path $ReleaseDistRel 'engram-dashboard-daemon.exe')

foreach ($md in $ExpectedPrompts) {
    $p = Join-Path $PromptsSrc $md
    if (-not (Test-Path $p)) { Fail "prompt source missing: $p" }
}
foreach ($rel in $ExpectedBuiltins) {
    $p = Join-Path $BuiltinSrc $rel
    if (-not (Test-Path -LiteralPath $p -PathType Leaf)) { Fail "built-in source missing: $p" }
}
foreach ($doc in $ExpectedDocs) {
    $p = Join-Path $DocsSrc $doc
    if (-not (Test-Path $p)) { Fail "notice output missing: $p (stage (0.2) did not produce this file)" }
}
foreach ($f in $ExpectedPluginFiles) {
    $p = Join-Path $BuiltinPluginSrc $f
    if (-not (Test-Path -LiteralPath $p -PathType Leaf)) { Fail "built-in plugin file missing: $p (the module comes from stage (0.5), the rest from the repository)" }
}

# ── (b) release/ clean regeneration ────────────────────────────────────────────────────────────
#
# ★Block before deleting (load-bearing)★: Remove-Item -Recurse **can stop midway**. If the app is
#   running from that folder, the daemon holds data\daemon\run\daemon.json (ADR-0135 — no delete sharing), so the deletion is
#   refused, but by measurement the registry had already been deleted before that (measured in the layout where the registry was data\agents.json —
#   not re-measured at the current location data\daemon\state\). Result = only the agent registry is lost, and the build cannot even
#   start, with a raw PowerShell error. `launch\build.bat` does not taskkill and `launch\run.bat` launches the app from the same
#   folder, so "run it, then build again" is an ordinary entry path.
#   ★Do not fix this by quietly preserving data★: the clean regeneration deleting data with it is the behavior the ADR
#   intended. What is fixed here is only **stopping midway**, so it is refused before anything is touched.
if (Test-Path $ReleaseDir) {
    $locked = @()
    foreach ($f in @(Get-ChildItem -Force -Recurse -File -Path $ReleaseDir -ErrorAction SilentlyContinue)) {
        try {
            # Write access + no sharing = the closest question to "can this file be deleted".
            $h = [System.IO.File]::Open($f.FullName, 'Open', 'ReadWrite', 'None')
            $h.Close()
        } catch {
            # ★Count only sharing violations★: read-only attributes and permission denials (UnauthorizedAccessException) caught here are
            #   still deleted by Remove-Item -Force — reporting those as "another process is using it" blocks a perfectly good build
            #   for the wrong reason. A file that vanished during the check (FileNotFoundException) is no reason to block either.
            # ★InnerException must be unwrapped (measured)★: PowerShell wraps an exception thrown by a .NET **method** in
            #   MethodInvocationException, so `$_.Exception -is [IOException]` is false even for a sharing violation —
            #   without unwrapping, this guard catches nothing.
            $ex = $_.Exception
            while ($ex -and -not ($ex -is [System.IO.IOException]) -and $ex.InnerException) {
                $ex = $ex.InnerException
            }
            if (($ex -is [System.IO.IOException]) -and (Test-Path -LiteralPath $f.FullName)) {
                $locked += $f.FullName
            }
        }
    }
    if ($locked.Count -gt 0) {
        Write-Host "[build-release] another process is using the files below:" -ForegroundColor Yellow
        foreach ($l in $locked) { Write-Host "    $l" -ForegroundColor Yellow }
        Fail "cannot delete the release folder as a whole — fully quit the app (engram-dashboard.exe) and the daemon, then run again. (It stops before starting so a half-finished delete does not lose only the data)"
    }
    Remove-Item -Recurse -Force $ReleaseDir
}
New-Item -ItemType Directory -Path $ReleaseDir | Out-Null
$ReleasePrompts = Join-Path $ReleaseDir 'prompts'
New-Item -ItemType Directory -Path $ReleasePrompts | Out-Null
$ReleaseBuiltin = Join-Path $ReleaseDir $BuiltinDirName
New-Item -ItemType Directory -Path $ReleaseBuiltin | Out-Null
$ReleasePlugins = Join-Path $ReleaseDir $PluginsDirName
$ReleaseBuiltinPlugin = Join-Path $ReleasePlugins $BuiltinPluginName
New-Item -ItemType Directory -Path $ReleaseBuiltinPlugin | Out-Null
$ReleaseRuntime = Join-Path $ReleaseDir $RuntimeDirName

# ── (c) Copy only the manifest (nothing else) ───────────────────────────────────────────
foreach ($exe in $ExpectedExes)    { Copy-Item (Join-Path $ExeSourceDirs[$exe] $exe) $ReleaseDir }
foreach ($md in $ExpectedPrompts)  { Copy-Item (Join-Path $PromptsSrc $md) $ReleasePrompts }
foreach ($rel in $ExpectedBuiltins) {
    $dest = Join-Path $ReleaseBuiltin $rel
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $dest) | Out-Null
    Copy-Item -LiteralPath (Join-Path $BuiltinSrc $rel) -Destination $dest
}
foreach ($doc in $ExpectedDocs)    { Copy-Item (Join-Path $DocsSrc $doc) $ReleaseDir }
Copy-Item -LiteralPath $HostLockSrc -Destination $ReleaseDir
foreach ($f in $ExpectedPluginFiles) {
    $dest = Join-Path $ReleaseBuiltinPlugin $f
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $dest) | Out-Null
    Copy-Item -LiteralPath (Join-Path $BuiltinPluginSrc $f) -Destination $dest
}
foreach ($f in $ExpectedRuntimeFiles) {
    $dest = Join-Path $ReleaseRuntime $f
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $dest) | Out-Null
    Copy-Item -LiteralPath (Join-Path $BundleOut $f) -Destination $dest
}
# ADR-0469 · ADR-0516: the bytes that ship — the copied daemon, not only the build output above.
Assert-NoFixtureMarker (Join-Path $ReleaseDir 'engram-dashboard-daemon.exe')
Assert-ReleaseMarker (Join-Path $ReleaseDir 'engram-dashboard-daemon.exe')

# ── (d) Verify the manifest (tripwire): whether release/ is exactly the expected set — both missing and extra fail ───────
$errors = @()

# Top level: exactly the $ExpectedExes + $ExpectedDocs files + the host lock + the prompts/, defaults/, plugins/ and runtime/ directories. Any other file or directory is a stray.
# FIX-3: only enumerating hidden/system items too with -Force makes the tripwire's strictness actually hold (prevents evading it with a hidden stray).
$topFiles = @(Get-ChildItem -Force -File      -Path $ReleaseDir | ForEach-Object Name)
$topDirs  = @(Get-ChildItem -Force -Directory -Path $ReleaseDir | ForEach-Object Name)
$ExpectedTopFiles = @($ExpectedExes + $ExpectedDocs + $HostLockName)

foreach ($top in $ExpectedTopFiles) {
    if ($topFiles -notcontains $top) { $errors += "missing (top): $top" }
}
foreach ($f in $topFiles) {
    if ($ExpectedTopFiles -notcontains $f) { $errors += "extra (top file): $f" }
}
$ExpectedTopDirs = @('prompts', $BuiltinDirName, $PluginsDirName, $RuntimeDirName)
foreach ($d in $topDirs) {
    if ($ExpectedTopDirs -notcontains $d) { $errors += "extra (top dir): $d" }
}
foreach ($d in $ExpectedTopDirs) {
    if ($topDirs -notcontains $d) { $errors += "missing (top dir): $d/" }
}

# prompts/: exactly the .md files of $ExpectedPrompts, no subdirectories. ★Do not count them here★ — a number that was counted
#   falls behind every time the manifest grows (it actually did). The source of truth is the $ExpectedPrompts array above itself.
if (Test-Path $ReleasePrompts) {
    $pFiles = @(Get-ChildItem -Force -File      -Path $ReleasePrompts | ForEach-Object Name)
    $pDirs  = @(Get-ChildItem -Force -Directory -Path $ReleasePrompts | ForEach-Object Name)
    foreach ($md in $ExpectedPrompts) {
        if ($pFiles -notcontains $md) { $errors += "missing (prompts): $md" }
    }
    foreach ($f in $pFiles) {
        if ($ExpectedPrompts -notcontains $f) { $errors += "extra (prompts file): $f" }
    }
    foreach ($d in $pDirs) { $errors += "extra (prompts dir): $d" }
}

# defaults/: exactly the files of $ExpectedBuiltins (compared as '/'-separated relative paths), and no directory that is
#   not the parent of one of them — an empty stray folder would pass a file-only comparison.
if (Test-Path $ReleaseBuiltin) {
    $errors += @(Compare-ReleaseTree $ReleaseBuiltin $ExpectedBuiltins 'builtin')
}

# plugins/: exactly the built-in plugin's folder, holding exactly $ExpectedPluginFiles.
if (Test-Path $ReleasePlugins) {
    $plFiles = @(Get-ChildItem -Force -File      -Path $ReleasePlugins | ForEach-Object Name)
    $plDirs  = @(Get-ChildItem -Force -Directory -Path $ReleasePlugins | ForEach-Object Name)
    foreach ($f in $plFiles) { $errors += "extra (plugins file): $f" }
    foreach ($d in $plDirs) {
        if ($d -ne $BuiltinPluginName) { $errors += "extra (plugins dir): $d" }
    }
    if ($plDirs -notcontains $BuiltinPluginName) { $errors += "missing (plugins dir): $BuiltinPluginName/" }
    if (Test-Path $ReleaseBuiltinPlugin) {
        $errors += @(Compare-ReleaseTree $ReleaseBuiltinPlugin $ExpectedPluginFiles 'built-in plugin')
    }
}

# runtime/: exactly the files of $ExpectedRuntimeFiles (ADR-0516).
if (Test-Path $ReleaseRuntime) {
    $errors += @(Compare-ReleaseTree $ReleaseRuntime $ExpectedRuntimeFiles 'runtime')
}

if ($errors.Count -gt 0) {
    Write-Host "[build-release] manifest mismatch — cannot ship:" -ForegroundColor Red
    $errors | ForEach-Object { Write-Host "  - $_" -ForegroundColor Red }
    exit 1
}

# ── Success summary ────────────────────────────────────────────────────────────────────────────
Write-Host ''
Write-Host "[build-release] OK — release/ manifest matches (ADR-0100 co-location kept)" -ForegroundColor Green
Write-Host "  location: $ReleaseDir" -ForegroundColor Green
Get-ChildItem -Recurse -File -Path $ReleaseDir | ForEach-Object {
    $rel = $_.FullName.Substring($ReleaseDir.Length + 1)
    $kb  = [math]::Round($_.Length / 1KB, 1)
    Write-Host ("  {0,-40} {1,8} KB" -f $rel, $kb) -ForegroundColor Gray
}
exit 0
