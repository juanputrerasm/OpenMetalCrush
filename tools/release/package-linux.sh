#!/bin/bash
# OpenMetalCrush for Linux x64 (desktop distributions and SteamOS): a release build linked against glibc 2.17, so one
# binary runs on any x86_64 distribution from about 2014 on, and dist/OpenMetalCrush-<version>-linux-x64.tar.gz
# holding it, its icon, a desktop entry installer, LICENSE, NOTICE and README.txt. A tarball, not a zip, so the
# executable bit survives.
#
# What the binary needs on the user's system (all of them are on every desktop distribution and on SteamOS):
#   libc.so.6 (glibc 2.17+), libasound.so.2 (sound: ALSA, or PipeWire/PulseAudio through their ALSA plugin),
#   libudev.so.1 (gamepads), and at run time libvulkan.so.1 with a Vulkan driver (Mesa RADV/ANV, NVIDIA), plus
#   Wayland or X11 libraries, all loaded with dlopen. The file dialog talks to the XDG desktop portal over D-Bus.
#
# Built with cargo-zigbuild (zig as the cross linker) on macOS or Linux. ALSA and udev are linked against Debian 10's
# libraries, fetched once into target/release-package/linux-sysroot and checked against their SHA-256; only their
# SONAMEs and old symbol versions (ALSA_0.9, LIBUDEV_183) end up in the binary.
#   OMC_ICON_PNG   the icon art (default ../OpenMTM2/icons/icon-256.png, OpenMTM2's own app icon). Read only.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"
export PATH="$HOME/.cargo/bin:$PATH"
for d in /opt/homebrew/opt/llvm/bin /usr/local/opt/llvm/bin; do
  [ -d "$d" ] && PATH="$PATH:$d"
done
export PATH

RUST_TARGET=x86_64-unknown-linux-gnu
GLIBC=2.17
NAME=OpenMetalCrush
PY="$(command -v python3 || command -v python)"
VERSION="$(cargo metadata --no-deps --format-version 1 | "$PY" -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="openmetalcrush"))')"
DIST="$ROOT/dist"
WORK="$ROOT/target/release-package/linux"
STAGE="$WORK/$NAME-$VERSION-linux-x64"
TARBALL="$DIST/$NAME-$VERSION-linux-x64.tar.gz"

for tool in cargo-zigbuild curl ar tar; do
  command -v "$tool" >/dev/null || { echo "$tool is needed (cargo install cargo-zigbuild; zig from brew, pip ziglang or ziglang.org)" >&2; exit 1; }
done

echo "== $NAME $VERSION for Linux x64 (glibc $GLIBC+)"

# The link-time sysroot: Debian 10 (buster) libasound2 and libudev1 with their -dev packages.
SYSROOT="$ROOT/target/release-package/linux-sysroot"
DEBIAN=https://archive.debian.org/debian/pool/main
DEBS=(
  "a/alsa-lib/libasound2_1.1.8-1_amd64.deb 6cc281b4a6d1faffe4fc6d83ec71365c1af0ee6d7806fa122fef00f85a0dde62"
  "a/alsa-lib/libasound2-dev_1.1.8-1_amd64.deb efcae0522800ac0f32a72d7ac240375effde06473bb5aeabbe20d2d4057c185e"
  "s/systemd/libudev1_241-7~deb10u8_amd64.deb 18a81cef276a3af9f5ff61fef4771518b78f3738a051195dafd301bfb7815b29"
  "s/systemd/libudev-dev_241-7~deb10u8_amd64.deb 61ea7594a7f59a581580da9cbc4099916a401de8d35ea1b69b2e4c28dc99b4d2"
)
sha256() { if command -v sha256sum >/dev/null; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }
if [ ! -f "$SYSROOT/root/usr/lib/x86_64-linux-gnu/pkgconfig/alsa.pc" ]; then
  echo "== fetching the ALSA and udev link libraries (Debian 10)"
  rm -rf "$SYSROOT"
  mkdir -p "$SYSROOT/debs" "$SYSROOT/root"
  for entry in "${DEBS[@]}"; do
    path="${entry% *}"
    want="${entry#* }"
    deb="$SYSROOT/debs/$(basename "$path")"
    curl -sfL -o "$deb" "$DEBIAN/$path"
    got="$(sha256 "$deb")"
    [ "$got" = "$want" ] || { echo "$(basename "$deb"): SHA-256 $got, expected $want" >&2; exit 1; }
    x="$SYSROOT/x"
    rm -rf "$x" && mkdir -p "$x"
    (cd "$x" && ar x "$deb" && tar xf data.tar.* -C "$SYSROOT/root")
    rm -rf "$x"
  done
