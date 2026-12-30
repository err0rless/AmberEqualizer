#!/usr/bin/env bash
# Draws the logos in all sizes that Windows wants, one below the other, into
# crates/eq-gui/assets/logo/*.png. logo.rs knows the same sizes in the same order.
# Usage: CHROME=/path/to/chrome scripts/render-logos.sh
set -euo pipefail
cd "$(dirname "$0")/../crates/eq-gui/assets/logo"
chrome=${CHROME:-chromium}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
for large in *-large.svg; do
    name=${large%-large.svg}
    page="$work/$name.html"
    echo '<!DOCTYPE html><style>*{margin:0}img{display:block}</style>' > "$page"
    height=0
    for size in 16 20 24 28 32 40 48 64 96 256; do
        # Small ones have a drawing of their own, with fewer and bolder shapes.
        kind=$([ "$size" -le 64 ] && echo small || echo large)
        echo "<img src='file://$PWD/$name-$kind.svg' width=$size height=$size>" >> "$page"
        height=$((height + size))
    done
    "$chrome" --headless --no-sandbox --disable-gpu --hide-scrollbars \
        --allow-file-access-from-files --user-data-dir="$work/profile" \
        --default-background-color=00000000 --window-size=256,$height \
        --screenshot="$PWD/$name.png" "file://$page" 2> /dev/null
done
