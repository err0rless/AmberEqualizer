#!/usr/bin/env python3
"""Builds crates/eq-gui/assets/headphones.bin from a clone of AutoEq.

    git clone --depth 1 https://github.com/jaakkopasanen/AutoEq DIR
    python3 -I scripts/headphones.py DIR

Takes the measurement that AutoEq recommends for each model. The format, with all
numbers in little endian:

    count of sources (u8), then each as length (u8) and UTF-8
    count of models (u16), then each as
        source (u8), kind (u8: 0 over-ear, 1 in-ear, 2 earbud)
        name as length (u8) and UTF-8
        10 filters: the low shelf, the high shelf, 8 peaks, each as
            frequency in Hz (u16), gain in 0.1 dB (i16), Q in 0.01 (u16)
"""

import re
import struct
import sys
import urllib.parse
from pathlib import Path

KINDS = ["over-ear", "in-ear", "earbud"]
ITEM = re.compile(r"- \[(.*)\]\(\./(.*)\)$")
FILTER = re.compile(
    r"Filter \d+: ON (LSC|HSC|PK) Fc (\d+) Hz Gain (-?\d+\.\d) dB Q (\d+\.\d\d)$"
)


def text(value):
    data = value.encode()
    assert 0 < len(data) < 256, value
    return bytes([len(data)]) + data


def filters(path):
    found = []
    for line in path.read_text(encoding="utf-8").splitlines():
        if line.startswith("Preamp:") or not line.strip():
            continue
        match = FILTER.match(line)
        assert match, (path, line)
        kind, freq, gain, q = match.groups()
        gain, q = (round(float(gain) * 10), round(float(q) * 100))
        assert 20 <= int(freq) <= 20_000 and abs(gain) <= 200 and 10 <= q <= 1200
        found.append((["LSC", "HSC", "PK"].index(kind), int(freq), gain, q))
    found.sort()
    assert [f[0] for f in found] == [0, 1] + [2] * 8, path
    return b"".join(struct.pack("<HhH", *f[1:]) for f in found)


def main():
    results = Path(sys.argv[1]) / "results"
    sources, models = [], []
    for line in (results / "README.md").read_text(encoding="utf-8").splitlines():
        match = ITEM.match(line)
        if not match:
            continue
        place = urllib.parse.unquote(match[2])
        source, rig, name = place.split("/")
        path = results / place / f"{name} ParametricEQ.txt"
        if not path.exists():
            print("missing:", place)
            continue
        if source not in sources:
            sources.append(source)
        kind = next(i for i, kind in enumerate(KINDS) if kind in rig)
        # Some names end with an invisible character.
        name = match[1].strip("\u200b \t")
        head = bytes([sources.index(source), kind]) + text(name)
        models.append((name.lower(), head + filters(path)))
    models.sort()
    data = bytes([len(sources)]) + b"".join(map(text, sources))
    data += struct.pack("<H", len(models)) + b"".join(m[1] for m in models)
    target = Path(__file__).parent.parent / "crates/eq-gui/assets/headphones.bin"
    target.write_bytes(data)
    print(f"{len(models)} models, {len(data)} bytes")


main()
