// Paint that shines (OpenMTM2 src/render/gloss.js, "Glossy paint"; the numbers are game/lighting.js `PAINT`): what a
// truck's surface mirrors of the sky and the ground, by the angle it is seen at, and the sun's glint, both as far as the
// sun reaches it. Added to the lit colour before the curve and the fog (`outgoingLight`, before `opaque_fragment`).
#define_import_path omc::gloss
#import omc::view::view
#ifdef RT_REFLECTIONS
#import omc::rt_shade::rt_seen
#endif

const FACE_ON: f32 = 0.04;
const GLANCING: f32 = 0.26;
const ROUND: f32 = 0.5;
const BROAD_GLINT: f32 = 0.03;
// Along each of a part's own axes, how fast a body's bulge turns: one over the square of its half size (3.4, 3, 9.2 ft).
const BULGE: vec3<f32> = vec3<f32>(0.0865052, 0.1111111, 0.0118147);

// Which way the bulge of a body that size faces at `local` (the part's own frame), turned by `model` (`vGlossRound`).
fn gloss_round(model: mat4x4<f32>, local: vec3<f32>) -> vec3<f32> {
    return normalize((model * vec4<f32>(normalize(local * BULGE + vec3<f32>(0.0, 1e-4, 0.0)), 0.0)).xyz);
}

// The light a surface of colour `diffuse` mirrors and glints (`shine(amount)`): `n` its shading normal turned to the
// side drawn, `round` its bulge (`gloss_round`), `front` whether its front is drawn, `world` the point, `shadow` how
// much of the sun reaches it, `amount` the part's shine (1 the body's paint, 0.3 the running gear).
fn shine(diffuse: vec3<f32>, n: vec3<f32>, round: vec3<f32>, front: bool, world: vec3<f32>, shadow: f32, amount: f32) -> vec3<f32> {
    let gn = normalize(mix(normalize(n), normalize(round) * select(-1.0, 1.0, front), ROUND));
    let v = normalize(view.eye.xyz - world);
    let glance = pow(clamp(1.0 - dot(gn, v), 0.0, 1.0), 5.0);
    let back = reflect(-v, gn);
    var sky = mix(view.gloss_horizon.rgb, view.gloss_zenith.rgb, smoothstep(0.0, 0.75, back.y));
    sky = mix(view.gloss_ground.rgb, sky, smoothstep(-0.22, 0.04, back.y));
#ifdef RT_REFLECTIONS
    // OMC's traced reflections: the trucks and the world where they stand in the way of that sky (rt_shade.wgsl).
    let rt_hit = rt_seen(world + gn * 0.06, back, 4000.0, 0.0, vec2<f32>(0.0));
    sky = mix(sky, rt_hit.rgb, rt_hit.a);
#endif
    // How much of the sun reaches here: the direct light this surface got against what the sun gives it in the open.
    let sun = view.sun.xyz;
    let facing = max(dot(gn, sun), 0.0);
    let direct = diffuse * view.gloss_sun.rgb * (max(dot(n, sun), 0.0) * shadow * 0.3183099);
    let open = diffuse * view.gloss_sun.rgb * (facing * 0.3183099);
    let third = vec3<f32>(0.3333);
    let reached = clamp(dot(direct, third) / max(dot(open, third), 1e-4), 0.0, 1.0) * step(1e-3, facing);
    let to_sun = max(dot(back, sun), 1e-8);
    // OMC: the glint's strength and tightness by the weather (none under a cloud, a small point in Clear, smaller at
    // Dusk and under Night's moon), where OpenMTM2 draws a broad spot (a power of 260) in every weather.
    let glint = view.gloss_sun.rgb * (pow(to_sun, view.gloss_horizon.w) * 1.6 + pow(to_sun, 18.0) * BROAD_GLINT) * reached * view.gloss_sun.w;
    // What it mirrors, only where it is in the light: as far as the sun reaches a surface turned to it; for one turned
    // away, the open sky it faces (none for the running gear, which sits under the body).
    var open_sky = 0.0;
    if amount >= 1.0 {
        open_sky = 0.5 * pow(clamp(gn.y * 0.5 + 0.5, 0.0, 1.0), 2.0);
    }
    let lit = select(open_sky, reached, facing > 1e-3);
    return amount * view.gloss_zenith.w * ((FACE_ON + (GLANCING - FACE_ON) * glance) * sky * lit + amount * glint);
}
