#!/bin/bash
# OpenMetalCrush for Windows x64: a release build with the C runtime linked in (.cargo/config.toml), the exe's icon and
# version information (crates/openmetalcrush/build.rs), and dist/OpenMetalCrush-<version>-windows-x64.zip holding the
# exe, LICENSE, NOTICE and README.txt.
#
# On macOS or Linux it cross builds with cargo xwin, llvm-rc and lld (Homebrew's llvm and lld are looked for); on
# Windows (Git Bash, the release workflow) it builds natively.
#   OMC_ICON_PNG   the icon art (default ../OpenMTM2/icons/icon-256.png, OpenMTM2's own app icon). Read only.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"
export PATH="$HOME/.cargo/bin:$PATH"
for d in /opt/homebrew/opt/llvm/bin /opt/homebrew/opt/lld/bin /usr/local/opt/llvm/bin /usr/local/opt/lld/bin "/c/Program Files/LLVM/bin"; do
  [ -d "$d" ] && PATH="$PATH:$d"
done
export PATH

TARGET=x86_64-pc-windows-msvc
NAME=OpenMetalCrush
PY="$(command -v python3 || command -v python)"
VERSION="$(cargo metadata --no-deps --format-version 1 | "$PY" -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="openmetalcrush"))')"
DIST="$ROOT/dist"
WORK="$ROOT/target/release-package/windows"
STAGE="$WORK/$NAME-$VERSION-windows-x64"
ZIP="$DIST/$NAME-$VERSION-windows-x64.zip"
case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*) NATIVE=1 ;; *) NATIVE=0 ;; esac

echo "== $NAME $VERSION for Windows x64"
rm -rf "$WORK"
mkdir -p "$STAGE" "$DIST"

# The icon: OpenMTM2's art as a .ico of PNG images (Windows Vista and later read those), smaller sizes made with sips
# where it exists.
ICON_PNG="${OMC_ICON_PNG:-$ROOT/../OpenMTM2/icons/icon-256.png}"
if [ -f "$ICON_PNG" ]; then
  ICO_DIR="$WORK/icon"
  mkdir -p "$ICO_DIR"
  PNGS=()
  if command -v sips >/dev/null; then
    for s in 16 24 32 48 64 128; do
      sips -z $s $s "$ICON_PNG" --out "$ICO_DIR/$s.png" >/dev/null
      PNGS+=("$ICO_DIR/$s.png")
    done
  fi
  PNGS+=("$ICON_PNG")
  "$PY" - "$ICO_DIR/openmetalcrush.ico" "${PNGS[@]}" <<'PY'
import struct, sys
out, pngs = sys.argv[1], sys.argv[2:]
images = []
for p in pngs:
    data = open(p, "rb").read()
    w, h = struct.unpack(">II", data[16:24])
    images.append((w, h, data))
header = struct.pack("<HHH", 0, 1, len(images))
offset = 6 + 16 * len(images)
entries, blobs = b"", b""
for w, h, data in images:
    entries += struct.pack("<BBBBHHII", w % 256, h % 256, 0, 0, 1, 32, len(data), offset + len(blobs))
    blobs += data
open(out, "wb").write(header + entries + blobs)
PY
  export OMC_WIN_ICON="$ICO_DIR/openmetalcrush.ico"
else
  echo "-- no icon art at $ICON_PNG: the exe has the default icon"
  unset OMC_WIN_ICON || true
fi

if [ "$NATIVE" = 1 ]; then
  cargo build --release --locked --target "$TARGET" -p openmetalcrush --target-dir target-win
else
  cargo xwin build --release --locked --target "$TARGET" -p openmetalcrush --target-dir target-win
fi
OBJDUMP="$(command -v llvm-readobj || true)"
EXE="$ROOT/target-win/$TARGET/release/openmetalcrush.exe"

# The static C runtime: no VCRUNTIME, MSVCP or Universal CRT (api-ms-win-crt-*) DLL may be imported.
if [ -n "$OBJDUMP" ]; then
  IMPORTS="$("$OBJDUMP" --coff-imports "$EXE" | sed -n 's/^ *Name: *//p' | sort -fu)"
  echo "== DLL imports:"
  echo "$IMPORTS" | sed 's/^/   /'
  if echo "$IMPORTS" | grep -qiE '^(vcruntime|msvcp|api-ms-win-crt|ucrtbase)'; then
    echo "the exe imports a C runtime DLL: +crt-static did not take" >&2
    exit 1
  fi
else
  echo "-- llvm-readobj not found: the DLL imports were not checked"
fi

cp "$EXE" "$STAGE/openmetalcrush.exe"
cp LICENSE NOTICE "$STAGE/"
cat > "$STAGE/README.txt" <<TXT
$NAME $VERSION for Windows x64

$NAME is a desktop port of OpenMTM2, the open reimplementation of
Monster Truck Madness 2. It needs your own copy of Monster Truck Madness 2.

Starting
- Copy openmetalcrush.exe into your Monster Truck Madness 2 folder, the
  one that holds POD.INI, and start it there. Nothing else is needed.
- Or start it anywhere and pick the game folder in Options (the POD
  manager lists the archives it mounts).

Needs Windows 10 or 11 (64-bit) and a graphics card with Direct3D 12 or
Vulkan. No installer and no Visual C++ runtime are needed.

Graphics API
- Options, Graphics API picks Direct3D 12 or Vulkan; Auto is Direct3D 12,
  and Vulkan under Wine or Proton (Linux, Steam Deck).
- To force one for a single start: openmetalcrush.exe --graphics-api vulkan
  (or dx12). In Steam's launch options: %command% --graphics-api vulkan

Settings and saves are kept in %APPDATA%\\$NAME.

It plays in online rooms together with the browser version of OpenMTM2.

License: Apache 2.0 (LICENSE, NOTICE).
TXT
# Windows line ends for Notepad.
"$PY" - "$STAGE/README.txt" <<'PY'
import sys
p = sys.argv[1]
t = open(p, newline="").read().replace("\r\n", "\n").replace("\n", "\r\n")
open(p, "w", newline="").write(t)
PY

rm -f "$ZIP"
if command -v zip >/dev/null; then
  (cd "$WORK" && zip -qr -X "$ZIP" "$(basename "$STAGE")")
else
  # Git Bash on Windows has no zip: PowerShell's, with Windows paths.
  powershell -NoProfile -Command "Compress-Archive -Path '$(cygpath -w "$STAGE")' -DestinationPath '$(cygpath -w "$ZIP")'"
fi
echo "== $ZIP ($(du -h "$ZIP" | cut -f1))"
