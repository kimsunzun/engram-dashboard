@echo off
REM Release build + run. Builds the plugin modules, the RELEASE client shell AND the daemon + CLI binaries (all required),
REM kills THIS deployment's stale daemon so the freshly built one is used, then launches the exe.
REM
REM ★WHY build the daemon and the CLI separately (do not remove): `npm run tauri build` compiles ONLY the
REM   client shell (engram-dashboard.exe). engram-dashboard-daemon is a separate workspace member and only a
REM   dev-dependency of src-tauri, and engram-dashboard-cli (engram.exe, the control-plane CLI) is not a
REM   dependency of it at all, so `tauri build` produces neither. locate_daemon_exe() looks for the daemon
REM   RIGHT NEXT TO the app exe (current_exe().parent()), so it must land in target\release\ too.
REM   Without the daemon the release app cannot spawn it (ExeNotFound) and hosts no agents. The daemon in
REM   turn takes engram.exe from its own folder, so skipping the CLI leaves agents an OLD engram.exe (or
REM   none) with no build error.
REM
REM Release data dir = data\ NEXT TO the app exe, i.e. target\release\data; the portfile is
REM   data\daemon\run\daemon.json (ADR-0134; NOT the dev .engram-dev, and no longer %APPDATA%).
REM   scripts\engram.mjs finds that portfile on its own - just run `node scripts\engram.mjs list`.
REM ★Do NOT set ENGRAM_DATA_DIR to "point the CLI at" the release daemon (do not remove this warning):
REM   under ADR-0134 that variable is ALSO the single-instance scope, so setting it makes the next
REM   daemon claim a DIFFERENT folder - you silently get a second daemon with its own roster and no
REM   error. Let the CLI discover the portfile instead.
REM ★setlocal (do not remove)★: without it, RELEASE_DAEMON_EXE below survives into a SECOND run in the
REM   same cmd window. Combined with a failed Get-Process lookup that stale value makes the path check
REM   pass, so a pid we could NOT confirm gets killed - the exact opposite of what that check promises.
setlocal
cd /d "%~dp0.."
REM ★%CD%, not a %~dp0.. path (do not remove)★: this launcher lives in scripts\, so a %~dp0-relative
REM   path would carry a literal ".." segment. EXPECTED_DAEMON_EXE below is string-compared against the
REM   running process's own Path (canonical, no ".."), so the comparison would never match and every
REM   daemon kill would be silently skipped. Anchoring on %CD% after the cd gives a canonical root.
set "ROOT=%CD%"

