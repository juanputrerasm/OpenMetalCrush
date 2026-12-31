#!/usr/bin/env bash
# Builds crates/omc-script as WebAssembly into OpenMTM2 (../OpenMTM2, or $OPENMTM2) src/vendor/omc-script: both games then
# run imported extensions on the same engine and the same limits. Needs `rustup target add wasm32-unknown-unknown` and a
# clang that has the WebAssembly target (Homebrew's llvm; $LLVM says where).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="${OPENMTM2:-$ROOT/../OpenMTM2}/src/vendor/omc-script"
LLVM="${LLVM:-/opt/homebrew/opt/llvm/bin}"
cd "$ROOT"
export CC_wasm32_unknown_unknown="$LLVM/clang" AR_wasm32_unknown_unknown="$LLVM/llvm-ar"
# The module's own memory stops at 32 MB: without a hard limit a script that fills memory took 17 s to stop.
export RUSTFLAGS="-C link-arg=--max-memory=33554432 -C strip=symbols"
cargo rustc --release -p omc-script --target wasm32-unknown-unknown --lib --crate-type cdylib
mkdir -p "$OUT"
cp target/wasm32-unknown-unknown/release/omc_script.wasm "$OUT/script.wasm"
cp LICENSE "$OUT/LICENSE"
# The engine's own licence goes with it.
SYS="$(cargo metadata --format-version 1 --locked | python3 -c 'import json,sys,os; print(next(os.path.dirname(p["manifest_path"]) for p in json.load(sys.stdin)["packages"] if p["name"]=="rquickjs-sys"))')"
cp "$SYS/quickjs/LICENSE" "$OUT/LICENSE-quickjs-ng"
cat > "$OUT/README.md" <<TXT
# omc-script, as WebAssembly

The box imported extensions run in (docs/EXTENSIONS.md, "Imported extensions"): OpenMetalCrush's \`crates/omc-script\`
over quickjs-ng 0.18.0. Generated: do not edit. Change the crate and run its \`tools/vendor-script-wasm.sh\`.

SHA-256 of \`script.wasm\`: $(shasum -a 256 "$OUT/script.wasm" | cut -d' ' -f1)
TXT
ls -l "$OUT/script.wasm"
