// What the extension modes draw (OpenMTM2 src/render/extensions/): party-scene.js's boards and rails
// (`MeshLambertMaterial`) and Soccer's ball walls (faint glass, `MeshBasicMaterial`); combat-scene.js's debris shards,
// flying parts and loose wheels (Lambert), its smoke, flames and flashes (sprites of a soft round puff); it-marker.js's
// arrow (flat colour over everything, no fog, no curve). Time Attack's ghost is world.wgsl itself (extensions/gpu.rs).
#import omc::view::{view, fog_mix, view_depth, sun_shadow}
#import omc::light::{lambert, tone}
#ifdef VOLUMETRIC
#import omc::fog::fog_volume
#endif

fn fogged(rgb: vec3<f32>, world: vec3<f32>, clip: vec2<f32>) -> vec3<f32> {
#ifdef VOLUMETRIC
    return fog_volume(rgb, world, view_depth(world), clip);
#else
    return fog_mix(rgb, view_depth(world));
#endif
}

// ---- Lit meshes, one instance each: a matrix (scene feet) and a colour (linear, alpha the opacity) ----

struct LitOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) colour: vec4<f32>,
};

@vertex
fn vs_lit(
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) m0: vec4<f32>,
    @location(3) m1: vec4<f32>,
    @location(4) m2: vec4<f32>,
    @location(5) m3: vec4<f32>,
    @location(6) colour: vec4<f32>,
) -> LitOut {
    let m = mat4x4<f32>(m0, m1, m2, m3);
    var o: LitOut;
    let world = (m * vec4<f32>(pos, 1.0)).xyz;
    o.world = world;
    // Scaled boxes keep their faces' normals by the inverse transpose; the parts are scaled evenly.
    let n3 = mat3x3<f32>(m0.xyz, m1.xyz, m2.xyz);
    let s = vec3<f32>(dot(m0.xyz, m0.xyz), dot(m1.xyz, m1.xyz), dot(m2.xyz, m2.xyz));
    o.normal = n3 * (normal / max(s, vec3<f32>(1e-8)));
    o.colour = colour;
    o.clip = view.view_proj * vec4<f32>(world, 1.0);
    return o;
}

@fragment
fn fs_lit(i: LitOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    var n = normalize(i.normal + vec3<f32>(0.0, 1e-6, 0.0));
    // A shard is two-sided (`DoubleSide`): its back lit as its front.
    if !front {
        n = -n;
    }
    var shadow = 1.0;
    if dot(n, view.sun.xyz) > 0.0 {
        shadow = sun_shadow(i.world, n, view_depth(i.world));
    }
    let rgb = tone(lambert(i.colour.rgb, n, shadow));
    return vec4<f32>(fogged(rgb, i.world, i.clip.xy), i.colour.a);
}

// Soccer's ball walls: white at 8 percent, unlit, both sides, writing no depth.
@fragment
fn fs_glass(i: LitOut) -> @location(0) vec4<f32> {
    return vec4<f32>(fogged(tone(i.colour.rgb), i.world, i.clip.xy), i.colour.a);
}

// ---- Sprites: smoke, flames and flashes (three.js `Sprite`, a square facing the camera) ----

struct SpriteOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) corner: vec2<f32>,
    @location(2) colour: vec4<f32>,
};

@vertex
fn vs_sprite(@builtin(vertex_index) k: u32, @location(0) place: vec4<f32>, @location(1) colour: vec4<f32>) -> SpriteOut {
    var c = array<vec2<f32>, 6>(vec2<f32>(-0.5, -0.5), vec2<f32>(0.5, -0.5), vec2<f32>(0.5, 0.5), vec2<f32>(-0.5, -0.5), vec2<f32>(0.5, 0.5), vec2<f32>(-0.5, 0.5));
    let f = normalize(view.forward.xyz);
    var right = cross(f, vec3<f32>(0.0, 1.0, 0.0));
    right = select(vec3<f32>(1.0, 0.0, 0.0), normalize(right), length(right) > 1e-4);
    let up = cross(right, f);
    let world = place.xyz + (right * c[k].x + up * c[k].y) * place.w;
    var o: SpriteOut;
    o.world = world;
    o.corner = c[k] * 2.0;
    o.colour = colour;
    o.clip = view.view_proj * vec4<f32>(world, 1.0);
    return o;
}

// The puff (combat-scene.js `puffTexture`): a radial gradient from 2 px to 31 px of 64, white at the middle, half at
// the halfway stop, nothing at the edge.
fn puff(corner: vec2<f32>) -> f32 {
    let d = length(corner) * 32.0;
    let t = clamp((d - 2.0) / 29.0, 0.0, 1.0);
    return select(0.5 - (t - 0.5), 1.0 - t, t < 0.5);
}

@fragment
fn fs_sprite(i: SpriteOut) -> @location(0) vec4<f32> {
    let a = i.colour.a * puff(i.corner);
    if a <= 0.0 {
        discard;
    }
    return vec4<f32>(fogged(tone(i.colour.rgb), i.world, i.clip.xy), a);
}

// ---- The arrow over a truck: triangles already in the scene, over everything ----

struct MarkerOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) colour: vec4<f32>,
};

@vertex
fn vs_marker(@location(0) pos: vec3<f32>, @location(1) colour: vec4<f32>) -> MarkerOut {
    var o: MarkerOut;
    o.colour = colour;
    o.clip = view.view_proj * vec4<f32>(pos, 1.0);
    return o;
}

@fragment
fn fs_marker(i: MarkerOut) -> @location(0) vec4<f32> {
    return i.colour;
}
