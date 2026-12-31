#!/usr/bin/env bash
# Signs dist/amber-eq.exe, so that the app accepts it as an update.
#   scripts/sign-release.sh 1.0.6                       writes dist/amber-eq.exe.sig
#   scripts/sign-release.sh 1.0.6 FILE KEY PUBLIC_KEY    another file and key, for tests
# The signature covers the version too: an old version can't be passed off as a new one.
# The text that is signed is made again by `statement` in crates/eq-gui/src/updates.rs.
set -euo pipefail
cd "$(dirname "$0")/.."
version=${1:?the version of the release}
file=${2:-dist/amber-eq.exe}
key=${3:-${AMBER_EQ_KEY:-$HOME/.config/amber-eq/release-key.pem}}
public=${4:-crates/eq-gui/assets/release-key.der}
[[ $version =~ ^(0|[1-9][0-9]*)(\.(0|[1-9][0-9]*)){2}$ ]] || { echo "Not a version like 1.0.6: $version" >&2; exit 1; }
[[ -r $key ]] || { echo "Missing key: $key" >&2; exit 1; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
hash=$(sha256sum <"$file" | cut -d' ' -f1)
printf 'AmberEQ v%s\n%s\n' "$version" "$hash" >"$work/statement"
openssl dgst -sha256 -sign "$key" -out "$work/signature.der" "$work/statement"
openssl dgst -sha256 -verify "$public" -keyform DER -signature "$work/signature.der" "$work/statement" >&2 ||
    { echo "The key doesn't belong to $public" >&2; exit 1; }
# Windows wants the two numbers of the signature with 32 bytes each.
python3 - "$work/signature.der" "$file.sig" <<'PY'
import sys

der = open(sys.argv[1], "rb").read()
assert der[0] == 0x30 and der[1] == len(der) - 2
numbers, at = b"", 2
for _ in range(2):
    assert der[at] == 0x02
    length = der[at + 1]
    numbers += int.from_bytes(der[at + 2 : at + 2 + length], "big").to_bytes(32, "big")
    at += 2 + length
assert at == len(der)
open(sys.argv[2], "wb").write(numbers)
PY
echo "$file.sig: v$version, $hash"
