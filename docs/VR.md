# Headset Mode (VR) in OpenMetalCrush

OpenMetalCrush implements OpenMTM2's Headset mode (`src/game/vr/`, `src/render/xr/`, `src/app/xr.js`) on native
**OpenXR 1.0 + Vulkan** (`XR_KHR_vulkan_enable2`) for PCVR (Windows and Linux), with an architecture designed to
extend cleanly to standalone Android / Meta Quest 3 builds, plus a cross-platform desktop mock headset (`--vr-mock`)
for development and testing without VR hardware.

## Supported Targets

| Target | Backend | Status |
|---|---|---|
| Windows PCVR (SteamVR, Meta Quest Link, Virtual Desktop / VDXR, WMR) | OpenXR 1.0 (`openxr_loader.dll`) + Vulkan via `wgpu-hal` | Implemented |
| Linux PCVR (Monado, WiVRn, SteamVR, Envision) | OpenXR 1.0 (`libopenxr_loader.so` / `.so.1`) + Vulkan via `wgpu-hal` | Implemented |
| Any desktop (Windows, Linux, macOS) without a headset | Simulated stereo mock headset (`--vr-mock`) | Implemented |
| Meta Quest 3 standalone (Android ARM64) | OpenXR + Vulkan (`XR_KHR_android_create_instance`) | Architecture ready (see below) |

`openxr` uses the `loaded` feature so no OpenXR C/C++ SDK is required at compile time; the system OpenXR loader is
loaded dynamically at runtime on Windows, Linux, and Android. On macOS, OpenXR dependencies are compiled out completely
and `--vr-mock` remains available.

## How to Launch and Use VR

### From the menus
When an OpenXR runtime and headset are detected (`omc_render::xr::probe_xr`), an **Enter VR** button appears in the
menu bar next to **Options**, and the **Options -> Headset** tab provides headset preferences and an **Enter VR** /
**Leave VR** toggle. In the headset the menus hang on a pane in front of the player (OMC's own, see "The menus' pane"
below), where **Leave VR** takes the game back to the desktop. In a race the pause menu has **Leave VR** too.

### From the command line
- `--vr`: starts directly in OpenXR headset mode.
- `--vr-mock`: starts in the cross-platform side-by-side stereo mock headset. Drag with the left mouse button to look
  around; the right mouse button is the right laser's trigger, and the right hand points where the head looks. `C`
  recenters in a race. Elsewhere the keyboard works as on the desktop, the race's pause menu too.
- `--vr-view <cab|chase-near|chase-far>`: picks the initial VR camera view for the run.

Example with a local track and mock headset:
```bash
cargo run -- --track TPARK.SIT --vr-mock --vr-view cab
```

## Controls

Controls follow OpenMTM2 `docs/VR.md`:

### Driving (Motion Controllers)
- **Right trigger**: throttle
- **Left trigger**: brake / reverse
- **Left thumbstick** (Stick steering) or **both hands tilted like a steering wheel** (Wheel steering): steer
- **Right grip / squeeze**: shift up
- **Left grip / squeeze**: shift down
- **Right A / lower face**: horn
- **Right B / upper face**: recovery helicopter
- **Right thumbstick click**: recenter view
- **Left X / lower face**: cycle VR view (Cab, Chase Near, Chase Far)
- **Left Y / upper face**: pause (the pause menu, on the pane over the race)
- **Left thumbstick click**: YeeHaw

Driving rumble from the truck's suspension and collisions is routed to both OpenXR controllers via haptics. Keyboard
and gamepad driving continue to work seamlessly alongside the headset; when a keyboard drive key is held or a desktop
gamepad is active, it takes precedence over motion controller sticks/triggers.

### The menus' pane
OMC's own (docs/PARITY.md, "OMC's own: the menus on a pane in the headset"). OpenMTM2's headset has a VR Lobby board
between races and keeps its menus on the flat screen; OMC shows the game's own menus in the headset instead, the same
screens and panels the window shows on the desktop.

