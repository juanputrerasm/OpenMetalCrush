// Terrain, placed objects and trucks (render/track-scene.js, render/truck-object.js): texture arrays, cut-outs, the
// lights of light.wgsl, the linear haze. WORLD_COPIES draws each instance in the nine copies of the world; without it
// (the trucks) once, where the app put it. NATURAL_LIGHT (light.wgsl) and GLOSS (gloss.wgsl) are Phase 5's switches;
// without them this is the Off preset's picture.
#import omc::view::{view, fog_mix, view_depth, sun_shadow, ambient_occlusion, bounced_light, reflected_light}
#import omc::light::{lambert_foliage, tone}
#import omc::gloss::{gloss_round, shine}
#ifdef VOLUMETRIC
// Volumetric weather: the fog as a volume (fog.wgsl, render/atmosphere.js).
#import omc::fog::{fog_volume, fog_backdrop, fog_dissolve}
#endif
#ifdef POOLS
// The lights on the ground (light.wgsl): the headlights' pools, the start gantry's light.
#import omc::light::pools_light
#endif
#ifdef CP3
// Community Patch 3's shading (track-scene.js `modelMaterial`): a lit record's Phong, the sky it mirrors and its
// Fresnel term, a normal map and occlusion. Only the parts that have it are drawn by this variant (renderer.rs
// `PipeKey::cp3`), so the game's own art keeps the Lambert above.
#import omc::light::{sun_light, ambient_light}
#endif

struct Instance {
    model: mat4x4<f32>,
    // x: flags (1 camera-facing, 2 takes no sun shadow: the 3D cockpit, render/cockpit3d.js `receiveShadow = false`);
    // z: how strongly the part shines with Glossy paint, as f32 bits (truck-object.js `userData.gloss`; 0 none).
    // OMC's wet and dirty trucks (renderer.rs `TruckGrime::words`): flag 8 a truck's part with grime, 16 one of its
    // wheels, 32 a wheel whose inner side (toward the body) is its +x; y the cover's colour and amount, w its wetness and the line on the body above which it is splashed less.
    info: vec4<u32>,
};

@group(0) @binding(1) var<storage, read> instances: array<Instance>;
@group(1) @binding(0) var art: texture_2d_array<f32>;
@group(1) @binding(1) var art_sampler: sampler;
#ifdef VEG_FADE
// Community Patch 4's vegetation (vegetation.rs, render/vegetation.js): each band [in0, in1, out0, out1] (an instance's
// info.w), each chunk's shift to the copy of the world nearest the eye (its info.y, scene feet in x and y).
@group(2) @binding(0) var<storage, read> veg_bands: array<vec4<f32>>;
@group(2) @binding(1) var<storage, read> veg_shifts: array<vec4<f32>>;
#endif

#ifdef CP3
// The sky the reflective materials mirror (track-scene.js `setReflectionSky`: the race's sky, read as an
// equirectangular picture at its full size).
@group(2) @binding(0) var cp3_sky: texture_2d_array<f32>;
@group(2) @binding(1) var cp3_sky_sampler: sampler;

const CP3_PI: f32 = 3.14159265;

// three.js `perturbNormal2Arb`: the normal map's normal `map_n` on a face of normal `n`, the tangent frame from the
// screen derivatives of the position (`q0`, `q1`) and of the texture coordinates (`st0`, `st1`). WGSL's y derivative
// runs down the screen where GLSL's runs up, which turns the frame over: `face_dir` comes in negated for it.
fn cp3_perturb(q0: vec3<f32>, q1: vec3<f32>, st0: vec2<f32>, st1: vec2<f32>, n: vec3<f32>, map_n: vec3<f32>, face_dir: f32) -> vec3<f32> {
    let q1perp = cross(q1, n);
    let q0perp = cross(n, q0);
    let t = q1perp * st0.x + q0perp * st1.x;
    let b = q1perp * st0.y + q0perp * st1.y;
    let det = max(dot(t, t), dot(b, b));
    let scale = select(face_dir * inverseSqrt(det), 0.0, det == 0.0);
    return normalize(t * (map_n.x * scale) + b * (map_n.y * scale) + n * map_n.z);
}
#endif

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
    // Layer in the low 16 bits, the lamp (1 red, 2 green) in bits 16-17, cut-out in bit 18, lit in bit 19, smooth in
    // bit 20, the texture cycle's frames in bits 21-25, the weather's shade over the classic ground in bit 26, CP4's
    // foliage in sixteenths in bits 27-31.
    @location(3) flags: u32,
    @location(4) normal: vec3<f32>,
