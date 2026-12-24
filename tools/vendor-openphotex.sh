#!/usr/bin/env bash
# Copies the Rust port of OpenPhotex (../OpenPhotex/rust, or $OPENPHOTEX) into vendor/openphotex: each crate's src/.
# The manifests here are OMC's own (the version written out); update the version and vendor/openphotex/README.md's
# commit by hand.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SRC="${OPENPHOTEX:-$ROOT/../OpenPhotex}"
for c in openphotex openphotex-sim; do
  # By content, and a changed file takes the time of the copy: with its old one cargo would think it built already.
  rsync -rlc --delete "$SRC/rust/crates/$c/src/" "$ROOT/vendor/openphotex/$c/src/"
done
cp "$SRC/LICENSE" "$ROOT/vendor/openphotex/LICENSE"
echo "vendored OpenPhotex $(git -C "$SRC" rev-parse --short HEAD) ($(grep -m1 '^version' "$SRC/rust/Cargo.toml"))"
