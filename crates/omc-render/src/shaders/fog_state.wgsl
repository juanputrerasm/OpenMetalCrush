// The fog along every way from the eye, worked out once a frame (OpenMTM2 src/render/fog-state.js `PASS_FRAGMENT`;
// docs/VISUALS.md "Worked out ahead"). The slices end at the same distances on every line, so what a line has met by
// the end of a slice it passes whole depends on its way alone. A small picture of the ways the eye looks in, a
// sixteenth of the screen's size each way, holds in three bands side by side (after slices one and two, three and four,
// and five) how much of the light still comes through and how much of the fog's light has been seen. Here a compute
// pass works each point of it out with the slices' own code (omc::atmosphere `slice`); fog.wgsl reads it.
#import omc::atmosphere as atm

@group(0) @binding(15) var picture: texture_storage_2d<rgba16float, write>;

@compute @workgroup_size(8, 8)
fn cs_main(@builtin(global_invocation_id) id: vec3<u32>) {
    let band_size = atm::atmos.band.xy;
    if f32(id.x) >= band_size.x * 3.0 || f32(id.y) >= band_size.y {
        return;
    }
    let band = floor(f32(id.x) / band_size.x);
    // The point's place on the picture, y up as the picture's clip space is.
    let at = vec2<f32>(f32(id.x) - band * band_size.x + 0.5, f32(id.y) + 0.5) / band_size;
    let end = atm::atmos.from_view * vec4<f32>(at * 2.0 - 1.0, 1.0, 1.0);
    let eye = atm::atmos.state_eye.xyz;
    let dir = normalize(end.xyz / end.w - eye);
    // The line as fog.wgsl's `along` takes it, slice by slice, to the last this band keeps.
    let l = atm::line();
    var cs = vec2<f32>(1.0, 0.0);
    var start = 0.0;
    let kept = i32(band);
    let last = kept * 2 + 2;
    var state = vec4<f32>(1.0, 0.0, 1.0, 0.0);
    for (var i = 0; i < 6; i++) {
        if i >= l.slices || i >= last {
            break;
        }
        let part = f32(i + 1) / f32(l.slices);
        let to = l.far * part * part;
        cs = atm::slice(eye, dir, start, to, l, 0.5, cs);
        start = to;
        if i / 2 == kept {
            if i % 2 == 0 {
                state = vec4<f32>(cs, state.zw);
            } else {
                state = vec4<f32>(state.xy, cs);
            }
        }
    }
    textureStore(picture, vec2<i32>(id.xy), state);
}
