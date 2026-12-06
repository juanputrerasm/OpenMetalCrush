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
**Leave VR** toggle.

### From the command line
- `--vr`: starts directly in OpenXR headset mode.
- `--vr-mock`: starts in the cross-platform side-by-side stereo mock headset (drag with the left mouse button to look
  around, `C` to recenter, arrow keys + Enter + Escape to drive VR menus).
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
- **Left Y / upper face**: pause (opens VR Pause board)
- **Left thumbstick click**: YeeHaw

Driving rumble from the truck's suspension and collisions is routed to both OpenXR controllers via haptics. Keyboard
and gamepad driving continue to work seamlessly alongside the headset; when a keyboard drive key is held or a desktop
gamepad is active, it takes precedence over motion controller sticks/triggers.

### Menus (Lobby, Pause, VR Options, Winner's Circle)
- Point either controller's laser beam at a row and pull the trigger, or navigate with the thumbstick, A/X to select,
  and B/Y to go back.
- On the desktop keyboard: arrow keys, Enter, Escape, and `C` (recenter).

## Architecture

- **`crates/omc-rules/src/vr/`** (pure, no IO/threads, wasm32-clean):
  - `settings.rs`: `VrSettings` persisted under `"vr"` in `settings.json` (1:1 schema parity with OpenMTM2).
  - `seat.rs`: driver eye calculation from truck body geometry (`seat_from_scene_mesh`) and per-truck seat offsets.
  - `pose.rs`: head calibration (`calibrate`), scale-stripped scene-feet transforms (`tracking_pose_to_scene_feet` so
    view space stays in feet and all world/fog/shadow shaders work unmodified), `HorizonTracker`, and `ChaseSeat`.
  - `controls.rs`: `xr_drive_input`, `wheel_steer`, `stick_for_steer`, `xr_menu_input`.
  - `cab.rs`: `cab_fit`, roll-cage tube layout, gauge needle maths, and stock 4-panel `panel_box`.
  - `menu.rs`, `lobby.rs`, `hud.rs`, `budget.rs`: VR menu state machine, Lobby builder, 20 Hz HUD board pacer, and
    headset graphics budgets.
- **`crates/omc-render/src/xr/`** (all `wgpu`, `wgpu-hal`, `ash`, and `openxr` live here):
  - `openxr_backend.rs`: native OpenXR 1.0 + `XR_KHR_vulkan_enable2` + `wgpu-hal` Vulkan device/instance interop,
    OpenXR swapchain `VkImage` import via `TextureMemory::External`, Oculus Touch / Valve Index / Khronos Simple
    Controller action profiles, and controller haptics.
  - `mock_backend.rs`: cross-platform simulated stereo headset (64 mm IPD, 90 deg FOV, side-by-side companion mirror).
  - `vr_cab.rs`: procedural modelled roll-cage cab (tubes, firewall, floor, bucket seat, cowl deck, turning steering
    wheel, live speedometer/tachometer dials and needles, shift lamp, gear strip) and stock 4-panel box cab.
  - `overlay.rs` + `shaders/vr_overlay.wgsl`: dark idle-stage floor grid, depth-tested cab geometry, 3D seat-locked
    HUD/menu boards with dirty-checked texture upload, controller laser beams + hit dot, and desktop companion mirror.
  - `renderer_xr.rs`: shared per-frame world work (shadows, water ripples, volumetric fog slices, keyframes, trucks)
    executed once, followed by stereo Left/Right passes with asymmetric OpenXR projections, VR cab/CP4 3D cockpit,
    overlays, swapchain copy, and desktop mirror blit.
- **`crates/omc-ui/`**:
  - **Headset** tab in Options (`options.rs`) and **Enter VR** / **Leave VR** utility button (`stage.rs`).
- **`crates/openmetalcrush/src/vr.rs`**, **`app.rs`**, **`screens.rs`**:
  - RGBA8 software rasteriser (`ab_glyph` with embedded League Spartan font) for crisp 3D HUD & menu boards, plus
    full Lobby -> Loading -> Race -> Pause/VR Options -> Winner's Circle lifecycle and runtime OpenXR Vulkan switch.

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
