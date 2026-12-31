# wgpu-hal 30.0.2 with one fix from wgpu 31

This is `wgpu-hal` 30.0.2 as published on crates.io (without its examples), with wgpu's
[#10805](https://github.com/gfx-rs/wgpu/pull/10805) applied to `src/dx12/device.rs`, `src/dx12/mod.rs` and
`src/dx12/shader_compilation.rs`. Nothing else is changed.

Under Direct3D 12 wgpu compiles shaders with Microsoft's FXC and shares the compiled shader between threads, but FXC's
own reference count is not safe for that. OpenMetalCrush builds its pipelines on many threads, several from the same
shader, so a compiled shader could be freed while still in use: a crash at some moment while a race loads, or later
([#10547](https://github.com/gfx-rs/wgpu/issues/10547)). With the fix the bytes are copied and shared safely.

wgpu 30 has no release with it. Remove this folder, and the `[patch.crates-io]` entry in the root `Cargo.toml`, when
OpenMetalCrush moves to wgpu 31 or later.