fi
export PKG_CONFIG_ALLOW_CROSS=1
export PKG_CONFIG_SYSROOT_DIR="$SYSROOT/root"
export PKG_CONFIG_LIBDIR="$SYSROOT/root/usr/lib/x86_64-linux-gnu/pkgconfig"
# Debian 10's libraries ask for glibc 2.28 themselves; the user's own copies are the ones loaded, built against the
# user's glibc, so their references are not checked here.
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-Wl,--allow-shlib-undefined"

rm -rf "$WORK"
mkdir -p "$STAGE" "$DIST"

cargo zigbuild --release --locked --target "$RUST_TARGET.$GLIBC" -p openmetalcrush --target-dir target-linux
BIN="$ROOT/target-linux/$RUST_TARGET/release/openmetalcrush"

# Debug info out (218 MB to about 39 MB); the symbol table stays, so a crash report still names the functions.
STRIP="$(command -v llvm-strip || command -v strip || true)"
if [ -n "$STRIP" ] && "$STRIP" --strip-debug -o "$STAGE/openmetalcrush" "$BIN" 2>/dev/null; then
  :
else
  echo "-- no ELF strip tool (llvm-strip): the binary keeps its debug info"
  cp "$BIN" "$STAGE/openmetalcrush"
fi
chmod 755 "$STAGE/openmetalcrush"

# The binary's needs: shared libraries and the newest glibc symbol version.
READELF="$(command -v llvm-readelf || command -v readelf || true)"
if [ -n "$READELF" ]; then
  NEEDED="$("$READELF" -d "$STAGE/openmetalcrush" | sed -n 's/.*Shared library: \[\(.*\)\]/\1/p')"
  echo "== shared libraries:"
  echo "$NEEDED" | sed 's/^/   /'
  ALLOWED='^(libc\.so\.6|libm\.so\.6|libdl\.so\.2|libpthread\.so\.0|librt\.so\.1|libgcc_s\.so\.1|ld-linux-x86-64\.so\.2|libasound\.so\.2|libudev\.so\.1)$'
  if echo "$NEEDED" | grep -vqE "$ALLOWED"; then
    echo "the binary links a library outside the list every distribution has" >&2
    exit 1
  fi
  NEWEST="$("$READELF" --dyn-syms "$STAGE/openmetalcrush" | grep -oE '@GLIBC_[0-9.]+' | sed 's/@GLIBC_//' | sort -t. -k1,1n -k2,2n -u | tail -1)"
  echo "== newest glibc symbol: $NEWEST"
  if [ "$(printf '%s\n%s\n' "$NEWEST" "$GLIBC" | sort -t. -k1,1n -k2,2n | tail -1)" != "$GLIBC" ]; then
    echo "the binary needs glibc $NEWEST, newer than $GLIBC" >&2
    exit 1
  fi
else
  echo "-- no readelf: the binary's libraries were not checked"
fi

ICON_PNG="${OMC_ICON_PNG:-$ROOT/../OpenMTM2/icons/icon-256.png}"
if [ -f "$ICON_PNG" ]; then
  cp "$ICON_PNG" "$STAGE/openmetalcrush.png"
else
  echo "-- no icon art at $ICON_PNG: the desktop entry has no icon"
fi

