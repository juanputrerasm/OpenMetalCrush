# OpenMetalCrush · Unreleased

## Classic menus

- Use the funnels on the Races screen to search by name or narrow the list by track type. Hide either
  filter to browse without it, then reopen it to pick up where you left off. Your choices survive a restart.
- In Multiplayer, look for a green exclamation mark beside high-priority messages. The checkbox plays a
  different sound when you turn priority on or off. Private messages appear in blue.
- In the Garage, click a tire or suspension label to change the setting. A wheel nut marks your selection.
- Hover over buttons for silent visual feedback. The new window controls activate when you release the
  mouse button, so you can drag away to cancel.

# OpenMetalCrush 0.8.0

- The main menu’s **Web Page** button now opens [mtm2.com](https://mtm2.com/) in your default browser, matching OpenMTM2.

# OpenMetalCrush 0.7.5

OpenMetalCrush is a desktop port of OpenMTM2, the open reimplementation of Monster Truck Madness 2. It is written
in Rust and has the same features as OpenMTM2 0.7.5, whose version number it carries. It plays your own copy of
Monster Truck Madness 2, read in place.

## Downloads

- **macOS (Apple silicon):** `OpenMetalCrush-0.7.5-macos-arm64.zip` holds `OpenMetalCrush.app`. It needs macOS 11
  or later and draws with Metal.
- **Windows x64:** `OpenMetalCrush-0.7.5-windows-x64.zip` holds `openmetalcrush.exe`, the license files and a short
  readme. It needs 64-bit Windows 10 or 11 and draws with Direct3D 12 or Vulkan. There is no installer, and no
  Visual C++ runtime is needed.

## Pointing it at your game

- **Easiest:** put the program in your Monster Truck Madness 2 folder, the one that holds `POD.INI`, and start it
  there. On Windows that is `openmetalcrush.exe`; on the Mac it is `OpenMetalCrush.app`. The folder is used with no
  setup.
- **Anywhere else:** start it and pick the game folder in Options. The POD manager lists the archives that folder
  mounts, and adds other folders and PODs where they lie. Nothing is copied.
- Settings, profiles and saves are kept in `~/Library/Application Support/OpenMetalCrush` on the Mac and in
  `%APPDATA%\OpenMetalCrush` on Windows. They use OpenMTM2's settings format.

On the Mac, move the app with Finder before the first start. A downloaded app started straight from the folder it
was unzipped in runs from a hidden copy, where it cannot see the game folder beside it; pick the folder in Options
then. If this build is not notarised, macOS refuses to open it at first: Control-click the app, choose Open, and
confirm.

## Playing together

OpenMetalCrush joins the same online rooms as OpenMTM2 in the browser, so desktop and browser players race in one
room. It also speaks classic DirectPlay over TCP/IP and Community Patch 3's UDP games by itself, with no helper
program. Play against retail MTM2 and CP3 on a LAN has not been tested yet.

## Not ported

These OpenMTM2 features belong to the browser and are left out:
- touch controls;
- copying the game into the browser's storage, and the setup's disc image, ZIP and trial download;
- headset mode (planned later through OpenXR);
- the offline copy (a desktop app is already offline);
- the desktop helper for classic network games (the program does that itself).

Browser-only settings in an options file are kept untouched, so the file still works in OpenMTM2.

## Known gaps

- Deep snow ploughed by ruts, and the hollows a truck leaves in it, are not drawn yet.
- In 4x4 Evolution tracks, a knocked tree is not drawn falling.
- A few smaller drawing differences are listed in `docs/PARITY.md`.
- The races, menus, enhanced graphics, multiplayer and extension modes are coded but still being play-tested.
- Linux and a browser build are not part of this release.

## License

Apache 2.0. The screen titles use the League Spartan font under the SIL Open Font License 1.1.
