#!/bin/bash
# Throwaway PC-link soak (T-312 - T-314) - not for merge. Build first: node scripts/build-plugins.mjs; cargo test -p engram-dashboard-daemon --lib --no-run
# run.sh <out-name> <test-suffix>   (env SOAK_* passes through) — link tests by name, kernel tests start with kernel_
cd "$(git rev-parse --show-toplevel)" || exit 1
mkdir -p target/soak/results target/soak/tmp
export TMP="$(cygpath -w "$PWD/target/soak/tmp")"; export TEMP="$TMP"
export RUST_LOG="${RUST_LOG:-warn}"
case "$2" in kernel_*) p=messaging_host::peer_mail_tests::soak::$2;; *) p=link::peer::runtime::tests::soak::$2;; esac
exe=$(ls -t target/debug/build/engram-dashboard-daemon/*/out/engram_dashboard_daemon-*.exe | head -1)
out=target/soak/results/$1
"$exe" "$p" --exact --ignored --nocapture > "$out.log" 2> "$out.err"
rc=$?
grep -ho 'SOAK {.*' "$out.log" | sed 's/^SOAK //' > "$out.json"
echo "$1 rc=$rc err_lines=$(wc -l < "$out.err") $(grep -E '^test result' "$out.log")"