- The pane is 1 m high, as wide as the window's shape, and hangs 1.6 m ahead of the calibrated head, a little below
  the eyes, over the idle stage's grid.
- **Either laser** is the mouse: where it meets the pane is the pointer, and its **trigger** clicks and drags. The hand
  whose trigger is held keeps the pointer until it lets go; otherwise the last hand to pull its trigger at the pane
  points.
- **Thumbstick up/down**: scrolls, as the mouse wheel.
- **A / X (lower face)**: the menus' Accept (Enter). **B / Y (upper face)**: their Back (Escape).
- **Thumbstick click**: recenter.
- The keyboard and a gamepad work on the menus as on the desktop.
- Each truck preview (Driver Check-in, Garage, Race Select, the Winner's Circle's first and second places) is a window
  in the pane onto the preview's world, seen in depth with both eyes and scaled down so its subject fills the window
  as it does on the desktop.
- The start videos do not play in the headset.
- The loading screen is on the pane too, in place of OpenMTM2's Loading board.
- egui (Options and the other panels, the pause menu) is drawn larger in the headset: the pane is at most 720 points
  tall (`vr_pane::pane_zoom`).

### The pane over the race
OMC's own, in place of OpenMTM2's VR Pause and VR Options boards (`src/game/vr/vr-menus.js`). The race's pause menu,
Options, the console, GOLD's prompt and the chat box hang on the same pane, in front of the seat with the race behind
them, as the window shows them over the race.

- While it is up nothing drives and the HUD's boards are hidden. The lasers point as in the menus; a trigger or button
  still held from driving does nothing on the pane until it is let go.
- **A / X**: the pause menu's button with the focus. **B / Y**: resume. **Thumbstick click**: recenter. The keyboard
  and a gamepad work the pause menu as on the desktop.
- The pause menu has **Leave VR**, which leaves the headset with the race still paused, and no **Instant replay**,
  whose film is drawn for the window only.
- Options' **Headset** tab has the seat of the truck being driven: **Seat forward**, **Seat height**, **Seat
  sideways** and **Reset seat**. The VR Options board's other rows are the tab's own; Recentre view is the thumbstick
  click.
- Entering or leaving the headset mid-race loads the race's graphics again for the other picture: the race holds
  still for that moment, and the tire tracks laid so far are gone.

## Architecture

- **`crates/omc-rules/src/vr/`** (pure, no IO/threads, wasm32-clean):
  - `settings.rs`: `VrSettings` persisted under `"vr"` in `settings.json` (1:1 schema parity with OpenMTM2).
  - `seat.rs`: driver eye calculation from truck body geometry (`seat_from_scene_mesh`) and per-truck seat offsets.
  - `pose.rs`: head calibration (`calibrate`), scale-stripped scene-feet transforms (`tracking_pose_to_scene_feet` so
    view space stays in feet and all world/fog/shadow shaders work unmodified), `HorizonTracker`, and `ChaseSeat`.
  - `controls.rs`: `xr_drive_input`, `wheel_steer`, `stick_for_steer`, and `xr_menu_input` (the boards', unused).
  - `cab.rs`: `cab_fit`, roll-cage tube layout, gauge needle maths, and stock 4-panel `panel_box`.
  - `menu.rs`, `hud.rs`, `budget.rs`: OpenMTM2's VR board state machine (unused while the pane has the boards' work),
    20 Hz HUD board pacer, and headset graphics budgets.
  - `lobby.rs`: OpenMTM2's VR Lobby builder, unused while the menus hang on the pane.
