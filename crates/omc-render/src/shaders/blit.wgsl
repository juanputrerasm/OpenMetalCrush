// The picture drawn at a smaller size (Options, Display, Picture size: game/graphics.js `renderScale`) stretched over
// the window, as the browser stretches OpenMTM2's canvas; the HUD is drawn over it afterwards at the window's size.
#import omc::post::{Quad, quad, t0, read}

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> Quad {
    return quad(i);
}

@fragment
fn fs_main(q: Quad) -> @location(0) vec4<f32> {
    return read(t0, q.uv);
}
