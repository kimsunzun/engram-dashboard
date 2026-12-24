# ADR-0543: removes from <worktree>\target\debug what no record names and nothing compiled since the last cleaning needs (plan.mjs).
#   Holds Cargo's own locks from the look at the running processes until the last folder is renamed out - a check without the lock
#   would let a build start in between. PowerShell because Node has no file lock. The deleting comes after the locks are released.
# -Launch   start this script again as a hidden process of its own and return (what cargo.mjs calls)
# -DryRun   print the plan, change nothing
# -Force    also when the last cleaning is less than a day old
param(
  [Parameter(Mandatory = $true)][string]$Root,
  [Parameter(Mandatory = $true)][string]$Node,
  [switch]$Launch,
  [switch]$DryRun,
  [switch]$Force
)

$ErrorActionPreference = 'Stop'

# Absolute, and with / only: a root that ends in \ (a subst drive) would escape the closing quote of the command lines below.
$Root = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Root) -replace '\\', '/'

if ($Launch) {
  # Start-Process with a window style goes through ShellExecute, which passes no handle on: whoever waits for the end of the build's
  # output must not wait for the cleaning. Another working directory, so that the cleaner does not hold the worktree's folder.
  $arguments = '-NoProfile -ExecutionPolicy Bypass -File "{0}" -Root "{1}" -Node "{2}"' -f $PSCommandPath, $Root, $Node
  Start-Process -FilePath powershell.exe -ArgumentList $arguments -WindowStyle Hidden -WorkingDirectory $env:SystemRoot
  exit 0
}

function Test-RealFolder([string]$path) {
  if (-not (Test-Path -LiteralPath $path -PathType Container)) { return $false }
  return -not ([IO.File]::GetAttributes($path) -band [IO.FileAttributes]::ReparsePoint)
}

