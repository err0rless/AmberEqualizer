#!/usr/bin/env bash
# Runs the eq-audio tests natively on Windows, including those using devices and
# the plugin library. Arguments go to the test program, e.g. a name filter.
set -euo pipefail
cd "$(dirname "$0")/.."
exe=$(scripts/windows-cargo.sh test -p eq-audio --no-run --message-format=json |
    python3 -c 'import json,sys
for line in sys.stdin:
    path = json.loads(line).get("executable")
    if path: print(path)')
dir=$(wslpath "$(cd /mnt/c && cmd.exe /c 'echo %TEMP%' 2>/dev/null | tr -d '\r')")/rust-eq-dev
mkdir -p "$dir"
cp "$exe" "$dir/eq-audio-tests.exe"
scripts/windows-cargo.sh build -p eq-bridge --release
cp "${CARGO_TARGET_DIR:-target/windows}/x86_64-pc-windows-msvc/release/eq_bridge.dll" "$dir/"
cd "$dir"
export RUST_EQ_PLUGIN=eq_bridge.dll RUST_EQ_BRIDGE_TEST=1
export WSLENV=RUST_EQ_PLUGIN:RUST_EQ_BRIDGE_TEST:RUST_EQ_SECONDS
timeout $((${RUST_EQ_SECONDS:-0} + 50)) ./eq-audio-tests.exe --include-ignored --nocapture "$@" 2>&1 | tr -d '\r'
