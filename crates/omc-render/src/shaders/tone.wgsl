// The curve bright light is rolled off by (OpenMTM2 src/render/light-rig.js `TONE_GLSL`, game/lighting.js
// `toneCurve`): up to the knee a colour is shown as it is, so the game's art keeps its colours; above it the brightest
// channel is eased toward 1, which it reaches only at infinity, and the colour pales as it nears it. No bindings, so the
// post passes import it as the materials do (omc::tone).
#define_import_path omc::tone

const TONE_KNEE: f32 = 0.7;
const TONE_PALE: f32 = 0.18;

fn tone_curve(color: vec3<f32>) -> vec3<f32> {
    let peak = max(color.r, max(color.g, color.b));
    if peak <= TONE_KNEE {
        return color;
    }
    let room = 1.0 - TONE_KNEE;
    let eased = 1.0 - room * room / (peak + room - TONE_KNEE);
    let pale = 1.0 - 1.0 / (TONE_PALE * (peak - eased) + 1.0);
    return mix(color * (eased / peak), vec3<f32>(eased), pale);
}

// three.js's sRGBTransferOETF (render/aa.js `mtmLinearToSrgb`), for a pass that encodes for itself.
fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let x = max(c, vec3<f32>(0.0));
    return select(pow(x, vec3<f32>(0.41666)) * 1.055 - vec3<f32>(0.055), x * 12.92, x <= vec3<f32>(0.0031308));
}