function Write-CleanLog([string]$text) {
  Write-Output $text
  $line = [DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ss.fffZ') + ' clean: ' + ($text -replace '[\x00-\x1f]+', ' ')
  [IO.File]::AppendAllText((Join-Path $state 'log.txt'), $line + "`n")
}

function Get-LastCleaningText {
  if (-not (Test-Path -LiteralPath $lastCleaning)) { return 'never' }
  return [DateTimeOffset]::FromUnixTimeMilliseconds([long][IO.File]::ReadAllText($lastCleaning)).ToString('yyyy-MM-dd HH:mm') + 'Z'
}

# Without a window: this process has none, and a console child would open one.
function Invoke-Cli([string]$arguments) {
  $info = New-Object Diagnostics.ProcessStartInfo $Node, ('"{0}" {1}' -f (Join-Path $PSScriptRoot 'cli.mjs'), $arguments)
  $info.UseShellExecute = $false
  $info.CreateNoWindow = $true
  $info.RedirectStandardOutput = $true
  $info.RedirectStandardError = $true
  $info.StandardOutputEncoding = [Text.Encoding]::UTF8
  $info.StandardErrorEncoding = [Text.Encoding]::UTF8
  $process = [Diagnostics.Process]::Start($info)
  $errors = $process.StandardError.ReadToEndAsync()
  $output = $process.StandardOutput.ReadToEnd()
  $process.WaitForExit()
  if ($process.ExitCode -ne 0) { throw ('cli.mjs ' + $arguments + ': ' + $errors.Result) }
  return $output
}

# The same range Cargo locks (LockFileEx over the whole file), without waiting. $null = someone holds it.
function Open-CargoLock([string]$path) {
  $stream = [IO.File]::Open($path, 'OpenOrCreate', 'ReadWrite', 'ReadWrite, Delete')
  try { $stream.Lock(0, [long]::MaxValue) }
  catch [IO.IOException] { $stream.Dispose(); return $null }
  return $stream
}

# Whether a command line holds this folder or a path below it, in either slash direction and any case. A longer name that only begins
# the same (engram-dashboard, engram-dashboard-wt5) is another worktree.
function Test-NamesFolder([string]$commandLine, [string]$folder) {
  $name = [regex]::Escape(($folder -replace '[\\/]+', '\').TrimEnd('\'))
  return ($commandLine -replace '[\\/]+', '\') -match "$name(?![\w.-])"
}

# The program that uses this worktree's output now, or $null. A cargo of another worktree does not count: with several sessions
# building there is always one. $names = the worktree's names a command line may hold.
function Get-RunningReason([string]$built, [string[]]$names) {
  foreach ($p in Get-CimInstance Win32_Process -Property ProcessId, Name, ExecutablePath, CommandLine) {
    if ('cargo.exe', 'rustc.exe', 'rustdoc.exe' -contains $p.Name) {
      $line = $p.CommandLine
      if (-not $line) {
        # Mostly one that was just ending. One that still runs and cannot be read may be ours.
        $again = Get-CimInstance Win32_Process -Property ProcessId, CommandLine -Filter "ProcessId = $($p.ProcessId)"
        if (-not $again) { continue }
        $line = $again.CommandLine
        if (-not $line) { return "$($p.Name) runs with an unreadable command line (pid $($p.ProcessId))" }
      }
      foreach ($name in $names) {
        if (Test-NamesFolder $line $name) { return "$($p.Name) runs for this worktree (pid $($p.ProcessId))" }
      }
    }
    $image = "$($p.ExecutablePath)" -replace '^\\\\\?\\', ''
    if ($image.StartsWith($built, [StringComparison]::OrdinalIgnoreCase)) { return "$image runs (pid $($p.ProcessId))" }
  }
  return $null
}

# Windows names a running image by its real path, so the paths compared with it are real ones too, whatever junction or subst drive the
# caller came through. A command line keeps the name it was given: both names are looked for.
$names = @($Root)
$Root = (Invoke-Cli ('real-path "{0}"' -f $Root) | ConvertFrom-Json).path
$names += $Root
$debug = Join-Path $Root 'target\debug'
$state = Join-Path $debug '.engram-build-output'
$lastCleaning = Join-Path $state 'last-cleaning'

foreach ($folder in (Join-Path $Root 'target'), $debug, $state) {
  if (-not (Test-RealFolder $folder)) { Write-Output "left: $folder is not a real folder"; exit 3 }
}

$held = New-Object System.Collections.Generic.List[IO.FileStream]
try {
  $why = $null
  foreach ($name in '.cargo-build-lock', '.cargo-lock', '.cargo-artifact-lock') {
    $lock = Open-CargoLock (Join-Path $debug $name)
    if (-not $lock) { $why = "$name is held"; break }
    $held.Add($lock)
  }
  # Several looks: a cargo test holds no lock, and between two test executables only a cargo runs that names no folder.
  for ($look = 1; -not $why -and $look -le 5; $look++) {
    if ($look -gt 1) { Start-Sleep -Milliseconds 500 }
    $why = Get-RunningReason ((Join-Path $debug 'build') + '\') $names
  }
  if (-not $why) {
    $started = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $json = Invoke-Cli ('plan "{0}"{1}' -f $Root, $(if ($Force) { ' --force' }))
    $plan = $json | ConvertFrom-Json
    $why = $plan.leave
  }
  if ($why) { Write-CleanLog "left: $why; last cleaning $(Get-LastCleaningText)"; exit 3 }
  if ($DryRun) { Write-Output $json; exit 0 }
  $planned = $clock.ElapsedMilliseconds

  $trash = Join-Path $state 'trash'
  if (-not (Test-Path -LiteralPath $trash)) { [void](New-Item -ItemType Directory -Path $trash) }
  if (-not (Test-RealFolder $trash)) { throw "$trash is not a real folder" }
  $trash = Join-Path $trash "$started"
  [void](New-Item -ItemType Directory -Path $trash)
  $moved = 0
  $stayed = 0
  foreach ($relative in @($plan.units) + @($plan.incremental)) {
    $folder = Join-Path $debug $relative
    if (-not (Test-RealFolder $folder)) { $stayed++; continue }
    # In use after all: it stays, and the next cleaning tries again.
    try { [IO.Directory]::Move($folder, (Join-Path $trash "$moved")); $moved++ } catch { $stayed++ }
  }
  foreach ($record in @($plan.records)) { [IO.File]::Delete((Join-Path $state $record)) }
  [IO.File]::WriteAllText($lastCleaning, "$started")
  $renamed = $clock.ElapsedMilliseconds
}
catch {
  Write-CleanLog "failed: $($_.Exception.Message)"
  exit 1
}
finally {
  foreach ($lock in $held) { $lock.Dispose() }
}

try {
  $left = (Invoke-Cli ('empty-trash "{0}"' -f $Root) | ConvertFrom-Json).left
  $times = "planned in $planned ms, renamed in $($renamed - $planned) ms, deleted in $($clock.ElapsedMilliseconds - $renamed) ms"
  Write-CleanLog ("removed $moved folders of $(@($plan.units).Count) units and $(@($plan.incremental).Count) incremental, " +
    "$(@($plan.records).Count) records; kept $($plan.kept) units; not renamed $stayed, not deleted $left; $times")
}
catch {
  Write-CleanLog "failed after the renames: $($_.Exception.Message)"
  exit 1
}