#ifdef CP3
    // Community Patch 3's shading (renderer.rs `cp3_words`).
    @location(5) ext: vec2<u32>,
#endif
};

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) @interpolate(flat) flags: u32,
    @location(3) depth: f32,
    @location(4) world: vec3<f32>,
    @location(5) normal: vec3<f32>,
    @location(6) @interpolate(flat) inst_flags: u32,
#ifdef GLOSS
    @location(7) round: vec3<f32>,
    @location(8) @interpolate(flat) gloss: f32,
#endif
#ifdef START_LAMPS
    // Where a point of a start lamp bar is on its model, and the model's normal there (start-lamps.js `vLampAt`,
    // `vLampFacing`).
    @location(9) lamp_at: vec3<f32>,
    @location(10) lamp_facing: vec3<f32>,
#endif
#ifdef VEG_FADE
    // How much of the instance its band shows (`vVegFade`).
    @location(11) veg_fade: f32,
#endif
#ifdef CP3
    @location(12) @interpolate(flat) ext: vec2<u32>,
#endif
    // OMC's wet and dirty trucks: where the point is on its part, and the part's grime words (`info.y`, `info.w`).
    @location(13) grime_at: vec3<f32>,
    @location(14) @interpolate(flat) grime: vec2<u32>,
    // And the part's own normal there.
    @location(15) grime_n: vec3<f32>,
};

#ifdef START_LAMPS
// The bar's face (start-lamps.js `mtmLampOff`): how far a point is from the middle of the nearest lamp, in lamp radii;
// 9 off the face.
fn lamp_off(at: vec3<f32>, facing: vec3<f32>, bar: vec4<f32>) -> f32 {
    if abs(facing.z) < 0.5 {
        return 9.0;
    }
    let cell = (bar.y - bar.x) / bar.w;
    let off = vec2<f32>((fract((at.x - bar.x) / cell) - 0.5) * cell, at.y - bar.z);
    return length(off) / 0.72;
}

// The face of the bar a point of colour `k` (0 red, 1 green) lies on, by its box in the model's frame (start-lamps.js:
// each bar its own `uLampBar`); its colour's first bar's where it lies on none of them.
fn lamp_bar(at: vec3<f32>, k: u32) -> vec4<f32> {
    let n = min(u32(view.gantry_bar_count.x), 8u);
    for (var b = 0u; b < n; b++) {
        let lo = view.gantry_bars[b * 2u];
        let hi = view.gantry_bars[b * 2u + 1u];
        if u32(hi.w) == k + 1u && all(at >= lo.xyz - vec3<f32>(0.01)) && all(at <= hi.xyz + vec3<f32>(0.01)) {
            return vec4<f32>(lo.x, hi.x, (lo.y + hi.y) * 0.5, lo.w);
        }
    }
    return view.gantry_face[k];
}
#endif

// OMC's wet and dirty trucks: smooth noise, 0 to 1, over a part's own frame (feet).
fn grime_hash(p: vec3<f32>) -> f32 {
    return fract(sin(dot(p, vec3<f32>(127.1, 311.7, 74.7))) * 43758.5453);
}
fn grime_noise(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(mix(grime_hash(i), grime_hash(i + vec3<f32>(1.0, 0.0, 0.0)), u.x), mix(grime_hash(i + vec3<f32>(0.0, 1.0, 0.0)), grime_hash(i + vec3<f32>(1.0, 1.0, 0.0)), u.x), u.y);
    let b = mix(mix(grime_hash(i + vec3<f32>(0.0, 0.0, 1.0)), grime_hash(i + vec3<f32>(1.0, 0.0, 1.0)), u.x), mix(grime_hash(i + vec3<f32>(0.0, 1.0, 1.0)), grime_hash(i + vec3<f32>(1.0, 1.0, 1.0)), u.x), u.y);
    return mix(a, b, u.z);
}

