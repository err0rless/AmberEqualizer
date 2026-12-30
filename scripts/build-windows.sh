#!/usr/bin/env bash
# Builds the self-contained dist/amber-eq.exe.
set -euo pipefail
cd "$(dirname "$0")/.."
# The same place as in windows-cargo.sh.
release=${CARGO_TARGET_DIR:-$PWD/target/windows}/x86_64-pc-windows-msvc/release
scripts/windows-cargo.sh build --locked --release -p eq-bridge
RUST_EQ_BRIDGE=$release/eq_bridge.dll scripts/windows-cargo.sh build --locked --release -p eq-gui
mkdir -p dist
cp "$release/amber-eq.exe" dist/
