#!/usr/bin/env bash
# windows-shot.sh NAME [ACTIONS] captures the development instance, see
# windows-shot.ps1 for the actions. Prints the path of the image.
set -euo pipefail
source_dir=$(cd "$(dirname "$0")" && pwd)
temp=$(cd /mnt/c && cmd.exe /c 'echo %TEMP%' 2>/dev/null | tr -d '\r')
dir=$(wslpath "$temp")/rust-eq-dev
cp "$source_dir/windows-shot.ps1" "$dir/"
cd "$dir"
powershell.exe -NoProfile -ExecutionPolicy Bypass -File windows-shot.ps1 \
    -Out "$temp\\rust-eq-dev\\$1.png" -Do "${2:-}" "${@:3}" | tr -d '\r'
echo "$dir/$1.png"
