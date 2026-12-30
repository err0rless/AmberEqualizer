#!/usr/bin/env bash
# Draws the pages for the README without a window, puts a frame around them and
# writes them to docs/images. Needs libEGL. What they show is made up.
# Usage: CHROME=/path/to/chrome scripts/render-screenshots.sh
set -euo pipefail
cd "$(dirname "$0")/.."
chrome=${CHROME:-chromium}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# shots SIZE SYSTEM SCRIPT
shots() {
    RUST_EQ_SHOTS="$work" RUST_EQ_SIZE="$1" RUST_EQ_SYSTEM="$2" RUST_EQ_SCRIPT="$3" \
        cargo test -q -p eq-gui pictures::pictures -- --ignored > /dev/null
}
on="page 마이크; click Turn on; run 60"
shots 1180x780 apo,english "$on; page 소리; preset Footsteps; gone; run 80; shot sound"
shots 1180x780 apo,english "$on; click Auto; gone; run 60; shot microphone"
# The message about the switch goes away after a while.
shots 1180x780 apo,game,english "$on; page 음량; gone; run 900; shot volume"
shots 1180x500 apo,english "$on; page 게임; gone; run 80; shot games"

for picture in "$work"/*.png; do
    name=$(basename "$picture" .png)
    # The size is in the header of the file.
    read -r width height < <(od -An -tu4 --endian=big -j16 -N8 "$picture")
    cat > "$work/$name.html" << HTML
<!DOCTYPE html><meta charset="utf-8"><style>
@font-face { font-family: P; src: url("file://$PWD/crates/eq-gui/assets/fonts/Pretendard-Regular.otf"); }
* { margin: 0 }
.window { width: ${width}px; margin: 24px 40px; border-radius: 18px; overflow: hidden;
  background: #111; box-shadow: 0 0 0 1px #3c3a38, 0 14px 26px #0006; }
.bar { display: flex; align-items: center; height: 48px; padding: 0 22px; gap: 12px;
  font: 19px P; color: #aaa6a2; }
.bar img { width: 26px } .bar svg { margin-left: auto }
.page { display: block; width: 100% }
</style><div class="window"><div class="bar">
<img src="file://$PWD/crates/eq-gui/assets/logo/gem-small.svg">AmberEQ
<svg width="150" height="16" fill="none" stroke="#aaa6a2" stroke-width="1.5">
<path d="M1 8h14M68 1h14v14h-14zM134 1l14 14M148 1l-14 14"/></svg></div>
<img class="page" src="$picture"></div>
HTML
    "$chrome" --headless --no-sandbox --disable-gpu --hide-scrollbars \
        --allow-file-access-from-files --user-data-dir="$work/profile" \
        --default-background-color=00000000 \
        --window-size=$((width + 80)),$((height + 48 + 72)) \
        --screenshot="$PWD/docs/images/$name.png" "file://$work/$name.html" 2> /dev/null
done
