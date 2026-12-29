#!/usr/bin/env bash
# Runs all eq-audio tests natively on Windows, including those using devices.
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
cd "$dir"
timeout 50 ./eq-audio-tests.exe --include-ignored --nocapture 2>&1 | tr -d '\r'
