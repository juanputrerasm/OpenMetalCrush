// What casts the sun's shadow, drawn into one cascade's depth map (render/sun-shadows.js; three.js's depth material
// with the material's cut-out, track-scene.js `facingDepthMaterial` for the camera-facing objects).

struct Instance {
    model: mat4x4<f32>,
    // x: flags (1 camera-facing); y: 1 once the simulation has moved it (drawn with what moves, not in the kept copy).
    info: vec4<u32>,
};

struct Caster {
    view_proj: mat4x4<f32>,
    // xy: the sun's way across the ground, the sine and cosine of a facing object's turn; zw: the world copy's offset.
    turn: vec4<f32>,
    // x: 1 to leave the loose objects out (the kept copy); y: the cascade; z: 1 for the ground in every copy of the
    // world (Natural light: sun-shadows.js `enableSunShadows` `natural`), instance i its copy i, and w its instance; 2 for
    // the trucks and the 3D cockpit, whose `info.y` is the mud's colour or the gear, not the flags above. In the kept
    // copy w is how far the eye may go before it is drawn afresh, feet (an f32's bits), for the vegetation's bands.
    mode: vec4<u32>,
    // The world's nine copies for the ground (x, z offset in scene feet; w 0 where the cascade cannot reach it).
    copies: array<vec4<f32>, 9>,
};

@group(0) @binding(0) var<uniform> caster: Caster;
@group(0) @binding(1) var<storage, read> instances: array<Instance>;
@group(1) @binding(0) var art: texture_2d_array<f32>;
@group(1) @binding(1) var art_sampler: sampler;

#ifdef VEG_SHADOW
// Community Patch 4's vegetation casting (vegetation.rs, render/vegetation.js `fadeDepthMaterial`): the bands as drawn,
// then as cast, each
// chunk's shift to the copy of the world nearest the eye, and after the chunks the eye (scene feet) the bands are
// measured from.
@group(2) @binding(0) var<storage, read> veg_bands: array<vec4<f32>>;
@group(2) @binding(1) var<storage, read> veg_shifts: array<vec4<f32>>;
#endif

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) flags: u32,
    @location(4) normal: vec3<f32>,
};

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) flags: u32,
#ifdef VEG_SHADOW
    @location(2) veg_fade: f32,
#endif
};

// A camera-facing object held square to the sun, whichever way the camera looks (track-scene.js `mtmFace`).
fn face(v: vec3<f32>, turn: vec2<f32>) -> vec3<f32> {
    return vec3<f32>(v.x * turn.y + v.z * turn.x, v.y, v.z * turn.y - v.x * turn.x);
}

@vertex
fn vs_main(v: VertexIn, @builtin(instance_index) ii: u32) -> VertexOut {
    var out: VertexOut;
    out.uv = v.uv;
    out.flags = v.flags;
    if caster.mode.z == 1u {
        // The ground, drawn from behind (front faces culled), in copy `ii` of the world.
        let copy = caster.copies[min(ii, 8u)];
        if copy.w == 0.0 {
            out.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
            return out;
        }
        let world = (instances[caster.mode.w].model * vec4<f32>(v.position, 1.0)).xyz + vec3<f32>(copy.x, 0.0, copy.y);
        out.clip = caster.view_proj * vec4<f32>(world, 1.0);
        return out;
    }
    let inst = instances[ii];
#ifdef VEG_SHADOW
    // An instance by its own distance from the eye, as the eye draws it (`vVegFade`), at its chunk's copy of the world.
    let shift = veg_shifts[inst.info.y].xy;
    let world = (inst.model * vec4<f32>(v.position, 1.0)).xyz + vec3<f32>(shift.x, 0.0, shift.y);
    let at = inst.model[3].xyz + vec3<f32>(shift.x, 0.0, shift.y);
    let band = veg_bands[arrayLength(&veg_bands) / 2u + inst.info.w];
    let dist = max(distance(at, veg_shifts[arrayLength(&veg_shifts) - 1u].xyz) - bitcast<f32>(caster.mode.w), 0.0);
    let rise = select(step(band.x, dist), clamp((dist - band.x) / (band.y - band.x), 0.0, 1.0), band.y > band.x);
    let fall = select(1.0 - step(band.z, dist), 1.0 - clamp((dist - band.z) / (band.w - band.z), 0.0, 1.0), band.w > band.z);
    let shown = rise * fall;
    out.veg_fade = select(shown, -shown, rise < 1.0);
    out.clip = select(caster.view_proj * vec4<f32>(world, 1.0), vec4<f32>(2.0, 2.0, 2.0, 1.0), shown <= 0.0);
    return out;
#else
    // A shadow shell's placement while the camera is inside one (shells.rs, sun-shadows.js `_updateShells`: info.y
    // bit 1), and in the kept copy what the simulation has moved (bit 0): outside every clip volume, not drawn.
    if caster.mode.z != 2u && ((inst.info.y & 2u) != 0u || (caster.mode.x == 1u && (inst.info.y & 1u) != 0u)) {
        out.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return out;
    }
    var local = v.position;
    if (inst.info.x & 1u) != 0u {
        local = face(local, caster.turn.xy);
    }
    let world = (inst.model * vec4<f32>(local, 1.0)).xyz + vec3<f32>(caster.turn.z, 0.0, caster.turn.w);
    out.clip = caster.view_proj * vec4<f32>(world, 1.0);
    return out;
#endif
}

@fragment
fn fs_main(in: VertexOut) {
#ifdef VEG_SHADOW
    // A shadow is cast only where the eye draws the instance, fading with it: a dither over the map's texels (world.wgsl),
    // which the shadow's filter smooths.
    if abs(in.veg_fade) < 1.0 {
        let noise = fract(52.9829189 * fract(dot(in.clip.xy, vec2<f32>(0.06711056, 0.00583715))));
        if select(in.veg_fade <= noise, -in.veg_fade < 1.0 - noise, in.veg_fade < 0.0) {
            discard;
        }
    }
#endif
    // A cut-out casts its shape: texels under its alpha test are left out (alphaTest: half, or MRGL_MATERIAL's ALPHAREF
    // in sixteenths in bits 8 to 11, as world.wgsl; three.js's depth material takes the material's `alphaTest`).
    if ((in.flags >> 18u) & 1u) != 0u {
        let a = textureSampleLevel(art, art_sampler, in.uv, in.flags & 0xffu, 0.0).a;
        let cut_k = (in.flags >> 8u) & 15u;
        if a < select(0.5, f32(cut_k) / 16.0, cut_k != 0u) {
            discard;
        }
    }
}