- **`crates/omc-render/src/xr/`** (all `wgpu`, `wgpu-hal`, `ash`, and `openxr` live here):
  - `openxr_backend.rs`: native OpenXR 1.0 + `XR_KHR_vulkan_enable2` + `wgpu-hal` Vulkan device/instance interop,
    OpenXR swapchain `VkImage` import via `TextureMemory::External`, Oculus Touch / Valve Index / Khronos Simple
    Controller action profiles, and controller haptics.
  - `mock_backend.rs`: cross-platform simulated stereo headset (64 mm IPD, 90 deg FOV, side-by-side companion mirror).
  - `vr_cab.rs`: procedural modelled roll-cage cab (tubes, firewall, floor, bucket seat, cowl deck, turning steering
    wheel, live speedometer/tachometer dials and needles, shift lamp, gear strip) and stock 4-panel box cab.
  - `mod.rs`: `XrPane` (the menus' pane in seat metres, its preview windows, and where a laser meets it).
  - `overlay.rs` + `shaders/vr_overlay.wgsl`: dark idle-stage floor grid, depth-tested cab geometry, 3D seat-locked
    HUD boards with dirty-checked texture upload, the menus' pane (its picture under the previews and the one
    over them, premultiplied) and the depth mask that keeps a preview's world inside its window, controller laser
    beams + hit dot, and desktop companion mirror.
  - `renderer_xr.rs`: shared per-frame world work (shadows, water ripples, volumetric fog slices, keyframes, trucks)
    executed once, followed by stereo Left/Right passes with asymmetric OpenXR projections, VR cab/CP4 3D cockpit,
    overlays, swapchain copy, and desktop mirror blit. In the menus, `draw_menu_pane` draws the menus' picture into
    the pane (in a race `draw_panels_pane` draws the panels alone), and each preview window gets its own pass per eye:
    the world scaled down and turned so the window is its camera's picture plane, cut at the window by an oblique near
    plane.
- **`crates/omc-ui/`**:
  - **Headset** tab in Options (`options.rs`) and **Enter VR** / **Leave VR** utility button (`stage.rs`).
- **`crates/openmetalcrush/src/vr.rs`**, **`vr_pane.rs`**, **`menu_preview.rs`**, **`app.rs`**, **`screens.rs`**:
  - RGBA8 software rasteriser (`ab_glyph` with embedded League Spartan font) for crisp 3D HUD board pictures, painted
    on a thread of its own (`HudPainter`) so a board never holds up a headset frame, plus the Menus (pane) -> Loading
    (pane) -> Race (pause and panels on the pane) -> Winner's Circle (pane) lifecycle and runtime OpenXR Vulkan
    switch. A switch mid-race loads the race's graphics again for the new picture from the track scene the race
    keeps while a headset can be entered or left (`App::race_follows_headset`).
  - `logs/hitches.txt` records a headset frame that came twice as late as usual (and at least 20 ms after the one
    before), with how long the runtime held it in `xrWaitFrame`.
  - `vr_pane.rs`: the pane's size and place, and the lasers taken as the mouse (`PaneLasers`); `menu_preview.rs`
    gives every preview as a window in the headset.

## Future Meta Quest 3 Standalone Roadmap

The core rendering and rules architecture already compiles for `target_os = "android"` (`omc-render` enables `openxr`,
`ash`, and `wgpu-hal` Vulkan on `windows`, `linux`, and `android`, and `openxr_backend.rs` invokes
`entry.initialize_android_loader()` on Android). Remaining platform glue to ship a Quest 3 APK:

1. Add an Android entry point (`cdylib` target with `android-activity` / `winit` `android-native-activity` or
   `android-game-activity`) and pass the `JNIEnv` / Activity pointer to `XR_KHR_android_create_instance`.
2. Ship the Khronos/Meta `libopenxr_loader.so` ARM64 shared library inside the APK (`jniLibs/arm64-v8a/`) and add an
   `AndroidManifest.xml` with `com.oculus.intent.category.VR` and Quest 3 headset feature tags.
3. Wire Meta's `XR_FB_foveation` + `XR_FB_swapchain_update_state` (already requested in `openxr_backend.rs` when
   supported) to drive `settings.vr.foveation` dynamically on Quest's Adreno tile-based GPU.
4. Expose an Android storage picker or `/sdcard/OpenMetalCrush/` install folder discovery in `game_folder.rs` for
   loading retail MTM2 PODs on-device.
