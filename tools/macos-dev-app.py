"""Prepare the macOS development bundle and print its executable path.

After cargo build, run "$(python3 tools/macos-dev-app.py)" with the game arguments.
Use the same optional OpenMTM2 artwork as tools/release/package-macos.sh.
"""

import os
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
import tempfile


def mac_app():
    repo = Path(__file__).resolve().parents[1]
    binary = repo / 'target/debug/openmetalcrush'
    product = (repo / 'crates/openmetalcrush/src/product.rs').read_text()
    name = re.search(r'pub const NAME: &str = "([^"]+)"', product)[1]
    contents = binary.parent / (name + '.app') / 'Contents'
    exe = contents / 'MacOS' / name
    icon = contents / 'Resources' / (name + '.icns')
    exe.parent.mkdir(parents=True, exist_ok=True)
    icon.parent.mkdir(exist_ok=True)
    art = Path(os.environ.get('OMC_ICON_PNG', repo.parent / 'OpenMTM2/icons/icon-512.png'))
    if art.is_file() and (not icon.exists() or art.stat().st_mtime_ns > icon.stat().st_mtime_ns):
        subprocess.run(['sips', '-s', 'format', 'icns', art, '--out', icon],
                       check=True, stdout=subprocess.DEVNULL)
    metadata = {
        'CFBundleName': name,
        'CFBundleDisplayName': name,
        'CFBundleExecutable': name,
        'CFBundlePackageType': 'APPL',
        'CFBundleIdentifier': 'local.openmetalcrush.dev',
        'NSHighResolutionCapable': True,
    }
    if icon.is_file():
        metadata['CFBundleIconFile'] = icon.name
    info = plistlib.dumps(metadata)
    plist = contents / 'Info.plist'
    if not plist.exists() or plist.read_bytes() != info:
        plist.write_bytes(info)
        os.utime(contents.parent, None)
    # Replace atomically so an existing watch process can keep running during the build.
    if not exe.exists() or exe.stat().st_mtime_ns != binary.stat().st_mtime_ns:
        with tempfile.TemporaryDirectory(dir=binary.parent) as tmp:
            staged = Path(tmp) / name
            shutil.copy2(binary, staged)
            staged.replace(exe)
    return exe


if __name__ == '__main__':
    print(mac_app())
