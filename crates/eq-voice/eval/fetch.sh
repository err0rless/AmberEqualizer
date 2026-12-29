#!/usr/bin/env bash
# Downloads the recordings for make_scenes.py, about 12 GB.
#
#     fetch.sh DATA
#
# They are for evaluation only and never become part of the program:
#   EARS                  speech, English           CC BY-NC 4.0
#   Common Voice 22       speech, Korean            CC0
#   FSD50K                noises                    CC BY, CC0 and others per clip
#   ESC-50                noises                    CC BY-NC
#   Keyboard sounds       zenodo.org/record/16564409
#   DEMAND                rooms and streets         CC BY 4.0
#   Free Music Archive    music                     per track
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$1" && cd "$1"

get() {
  [[ -s $2 ]] && return
  mkdir -p "$(dirname "$2")"
  curl -sfL --retry 5 -o "$2.part" "$1"
  mv "$2.part" "$2"
}
hub=https://huggingface.co/datasets

for speaker in p004 p005 p006 p007 p009 p010 p011 p012 p013 p016 p019 p023 p024 p028 p030 p035 p038 p041 p046 p068; do
  [[ -d ears/$speaker ]] && continue
  get "https://github.com/facebookresearch/ears_dataset/releases/download/dataset/$speaker.zip" "ears/$speaker.zip"
  python3 -I - "ears/$speaker.zip" "ears/$speaker" <<'PY'
import os, re, sys, zipfile
source, target = sys.argv[1:]
wanted = re.compile(r"(freeform_speech_\d+|rainbow_\d+_regular|sentences_\d+_(regular|fast|loud|lowpitch|highpitch)|emo_\w+_(sentences|freeform))\.wav$")
os.makedirs(target)
with zipfile.ZipFile(source) as z:
    for name in z.namelist():
        name_only = os.path.basename(name)
        if wanted.search(name_only):
            with z.open(name) as f, open(os.path.join(target, name_only), "wb") as g:
                g.write(f.read())
PY
  rm "ears/$speaker.zip"
done

voices=$hub/fsicoli/common_voice_22_0/resolve/main
for part in train dev test other; do
  get "$voices/transcript/ko/$part.tsv" "cv_ko/$part.tsv"
  if [[ ! -d cv_ko/clips/ko_${part}_0 ]]; then
    get "$voices/audio/ko/$part/ko_${part}_0.tar" "cv_ko/ko_${part}_0.tar"
    mkdir -p cv_ko/clips
    tar -xf "cv_ko/ko_${part}_0.tar" -C cv_ko/clips
  fi
done

if [[ ! -s fsd50k/pick.txt ]]; then
  get "https://zenodo.org/api/records/4060432/files/FSD50K.ground_truth.zip/content" fsd50k/truth.zip
  python3 -I -m zipfile -e fsd50k/truth.zip fsd50k/gt
  python3 -I "$here/pick_noises.py" fsd50k/gt/FSD50K.ground_truth/eval.csv > fsd50k/pick.txt
fi
cut -d' ' -f2 fsd50k/pick.txt | sort -u | while read -r clip; do
  get "$hub/Fhrozen/FSD50k/resolve/main/clips/eval/$clip.wav" "fsd50k/clips/$clip.wav"
done

if [[ ! -d esc50/x ]]; then
  get https://github.com/karolpiczak/ESC-50/archive/master.zip esc50/esc50.zip
  python3 -I -m zipfile -e esc50/esc50.zip esc50/x
fi
if [[ ! -d keyboards/16564409/x ]]; then
  get "https://zenodo.org/api/records/16564409/files/keyboard_sound_dataset.zip/content" keyboards/16564409/keyboard_sound_dataset.zip
  python3 -I -m zipfile -e keyboards/16564409/keyboard_sound_dataset.zip keyboards/16564409/x
fi
for part in 000-000000 000-000001 000-000002 001-000000 001-000001 001-000002; do
  get "$hub/philgzl/demand/resolve/main/data/48k-$part.parquet" "demand/48k-$part.parquet"
done
music=$hub/benjamin-paine/free-music-archive-small/resolve/main/data
get "$music/train-00000-of-00015.parquet" fma/a.parquet
get "$music/train-00014-of-00015.parquet" fma/b.parquet