// How thick the cover lies at `at` (its own frame, feet), 0 to 1: `amount` of it as a film that thins and thickens
// softly, not in blots. On a wheel `take` says how much this point of the rubber takes (the tread more than the
// sidewalls, the faces of the blocks more than the grooves); the body below `line`, splashed less and less above it,
// faces turned down more.
fn grime_cover(at: vec3<f32>, amount: f32, line: f32, wheel: bool, down: f32, take: f32) -> f32 {
    let n = grime_noise(at * 1.7) * 0.55 + grime_noise(at * 5.3 + vec3<f32>(7.0)) * 0.3 + grime_noise(at * 15.0) * 0.15;
    var reach = take;
    if !wheel {
        reach = 1.0 - smoothstep(line - 0.5, line + 2.5, at.y + (n - 0.5) * 2.0);
        reach = min(1.0, reach + down * 0.3);
    }
    // Thin where the noise is low, never a hard edge; a thick cover closes over the whole of it.
    let a = amount * reach;
    return clamp(a * (0.45 + 1.1 * n) + a * a * 0.4, 0.0, 1.0);
}

// What a truck's part keeps from the open sky where it shades itself, without the ray-traced ambient occlusion: faces
// turned down see the ground, a wheel's inner side the body and the frame, the body under its mud line the running gear
// (1 open).
fn grime_shade(down: f32, inner: f32, below: f32) -> f32 {
    return mix(1.0, 0.45, down) * mix(1.0, 0.55, inner) * mix(1.0, 0.6, below);
}

// Camera-facing scenery turned about its own vertical so its +z points at the camera (track-scene.js `mtmFacing`):
// the sine and cosine of the turn from where it stands (its instance, a move without a turn, plus the world copy's
// offset), facing as placed when the camera is right above.
fn facing_turn(place: vec3<f32>) -> vec2<f32> {
    let to_camera = view.eye.xz - place.xz;
    let d = length(to_camera);
    return select(vec2<f32>(0.0, 1.0), to_camera / d, d > 1e-4);
}

// A vertex or normal turned (track-scene.js `mtmFace`).
fn face(v: vec3<f32>, turn: vec2<f32>) -> vec3<f32> {
    return vec3<f32>(v.x * turn.y + v.z * turn.x, v.y, v.z * turn.y - v.x * turn.x);
}

@vertex
fn vs_main(v: VertexIn, @builtin(instance_index) ii: u32) -> VertexOut {
#ifdef WORLD_COPIES
    // Copy k's instances follow copy k - 1's (one render bundle a copy, only those in reach drawn).
    let n = u32(view.light.z);
    let slot = ii % n;
    let copy = view.copies[ii / n];
#else
    let slot = ii;
#ifdef VEG_FADE
    let copy = vec4<f32>(veg_shifts[instances[slot].info.y].xy, 0.0, 1.0);
#else
    let copy = vec4<f32>(0.0, 0.0, 0.0, 1.0);
#endif
#endif
    let inst = instances[slot];
    let offset = vec3<f32>(copy.x, 0.0, copy.y);
    var local = v.position;
    var normal = v.normal;
    if (inst.info.x & 1u) != 0u {
        let turn = facing_turn(inst.model[3].xyz + offset);
        local = face(local, turn);
        normal = face(normal, turn);
    }
#ifdef BACKDROP
    // Centred on the camera, its height too, so its horizon is the eye's, behind everything (the far plane):
    // render/track-scene.js `updateTrackWorld`, `parts.backdrops.position.copy(camera.position)`.
    let world = (inst.model * vec4<f32>(local, 1.0)).xyz + view.eye.xyz;
    var out: VertexOut;
    out.clip = view.view_proj * vec4<f32>(world, 1.0);
    out.clip.z = out.clip.w;
#else
    let world = (inst.model * vec4<f32>(local, 1.0)).xyz + offset;
    var out: VertexOut;
    out.clip = view.view_proj * vec4<f32>(world, 1.0);
#endif

#ifdef VEG_FADE
    // Shown by its own distance from the eye (render/vegetation.js `VERTEX`); wholly out of its band, outside the picture.
    {
        let band = veg_bands[inst.info.w];
        let d = distance(inst.model[3].xyz + offset, view.eye.xyz);
        let rise = select(step(band.x, d), clamp((d - band.x) / (band.y - band.x), 0.0, 1.0), band.y > band.x);
        let fall = select(1.0 - step(band.z, d), 1.0 - clamp((d - band.z) / (band.w - band.z), 0.0, 1.0), band.w > band.z);
        out.veg_fade = rise * fall;
        if out.veg_fade <= 0.0 {
            out.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        }
    }
#endif
    out.uv = v.uv;
    out.color = v.color;
    // A 4x4 Evolution lens group's glow (renderer.rs `GLOW_INSTANCE`): its art's colour times its brightness, added to
    // the picture by its alpha as three.js's `AdditiveBlending` at `color` passes and `opacity` brightness.
    if (inst.info.x & 4u) != 0u {
        out.color = vec4<f32>(v.color.rgb * bitcast<f32>(inst.info.w), v.color.a);
    }
    out.flags = v.flags;
    out.depth = view_depth(world);
    out.world = world;
    out.normal = normalize((inst.model * vec4<f32>(normal, 0.0)).xyz + vec3<f32>(0.0, 1e-6, 0.0));
    out.inst_flags = inst.info.x;
    out.grime_at = local;
    out.grime_n = normal;
    out.grime = inst.info.yw;
#ifdef CP3
    out.ext = v.ext;
#endif
#ifdef START_LAMPS
    out.lamp_at = v.position;
    out.lamp_facing = v.normal;
#endif
#ifdef GLOSS
    out.gloss = bitcast<f32>(inst.info.z);
    out.round = gloss_round(inst.model, local);
#endif
    return out;
}