REM ADR-0139 - launchers kill only their OWN deployment's daemon.
REM ★Kill ONLY THIS deployment's daemon - never go back to `taskkill /IM` (do not remove)★:
REM   by image name this killed EVERY daemon on the machine, including a dev one hosting live agents.
REM   Agents are CHILDREN of the daemon, so running this launcher while developing destroyed
REM   in-progress agent work (measured, not hypothetical).
REM   The daemon that owns this deployment records its pid in the portfile below. We kill that pid
REM   only after tasklist confirms it is STILL an engram-dashboard-daemon.exe AND its executable path
REM   matches THIS deployment's own daemon binary - pids get recycled, possibly by another deployment's
REM   daemon.exe on the same machine (dev and release now run simultaneously, each with its own Tauri
REM   identifier), and killing a stranger's process would be far worse than the stale-daemon bug this
REM   step exists for.
REM   Missing/unreadable portfile, a missing/zero/non-numeric pid, a dead pid, a different image name,
REM   or a different executable path => kill nothing and say so. If the kill itself fails (e.g. an
REM   elevated daemon), the script stops instead of silently building/launching against a still-locked
REM   binary.
set "RELEASE_PORTFILE=%ROOT%\target\release\data\daemon\run\daemon.json"
set "EXPECTED_DAEMON_EXE=%ROOT%\target\release\engram-dashboard-daemon.exe"
set "RELEASE_DAEMON_PID="
REM ★Pre-clear RELEASE_DAEMON_EXE too (do not remove)★: `for /f` does not run its body when the lookup
REM   fails, so an uninitialised variable keeps whatever was there before. The comment below promises
REM   "cannot confirm => stays empty => do not kill"; without this line that promise is false.
set "RELEASE_DAEMON_EXE="
if not exist "%RELEASE_PORTFILE%" goto :daemon_kill_no_portfile
REM ★Portfile path travels to PowerShell via env var, never interpolated into a quoted literal (do
echo [release] Hint: if a daemon from before the storage layout change is still running, stop it from the tray or Task Manager - it holds the exe.
REM   not revert)★: a checkout path containing an apostrophe (e.g. C:\O'Brien\Engram) would break out
REM   of a single-quoted -LiteralPath string built by text substitution, and a crafted path could
REM   inject PowerShell. $env:RELEASE_PORTFILE is read by PowerShell itself from the process
REM   environment, so cmd never places the raw path text inside the command string.
REM ★The [int] cast is a guard, not decoration★: whatever comes back is expanded UNQUOTED further
REM   down, so a portfile carrying a non-numeric "pid" would inject shell text - a failed cast throws
REM   into the catch and prints nothing. A missing pid field casts to [int]$null = 0, so it is caught
REM   by the SAME explicit "-eq 0" check as a literal 0 - both used to slip past as a bare "0" and
REM   reach the numeric gate below, producing the misleading "pid 0 is not a live daemon.exe" message.
for /f "usebackq delims=" %%P in (`powershell -NoProfile -Command "try { $j = ConvertFrom-Json (Get-Content -Raw -LiteralPath $env:RELEASE_PORTFILE); $p = [int]$j.pid; if ($p -eq 0) { throw 'missing or zero pid' }; $p } catch { }"`) do set "RELEASE_DAEMON_PID=%%P"
if "%RELEASE_DAEMON_PID%"=="" goto :daemon_kill_bad_pid
echo %RELEASE_DAEMON_PID%| findstr /R /C:"^[0-9][0-9]*$" >nul || goto :daemon_kill_bad_pid
REM ★/FO CSV is load-bearing★: tasklist's default table truncates the image column to 25 chars
REM   ("engram-dashboard-daemon.e"), so matching the full name against it never hits and every kill
REM   would be skipped. CSV prints the name in full.
tasklist /FI "PID eq %RELEASE_DAEMON_PID%" /FI "IMAGENAME eq engram-dashboard-daemon.exe" /NH /FO CSV | findstr /I /C:"engram-dashboard-daemon.exe" >nul || goto :daemon_kill_stale
REM ★Image-name match alone is not enough (do not remove)★: a stale portfile whose pid was recycled by
REM   ANOTHER deployment's daemon.exe on this machine (e.g. dev's, or a different checkout's) passes
REM   the pid+image-name filters above too. Confirm the running process's own executable path is THIS
REM   deployment's before killing it. Get-Process -Id throws access-denied for an elevated/foreign-
REM   session process; that is treated as "cannot confirm" (RELEASE_DAEMON_EXE stays empty), not as a
REM   pass. Residual TOCTOU (accepted, not closed here): the pid can be reassigned again in the window
REM   between this check and the taskkill call below.
for /f "usebackq delims=" %%E in (`powershell -NoProfile -Command "try { (Get-Process -Id $env:RELEASE_DAEMON_PID -ErrorAction Stop).Path } catch { }"`) do set "RELEASE_DAEMON_EXE=%%E"
if /I not "%RELEASE_DAEMON_EXE%"=="%EXPECTED_DAEMON_EXE%" goto :daemon_kill_path_mismatch
echo [release] Stopping this deployment's daemon (pid %RELEASE_DAEMON_PID%) so the freshly built one is used...
taskkill /PID %RELEASE_DAEMON_PID% /F >nul 2>&1
REM ★Verified by re-checking tasklist, not by trusting taskkill's own exit code (do not remove)★: if
REM   the kill silently fails (access denied, an elevated daemon), the OLD daemon keeps holding
REM   target\release's lock and the freshly built binary below is launched pointing at a stale daemon
REM   - the exact thing this whole step exists to prevent. Re-checking tasklist confirms the process
REM   is actually gone regardless of what taskkill itself reported.
tasklist /FI "PID eq %RELEASE_DAEMON_PID%" /FI "IMAGENAME eq engram-dashboard-daemon.exe" /NH /FO CSV | findstr /I /C:"engram-dashboard-daemon.exe" >nul && goto :daemon_kill_failed
goto :daemon_kill_done
:daemon_kill_no_portfile
echo [release] No daemon pid recorded for this deployment (target\release\data\daemon\run\daemon.json missing) - killing nothing.
goto :daemon_kill_done
:daemon_kill_bad_pid
echo [release] Portfile at %RELEASE_PORTFILE% has no usable pid (missing, zero, or non-numeric) - killing nothing.
goto :daemon_kill_done
:daemon_kill_stale
echo [release] Recorded pid %RELEASE_DAEMON_PID% is not a live engram-dashboard-daemon.exe - killing nothing.
goto :daemon_kill_done
:daemon_kill_path_mismatch
echo [release] Recorded pid %RELEASE_DAEMON_PID% is engram-dashboard-daemon.exe but not from this deployment (expected %EXPECTED_DAEMON_EXE%) - killing nothing.
goto :daemon_kill_done
:daemon_kill_failed
echo [release] FAILED to stop the stale daemon (pid %RELEASE_DAEMON_PID% still running) - access denied or an elevated daemon. Not building/launching: it would silently keep using the stale daemon's lock.
pause
exit /b 1
:daemon_kill_done

REM ADR-0439 - the wasm plugin modules are build outputs (gitignored) that the plugin host loads. A clean checkout has none,
REM   and a daemon without the built-in plugin's module has no claude or codex harness. --locked as in scripts\build-release.ps1.
echo [release] Building wasm plugins...
node scripts\build-plugins.mjs --locked
if errorlevel 1 ( echo [release] PLUGIN BUILD FAILED - not launching. & pause & exit /b 1 )

echo [release] Building client shell (release, --no-bundle for speed)...
call npm run tauri build -- --no-bundle
if errorlevel 1 ( echo [release] TAURI BUILD FAILED - not launching. & pause & exit /b 1 )

REM ★Two cargo invocations, the CLI on its own (do not merge)★: this writes target\release\, the folder
REM   scripts\build-release.ps1 packages, and a merged `-p daemon -p cli` build and a CLI-only build write the
REM   SAME unhashed target\release\engram.exe (measured 2026-10-08). Whether a later CLI-only build that cargo
REM   judges fresh rewrites that file is unverified, so - like the release script - never put a merged build
REM   there. Each call has its own errorlevel check so a daemon failure is not hidden by a CLI success.
echo [release] Building daemon binary (release, lands next to the app exe)...
cargo build --release -p engram-dashboard-daemon
if errorlevel 1 ( echo [release] DAEMON BUILD FAILED - not launching. & pause & exit /b 1 )
echo [release] Building CLI binary (release, lands next to the daemon exe)...
cargo build --release -p engram-dashboard-cli
if errorlevel 1 ( echo [release] CLI BUILD FAILED - not launching. & pause & exit /b 1 )

REM ★Launched detached (scripts\launch-detached.ps1) - do NOT go back to `start` (do not remove)★:
REM   launched from a terminal, the app becomes a DESCENDANT of that terminal and its output travels
REM   back up the pipe chain. That combination repeatedly crashed the terminal (measured 2026-08-16),
REM   taking the app down with it. The WMI path fixes BOTH halves - the app's wrapper cmd is created by
REM   WmiPrvSE.exe, so the app is outside our process tree, AND its output goes to a file only. `start` satisfies
REM   NEITHER.
REM ★`-Command`, not `-File` (do not remove)★: with -File, PowerShell takes every following argument
REM   as a literal string, so a comma-separated -EnvVars list collapses into ONE value. The debug port
REM   argument is then malformed, 9223 never opens, and the script still prints a PID - silent failure
REM   (measured 2026-08-17).
echo [release] Launching target\release\engram-dashboard.exe detached...
powershell -NoProfile -Command "& './scripts/launch-detached.ps1' -Exe 'target/release/engram-dashboard.exe' -EnvVars 'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9223'"
if errorlevel 1 ( echo [release] LAUNCH FAILED - see the log tail above. & pause & exit /b 1 )
echo.
echo [release] The PID above is the app. NOTE: closing this window does NOT stop it - close the app window.
echo [release] Launched. Full installers (msi/nsis): run "npm run tauri build" WITHOUT --no-bundle.
echo [release] This build's daemon.json -^> target\release\data\daemon\run\
pause
