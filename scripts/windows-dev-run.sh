#!/usr/bin/env bash
# Builds and starts a throwaway instance with its own settings and a fake
# Equalizer APO config directory, so the user's configuration stays untouched.
set -euo pipefail
cd "$(dirname "$0")/.."
scripts/windows-cargo.sh build -p eq-gui --release
temp=$(cd /mnt/c && cmd.exe /c 'echo %TEMP%' 2>/dev/null | tr -d '\r')
dir=$(wslpath "$temp")/rust-eq-dev
mkdir -p "$dir/apo"
# Only ever stops the instance started from this directory.
(cd "$dir" && powershell.exe -NoProfile -Command \
    'Get-Process rust-eq -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "*\rust-eq-dev\*" } | Stop-Process; Start-Sleep -Milliseconds 300')
[[ ${1:-} == --fresh ]] && rm -rf "$dir/data" "$dir/apo" && mkdir -p "$dir/apo"
cp target/windows/x86_64-pc-windows-msvc/release/rust-eq.exe "$dir/rust-eq.exe"
cp scripts/windows-shot.ps1 "$dir/"
export RUST_EQ_DATA="$temp\\rust-eq-dev\\data" RUST_EQ_APO_CONFIG="$temp\\rust-eq-dev\\apo"
export WSLENV=RUST_EQ_DATA:RUST_EQ_APO_CONFIG
cd "$dir"
nohup ./rust-eq.exe >"$dir/log.txt" 2>&1 &
sleep 2.5
