#!/usr/bin/env python3
"""Writes the licenses of all crates in the Windows program to dist/THIRD-PARTY-LICENSES.txt.

The licenses ask to pass on their texts together with the program. Those of the
networks, presets and the font are shown by the app itself.
"""

import collections
import json
import pathlib
import re
import subprocess

ROOT = pathlib.Path(__file__).resolve().parent.parent
TARGET = "x86_64-pc-windows-msvc"
LICENSE = re.compile(r"(licen[sc]e|copying|notice|unlicense|copyright)", re.I)


def cargo(*args):
    command = ["cargo", *args, "--locked", "--offline"]
    return subprocess.run(command, cwd=ROOT, check=True, capture_output=True, text=True).stdout


def main():
    packages = json.loads(cargo("metadata", "--format-version=1", "--filter-platform", TARGET))
    packages = {(p["name"], p["version"]): p for p in packages["packages"]}
    # Only what ends up in the program, without build scripts and tests.
    tree = cargo("tree", "--target", TARGET, "-p", "eq-gui", "-p", "eq-bridge",
                 "-e", "normal", "--prefix", "none", "-f", "{p}")
    used = {tuple(line.split()[:2]) for line in tree.splitlines() if line.strip()}
    used = sorted((name, version.removeprefix("v")) for name, version in used)

    texts, without = collections.defaultdict(list), []
    for key in used:
        package = packages[key]
        if package["source"] is None:
            continue
        folder = pathlib.Path(package["manifest_path"]).parent
        files = sorted(f for f in folder.iterdir() if f.is_file() and LICENSE.search(f.name))
        title = f"{key[0]} {key[1]} ({package['license']})"
        for file in files:
            text = file.read_text(encoding="utf-8", errors="replace").strip()
            texts[text].append(title)
        if not files:
            authors = ", ".join(re.sub(r"\s*<.*?>", "", a) for a in package["authors"])
            without.append(f"{title}\n  {authors or 'authors not named'}, {package['repository']}")

    line = "=" * 80
    parts = ["AmberEQ contains the following Rust crates. Each keeps its own license.\n"
             "The Rust standard library is also part of it (MIT OR Apache-2.0),\n"
             "The Rust Project Developers, https://github.com/rust-lang/rust"]
    for text, titles in sorted(texts.items(), key=lambda x: x[1][0]):
        parts.append("\n".join([line, *dict.fromkeys(titles), line, "", text]))
    if without:
        parts.append("\n".join([line, "Crates that come without a license text. The texts of the",
                                "licenses they name are above.", line, "", *without]))
    out = ROOT / "dist" / "THIRD-PARTY-LICENSES.txt"
    out.parent.mkdir(exist_ok=True)
    out.write_text("\n\n".join(parts) + "\n", encoding="utf-8")
    print(f"{out.relative_to(ROOT)}: {len(used)} crates, {len(without)} without a text")


main()