cat > "$STAGE/install-desktop-entry.sh" <<'SH'
#!/bin/sh
# Adds OpenMetalCrush to the application menu (for this user only), pointing at the binary in this folder. On SteamOS
# run it in Desktop Mode, then right-click OpenMetalCrush in the menu and pick "Add to Steam" to start it from Game
# Mode. Run again after moving the folder. --remove takes the entry away.
set -e
here="$(cd "$(dirname "$0")" && pwd)"
apps="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
icons="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/256x256/apps"
if [ "${1:-}" = "--remove" ]; then
  rm -f "$apps/openmetalcrush.desktop" "$icons/openmetalcrush.png"
  echo "OpenMetalCrush removed from the application menu."
  exit 0
fi
mkdir -p "$apps"
icon=openmetalcrush
if [ -f "$here/openmetalcrush.png" ]; then
  mkdir -p "$icons"
  cp "$here/openmetalcrush.png" "$icons/openmetalcrush.png"
fi
cat > "$apps/openmetalcrush.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=OpenMetalCrush
Comment=Monster Truck Madness 2, reimplemented
Exec="$here/openmetalcrush"
Path=$here
Icon=$icon
Terminal=false
Categories=Game;
StartupWMClass=openmetalcrush
EOF
chmod 644 "$apps/openmetalcrush.desktop"
command -v update-desktop-database >/dev/null && update-desktop-database "$apps" >/dev/null 2>&1 || true
echo "OpenMetalCrush added to the application menu ($apps/openmetalcrush.desktop)."
SH
chmod 755 "$STAGE/install-desktop-entry.sh"

cp LICENSE NOTICE "$STAGE/"
cat > "$STAGE/README.txt" <<TXT
$NAME $VERSION for Linux x64

$NAME is a desktop port of OpenMTM2, the open reimplementation of
Monster Truck Madness 2. It needs your own copy of Monster Truck Madness 2.

Starting
- Copy the files of this folder into your Monster Truck Madness 2 folder,
  the one that holds POD.INI, and run ./openmetalcrush there. File name
  case does not matter (POD.INI, pod.ini).
- Or run it from anywhere and pick the game folder in Options (the POD
  manager lists the archives it mounts).
- ./install-desktop-entry.sh adds it to your application menu.

Steam Deck and SteamOS
- In Desktop Mode, unpack this folder (for example in your home folder or
  next to the game), run ./install-desktop-entry.sh, then right-click
  OpenMetalCrush in the application menu and pick "Add to Steam".
  Or in Steam: Games, Add a Non-Steam Game, Browse, and pick openmetalcrush.
- Start it from Game Mode. The Deck's controls reach it as a gamepad;
  no Proton or compatibility tool is needed (leave "Force the use of a
  specific Steam Play compatibility tool" off).

Needs a 64-bit (x86_64) distribution with glibc 2.17 or later (any
distribution from about 2014 on), a GPU with a Vulkan driver (Mesa RADV or
ANV, or NVIDIA's), ALSA or PipeWire/PulseAudio sound, and Wayland or X11.
If it says no graphics adapter was found, install your distribution's
Vulkan driver (for example mesa-vulkan-drivers or vulkan-radeon).

Settings and saves are kept in \$XDG_CONFIG_HOME/$NAME (usually
~/.config/$NAME).

It plays in online rooms together with the browser version of OpenMTM2.

License: Apache 2.0 (LICENSE, NOTICE).
TXT

rm -f "$TARBALL"
# No macOS extended attributes or AppleDouble files; owned by root:root in the archive, as release tarballs are.
TAR_OPTS=()
if tar --version 2>/dev/null | grep -q bsdtar; then
  export COPYFILE_DISABLE=1
  TAR_OPTS=(--no-mac-metadata --no-xattrs --uid 0 --gid 0 --uname root --gname root)
else
  TAR_OPTS=(--owner=0 --group=0 --numeric-owner)
fi
(cd "$WORK" && tar "${TAR_OPTS[@]}" -czf "$TARBALL" "$(basename "$STAGE")")
echo "== $TARBALL ($(du -h "$TARBALL" | cut -f1))"