@fragment
fn fs_main(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
#ifdef VEG_FADE
    // A fade as a dither over the picture (interleaved gradient noise).
    if in.veg_fade < 1.0 && in.veg_fade <= fract(52.9829189 * fract(dot(in.clip.xy, vec2<f32>(0.06711056, 0.00583715)))) {
        discard;
    }
#endif
    // The texture cycle (track-scene.js `cycleTexture`, 15 frames a second): its frames in consecutive layers.
    let frames = max((in.flags >> 21u) & 31u, 1u);
    let layer = (in.flags & 0xffu) + u32(view.light.y) % frames;
    // The faceted normal, before any branch (derivatives need uniform control flow).
    let flat_n = normalize(cross(dpdx(in.world), dpdy(in.world)));
#ifdef CP3
    // The normal map's frame and its texel and the occlusion's, here in uniform control flow (renderer.rs `cp3_words`:
    // the layers in the part's own array, their bytes stored so the array's sRGB reading gives them back).
    let cp3_q0 = dpdx(in.world);
    let cp3_q1 = dpdy(in.world);
    let cp3_st0 = dpdx(in.uv);
    let cp3_st1 = dpdy(in.uv);
    let cp3_nt = textureSample(art, art_sampler, in.uv, in.ext.x & 0xffu);
    let cp3_ao = textureSample(art, art_sampler, in.uv, (in.ext.x >> 9u) & 0xffu).r;
#endif
    var c = textureSample(art, art_sampler, in.uv, layer) * in.color;
    let lamp = (in.flags >> 16u) & 3u;
#ifdef START_LAMPS
    // "Truck lamps"' gantry (start-lamps.js): glass in a dark housing with a pale rim round each lamp, and a lit lamp
    // hottest at its middle (`totalEmissiveRadiance`, added once the bar is lit).
    var lamp_glow = vec3<f32>(0.0);
    if lamp != 0u {
        let k = lamp - 1u;
        let r = lamp_off(in.lamp_at, in.lamp_facing, lamp_bar(in.lamp_at, k));
        let glass = 1.0 - smoothstep(0.9, 1.0, r);
        let rim = smoothstep(0.96, 1.04, r) * (1.0 - smoothstep(1.1, 1.2, r));
        let tone = select(vec3<f32>(0.1, 1.0, 0.32), vec3<f32>(1.0, 0.045, 0.02), k == 0u);
        c = vec4<f32>(mix(vec3<f32>(0.035), tone * 0.09 + 0.02, glass) + vec3<f32>(0.12) * rim, 1.0);
        lamp_glow = view.gantry_lit[k].rgb * glass * 3.0 * (0.35 + 0.65 * exp(-r * r * 2.5));
    }
#else
    if lamp == 1u {
        c = vec4<f32>(view.lamp_red.rgb, 1.0);
    } else if lamp == 2u {
        c = vec4<f32>(view.lamp_green.rgb, 1.0);
    }
#endif
    // The cut-out's alpha test (track-scene.js `modelMaterial` `alphaTest`): half, or MRGL_MATERIAL's ALPHAREF in
    // sixteenths (bits 8 to 11).
    let cut_k = (in.flags >> 8u) & 15u;
    let cut = select(0.5, f32(cut_k) / 16.0, cut_k != 0u);
#ifdef CLEAN_EDGES
    // Natural light's clean edges on a world model's cut-out (track-scene.js `createModelLibrary` `cleanEdges`:
    // `alphaToCoverage`, three.js alphatest_fragment's ALPHA_TO_COVERAGE), this variant drawing only those
    // (renderer.rs `PipeKey::coverage`): the alpha ramped over a pixel's change of it, which a multisampled pipeline
    // spreads over the samples; kept where above 0.5 as before. The step is worked out here, outside any branch (derivatives need uniform control flow).
    let edge = max(fwidth(c.a), 1e-5);
    if ((in.flags >> 18u) & 1u) != 0u {
        c.a = smoothstep(cut, cut + edge, c.a);
        if c.a == 0.0 {
            discard;
        }
    }
#else
    if ((in.flags >> 18u) & 1u) != 0u && c.a < cut {
        discard;
    }
#endif
    var rgb = c.rgb;
#ifdef GLOSS
    var gloss = in.gloss;
#endif
    // The ambient light a grimed truck part keeps (`grime_shade`).
    var grime_occlusion = 1.0;
    // OMC's wet and dirty trucks: the cover over the art in its colour, darker wet; a wet tire darker; mud dulls the
    // paint's shine and water gives the tires and the cover one.
    if (in.inst_flags & 8u) != 0u {
        let g = unpack4x8unorm(in.grime.x);
        let wet = f32(in.grime.y & 0xffffu) / 65535.0;
        let line = f32(in.grime.y >> 16u) / 256.0 - 64.0;
        let wheel = (in.inst_flags & 16u) != 0u;
        let down = max(-normalize(in.normal).y, 0.0);
        let ln = normalize(in.grime_n + vec3<f32>(0.0, 1e-6, 0.0));
        // The art's brightness against its own blur (a small mip): the raised faces of a tire's tread are drawn lighter
        // than its grooves, so they take the dirt and the grooves stay rubber.
        let lum = dot(c.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
        let around = dot(textureSampleLevel(art, art_sampler, in.uv, layer, 4.0).rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
        let raised = smoothstep(0.7, 1.15, lum / max(around, 0.004));
        var take = 1.0;
        var inner = 0.0;
        if wheel {
            // The tread rolls on the ground; the sidewalls (their normals along the axle, x) take much less.
            take = mix(1.0, 0.3, smoothstep(0.4, 0.9, abs(ln.x))) * mix(0.3, 1.0, raised);
            inner = max(ln.x * select(-1.0, 1.0, (in.inst_flags & 32u) != 0u), 0.0);
        }
        let cover = grime_cover(in.grime_at, g.a, line, wheel, down, take);
        // A film over rubber and paint, not paint over them: the art's own pattern shows through, a thick cover the
        // least; darker wet.
        let film = select(0.9, 0.78, wheel) * cover;
        let muck = pow(g.rgb, vec3<f32>(2.2)) * (1.0 - 0.45 * wet) * mix(1.0, clamp(lum / max(around, 0.004), 0.6, 1.3), 0.5);
        rgb = mix(rgb * select(1.0, 1.0 - 0.35 * wet, wheel), muck, film);
#ifndef RT_AO
        let below = select(1.0 - smoothstep(line - 1.5, line + 1.0, in.grime_at.y), 0.0, wheel);
        grime_occlusion = mix(1.0, grime_shade(down, inner, below), 0.5 + 0.5 * film);
#endif
#ifdef GLOSS
        gloss = max(gloss * (1.0 - 0.85 * film), wet * mix(0.55, 0.3, film));
#endif
    }
    var shaded = ((in.flags >> 26u) & 1u) != 0u;
    var lit = ((in.flags >> 19u) & 1u) != 0u;
    var smooth_n = ((in.flags >> 20u) & 1u) != 0u;
#ifdef POOLS
    // In the weathers that light the lamps the classic ground is its lit twin, keeping its baked shade, which the sun,
    // the ambient light and the pools light (weather-scene.js `set`: `MeshLambertMaterial` with its vertex colours).
    if shaded && view.pools.y > 0.5 {
        shaded = false;
        lit = true;
        smooth_n = true;
    }
#endif
    // The classic look's unlit ground, as bright as the weather's light lets it (weather-scene.js `applyLight`).
    if shaded {
        rgb *= view.light.w;
    }
#ifdef BACKDROP
    // OMC: a backdrop the sun does not light, darkened and tinted at Dusk and Night (`view.backdrop`), where the lit
    // lamps leave the classic ground's brightness at 1 and the far scenery stood in daylight against the dark sky.
    if !lit {
        rgb *= view.backdrop.rgb;
    }
#endif
    if lit {
        var n = select(flat_n, normalize(in.normal), smooth_n);
        // Seen from its back (a two-sided sheet), a face is lit as its front. The smooth normal turns with the face
        // drawn, not with the eye (three.js normal_fragment_begin: `normal *= faceDirection`, gl_FrontFacing): along a
        // crest seen edge on the vertex normals lean away from the eye on faces that still face it, and turning them by
        // the eye lit those faces from below, a dark line along every hilltop. The faceted normal is the face's own
        // (`flatShading`), turned to the eye.
        if select(dot(n, view.eye.xyz - in.world) < 0.0, !front, smooth_n) {
            n = -n;
        }
#ifdef CP3
        // The normal map (`normalScale`: x by the scale, y by minus it, the art's green pointing down), and its alpha
        // masking the shine and the reflection (`shineMask`: `specularStrength`).
        var cp3_strength = 1.0;
        if ((in.ext.x >> 8u) & 1u) != 0u {
            let s = f32((in.ext.y >> 24u) & 127u) / 16.0;
            let m = cp3_nt.xyz * 2.0 - 1.0;
            n = cp3_perturb(cp3_q0, cp3_q1, cp3_st0, cp3_st1, n, vec3<f32>(m.x * s, -m.y * s, m.z), select(1.0, -1.0, front));
            cp3_strength = 1.0 - cp3_nt.a;
        }
#endif
        // Community Patch 4's foliage (track-scene.js `foliage`), in sixteenths in bits 27 to 31: lit from behind too.
        let foliage = f32((in.flags >> 27u) & 31u) / 16.0;
        // The sun's shadow, read only where the face takes the sun (a face turned from it takes none of its light,
        // unless it is foliage).
        var shadow = 1.0;
        // OMC's ray-traced ambient occlusion on the light with no direction (1 without it).
        var occlusion = 1.0;
#ifndef BACKDROP
        if (dot(n, view.sun.xyz) > 0.0 || foliage > 0.0) && (in.inst_flags & 2u) == 0u {
            shadow = sun_shadow(in.world, normalize(in.normal), in.depth);
        }
        if (in.inst_flags & 2u) == 0u {
            occlusion = ambient_occlusion(in.world, n, in.depth);
        }
        // OMC's wet and dirty trucks: what a truck's part keeps of the sky where it shades itself (1 elsewhere).
        occlusion *= grime_occlusion;
#endif
        let albedo = rgb;
#ifdef CP3
        // Lambert's light with the occlusion on the light with no direction (three.js `aoMap`: `indirectDiffuse`), and
        // Phong's highlight from the sun (`BRDF_BlinnPhong`, Schlick's term to white whatever the specular), the foliage's
        // cosine taken for both.
        let ao = select(1.0, cp3_ao, ((in.ext.x >> 17u) & 1u) != 0u);
        let cp3_nl = dot(n, view.sun.xyz);
        let irradiance = sun_light() * mix(max(cp3_nl, 0.0), abs(cp3_nl), foliage) * shadow;
        rgb = albedo * (ambient_light(n) * ao * occlusion + irradiance) / CP3_PI;
        let spec = (in.ext.x >> 18u) & 3u;
        if spec != 0u {
            // Black, Community Patch 3's shine (`CP3_SHINE`), three.js's default 0x111111 in linear light.
            let f0 = select(select(0.0, 0.6 / CP3_PI / 1.35, spec == 2u), 0.0056, spec == 3u);
            let v = normalize(view.eye.xyz - in.world);
            let h = normalize(view.sun.xyz + v);
            let dvh = clamp(dot(v, h), 0.0, 1.0);
            let fr = exp2((-5.55473 * dvh - 6.98316) * dvh);
            let shininess = f32((in.ext.x >> 20u) & 255u);
            let d = (0.5 * shininess + 1.0) * pow(clamp(dot(n, h), 0.0, 1.0), shininess) / CP3_PI;
            // OMC: no sun highlight where the weather hides the sun (`view.gloss_sun.w`, the glint's strength, 0).
            rgb += irradiance * ((f0 * (1.0 - fr) + fr) * 0.25 * d) * cp3_strength * step(1e-4, view.gloss_sun.w);
        }
#else
        rgb = lambert_foliage(albedo, n, shadow, foliage, occlusion);
#endif
#ifndef BACKDROP
        // OMC's ray-traced global illumination: the light bounced off what is near (none without it).
        if (in.inst_flags & 2u) == 0u {
            rgb += albedo * bounced_light(in.world, n, in.depth);
        }
#endif
#ifdef POOLS
        rgb += albedo * pools_light(in.world, n) / 3.14159265;
#endif
#ifdef GLOSS
        if gloss > 0.0 {
            // Community Patch 3's shine mask, where a normal map carries one (gloss.js `glossMask`: `specularStrength`).
            var gloss_mask = 1.0;
#ifdef CP3
            gloss_mask = cp3_strength;
#endif
            rgb += gloss_mask * shine(albedo, n, in.round, front, in.world, shadow, gloss);
        }
#endif
        // MRGL_MATERIAL's EMISSIVE (track-scene.js `modelMaterial`: white at `emissiveIntensity`), in fifteenths in bits
        // 12 to 15, added to the light the face takes.
        rgb += vec3<f32>(f32((in.flags >> 12u) & 15u) / 15.0);
#ifdef CP3
        // Community Patch 3's Fresnel (track-scene.js `fresnel`): a blended face opens toward opaque at a glancing angle,
        // and the reflection is weighted by it; then the sky mirrored (`envmap_fragment`, the Mix combine).
        let fk = f32((in.ext.y >> 16u) & 255u) / 32.0;
        var fres = 1.0;
        if fk > 0.0 {
            let fb = f32((in.ext.y >> 8u) & 255u) / 255.0;
            let ndv = clamp(dot(n, normalize(view.eye.xyz - in.world)), 0.0, 1.0);
            fres = clamp((fb + (1.0 - fb) * pow(1.0 - ndv, 5.0)) * fk, 0.0, 1.0);
            if (in.ext.y >> 31u) != 0u {
                c.a = clamp(in.color.a + (1.0 - in.color.a) * fres, 0.0, 1.0);
            }
        }
        let reflectivity = f32(in.ext.y & 255u) / 255.0;
        if reflectivity > 0.0 {
            let r = reflect(normalize(in.world - view.eye.xyz), n);
            let at = vec2<f32>(atan2(r.z, r.x) / (2.0 * CP3_PI) + 0.5, asin(clamp(r.y, -1.0, 1.0)) / CP3_PI + 0.5);
            // OMC's traced reflections mirror what stands in the way of the sky (the sky alone without them).
            let env = reflected_light(in.world, n, r, textureSampleLevel(cp3_sky, cp3_sky_sampler, at, 0, 0.0).rgb, in.depth);
            rgb = mix(rgb, env, cp3_strength * reflectivity * fres);
        }
#endif
    }
#ifdef START_LAMPS
    rgb += lamp_glow;
#endif
#ifndef BACKDROP
    // A 4x4 Evolution lens group's glow (renderer.rs `GLOW_INSTANCE`): light added to the picture, not tone mapped, and
    // dimmed by the fog's cover as the classic fog has it (atmosphere.js `classicFogDims`).
    if (in.inst_flags & 4u) != 0u {
        let f = clamp((in.depth - view.fog.x) / max(view.fog.y - view.fog.x, 1e-3), 0.0, 1.0) * view.fog.z;
        return vec4<f32>(rgb * (1.0 - f), c.a);
    }
#endif
    rgb = tone(rgb);
#ifdef BACKDROP
#ifdef VOLUMETRIC
    return vec4<f32>(fog_backdrop(rgb, in.world), c.a);
#else
    return vec4<f32>(rgb, c.a);
#endif
#else
#ifdef VOLUMETRIC
    // Faded into a drawn backdrop by distance (atmosphere.js `mtmFogDissolve`): what is seen through by its alpha, and
    // FADE_SOLID, an opaque material drawn blended (`fadesToBackdrop`), by the fog's cover alone.
#ifdef FADE_SOLID
    let cover = 1.0 - fog_dissolve(in.world);
#else
    let cover = c.a * (1.0 - fog_dissolve(in.world));
#endif
    return vec4<f32>(fog_volume(rgb, in.world, in.depth, in.clip.xy), cover);
#else
    return vec4<f32>(fog_mix(rgb, in.depth), c.a);
#endif
#endif
}
