// How the fog reaches every material with "Volumetric weather" on (OpenMTM2 src/render/atmosphere.js
// `installAtmosphere`'s fog chunks, `fogDims`, `veilSky`, `veilBackdropShader`): the volume where the weather has one
// (omc::atmosphere), three.js's linear fog (view.wgsl `fog_mix`) where it has none (Dusk, Night, Pitch Black). A
// surface that shades itself (the ground's detail, the water) calls `fog_volume` where it would call `fog_mix`.
//
// The whole slices of the line along a fragment's way are read from the picture of them worked out once a frame
// (fog_state.wgsl, render/fog-state.js), where that picture is this eye's; the fragment works out only the slice it ends
// in and the even fog beyond. Another eye (the mirror's) and a fog with billows work it out slice by slice.
#define_import_path omc::fog
#import omc::view::{view, fog_mix}
#import omc::atmosphere as atm

@group(0) @binding(12) var fog_state: texture_2d<f32>;
@group(0) @binding(14) var fog_state_sampler: sampler;

// The line along `dir` after `whole` slices (1 to 5): how much of the light still comes through and the fog's light
// seen so far, from the frame's picture (`mtmFogStateAfter`).
fn state_after(dir: vec3<f32>, whole: i32) -> vec2<f32> {
    let clip = atm::atmos.state_view * vec4<f32>(dir, 0.0);
    // A way just past the picture's edge (TAA's shift) takes the edge's; a read never takes from the next band.
    let band = atm::atmos.band.xy;
    let at = clamp((clip.xy / max(clip.w, 1e-6) * 0.5 + 0.5) * band, vec2<f32>(0.5), band - 0.5);
    let kept = textureSampleLevel(fog_state, fog_state_sampler, (at + vec2<f32>(f32((whole - 1) / 2) * band.x, 0.0)) / atm::atmos.band.zw, 0.0);
    if (whole - 1) % 2 == 0 {
        return kept.xy;
    }
    return kept.zw;
}

// Whether the frame's picture holds this eye's fog along `dir` (`mtmFogStateEye`).
fn state_readable(dir: vec3<f32>) -> bool {
    if atm::atmos.state_eye.w < 0.5 || distance(view.eye.xyz, atm::atmos.state_eye.xyz) > 0.01 {
        return false;
    }
    return (atm::atmos.state_view * vec4<f32>(dir, 0.0)).w > 0.0;
}

// `mtmFogAlong` for a fragment: the whole slices from the frame's picture where it holds them, the rest worked out.
fn along(dir: vec3<f32>, dist: f32, jitter: f32) -> vec2<f32> {
    let eye = view.eye.xyz;
    let l = atm::line();
    if l.far > 0.0 && state_readable(dir) {
        let whole = min(l.slices, i32(f32(l.slices) * sqrt(max(dist, 0.0) / l.far)));
        // (Before the first slice's end nothing is behind the eye: all the light, none of the fog's.)
        var kept = vec2<f32>(1.0, 0.0);
        if whole > 0 {
            kept = state_after(dir, whole);
        }
        var cs = kept;
        var start = 0.0;
        let part = f32(whole) / f32(l.slices);
        start = l.far * part * part;
        if whole < l.slices && dist > start {
            // The slice the line ends in, whole, from the same picture: the line has passed as much of it as it is
            // long in it, as through a fog as thick all along that slice as the slice is on the whole.
            let next = state_after(dir, whole + 1);
            let part_next = f32(whole + 1) / f32(l.slices);
            let t = clamp((dist - start) / (l.far * part_next * part_next - start), 0.0, 1.0);
            let lets = clamp(next.x / max(cs.x, 1e-6), 0.0, 1.0);
            let through = pow(lets, t);
            let gained = next.y - cs.y;
            if lets < 0.9999 {
                cs.y += gained * (1.0 - through) / (1.0 - lets);
            } else {
                cs.y += gained * t;
            }
            cs.x *= through;
            start = dist;
        }
        return atm::along_from(eye, dir, dist, jitter, l, l.slices, start, cs);
    }
    return atm::along_from(eye, dir, dist, jitter, l, 0, 0.0, vec2<f32>(1.0, 0.0));
}

// A fragment at `world` (view depth `depth`, at `frag` on the picture) seen through the fog (`mtmFogApply`); three.js's
// linear fog where the weather has no volume.
fn fog_volume(color: vec3<f32>, world: vec3<f32>, depth: f32, frag: vec2<f32>) -> vec3<f32> {
    if !atm::on() {
        return fog_mix(color, depth);
    }
    let off = world - view.eye.xyz;
    let dist = length(off);
    let dir = off / max(dist, 1e-4);
    let over = atm::over_from(view.eye.xyz, dir, dist, along(dir, dist, atm::jitter(frag)));
    return atm::from_screen(atm::to_screen(color) * (1.0 - over.a) + over.rgb);
}

// How much of the light a thing that adds its light to the picture keeps (a lamp's lens, its beam): the fog between the
// eye and it dims it (`fogDims`, `MTM_FOG_DIMS`), with three.js's linear fog where the weather has no volume; nothing
// where the port's first light is not fogged (`classicFogDims`, `setLightsInFog`).
fn fog_dims(world: vec3<f32>, depth: f32, frag: vec2<f32>) -> f32 {
    if atm::atmos.misc.y < 0.5 {
        return 1.0;
    }
    if !atm::on() {
        return 1.0 - clamp((depth - view.fog.x) / max(view.fog.y - view.fog.x, 1e-3), 0.0, 1.0) * view.fog.z;
    }
    let off = world - view.eye.xyz;
    let dist = length(off);
    let dir = off / max(dist, 1e-4);
    return 1.0 - max(along(dir, dist, atm::jitter(frag)).x, atm::far_fade(dist));
}

// How much of a point at `world` the far fade makes see-through, so a drawn backdrop behind the world shows through it
// (`mtmFogDissolve`); 0 where the far fade is to the fog's colour. An opaque material that takes it is drawn blended
// (source alpha, one less source alpha; alpha kept) with `1 - fog_dissolve` its alpha (`fadesToBackdrop`).
fn fog_dissolve(world: vec3<f32>) -> f32 {
    if !atm::on() || atm::atmos.s[7].w < 0.5 {
        return 0.0;
    }
    return smoothstep(atm::atmos.s[1].x, atm::atmos.s[1].y, length(world - view.eye.xyz));
}

// The sky dome's fragment at `world` veiled by the fog (`veilSky`).
fn fog_sky(color: vec3<f32>, world: vec3<f32>) -> vec3<f32> {
    return atm::sky(color, view.eye.xyz, normalize(world - view.eye.xyz));
}

// A backdrop's fragment at `world` veiled (`veilBackdropShader`).
fn fog_backdrop(color: vec3<f32>, world: vec3<f32>) -> vec3<f32> {
    return atm::backdrop(color, view.eye.xyz, world - view.eye.xyz);
}
