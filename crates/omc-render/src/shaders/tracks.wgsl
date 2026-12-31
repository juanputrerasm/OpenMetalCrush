// The tires' ruts and the hollows a truck's body leaves in the snow, with "Rich particles" (OpenMTM2
// src/render/tire-tracks.js: `TRACK_FUNCTIONS`, `VERTEX_LIFT`, `VERTEX`, `ALBEDO`, `NORMAL`, `OUTPUT_GLSL`, `PLOUGH_GLSL`,
// `SCOUR_GLSL`, `SNOW_TONE_GLSL`, `PLOUGH_VERTEX`, `PLOUGH_FRAGMENT`, the `PATCH_*` chunks).
//
// A rut darkens what is there (earth, mud, rubber, snow the tire cuts through) or lays its own lit colour over it (ice
// scuffed pale, snow the tire ploughed). Deep snow is ploughed: a trench between two ridges, the ridges the ribbon's own
// shape, the trench seen through a lid on the snow's surface by following the eye's line down into the ploughed snow's
// map (`vs_plough`, `fs_plough`: every ploughing piece and every hollow drawn into it first), or beyond the map into the
// rut's own trench. Ploughed snow is lit as the ground lights the snow beside it (light.wgsl `lambert`, the sun's
// shadow, the lights on the ground, the curve) and seen through the same fog. Drawn in the world's pass after what is
// seen through, blended as "its colour, plus what is there times its alpha" (`OUTPUT`).
//
// The texture reads in branches take their gradients from the point's own place, as GLSL's implicit ones would; the
// map has no smaller copies and is read at its own level.
//
// TRACK_PBR, with PBR material layers on the ground (an OpenMetalCrush desktop addition with no OpenMTM2 counterpart,
// docs/PBR_MATERIALS.md "Ruts in soft ground", omc-rules pbr_ruts.rs): a rut in soft ground (dust, mud) is drawn into
// the soft ground's map about the eye (`vs_soft`, `fs_soft`), which the ground reads as ground pressed down; within it
// the rut's ribbon gives way to the ground, blended over the map's last `EDGE`, but for the tread's lugs, which it
// still draws at the picture's own size. Ploughed snow is lit as the ground's PBR path lights the snow beside it.
#import omc::view::{view, sun_shadow}
#import omc::light::{lambert, tone}
#ifdef POOLS
// The lights on the ground (light.wgsl): the headlights' pools, the start gantry's light.
#import omc::light::pools_light
#endif
#ifdef TRACK_PBR
#import omc::pbr::{PbrSurface, pbr_sun_light, pbr_indirect_light, pbr_sky_radiance}
#ifdef POOLS
#import omc::pbr::pbr_pools_light
#endif
#ifdef REALISTIC_SKY
#import omc::view::sky_round_uv
#else
#import omc::view::sky_turns
#endif
#endif
#ifdef VOLUMETRIC
#import omc::fog as fog
#import omc::atmosphere as atm
#endif

struct Tracks {
    // x: the ring's next place; y: how much of the snow is down (the ground's `uGfx.z`); z, w: between which distances
    // from the eye tracks fade out, feet (`uTrack`).
    ring: vec4<f32>,
    // x: 1 while the level's water is ice (`uTrackIce`); y: the ring's size; z: the pieces over which the oldest fade;
    // w: how full the puddles are (the ground's `uGfx.y`).
    more: vec4<f32>,
    // The ploughed snow's map (`uPloughAt`): its corner (scene x, z), 1 while it is drawn, 1 over its width (feet).
    plough: vec4<f32>,
    // The hollows' ring (`uScour`): x its next place, y its size, z the hollows over which the oldest fill in.
    scour: vec4<f32>,
    // The ground where a hollow goes down to it (`uScourGround`), linear.
    scour_ground: vec4<f32>,
#ifdef TRACK_PBR
    // The soft ground's map (tire_tracks.rs `SoftMap`): its corner (scene x, z), 1 while it is drawn, 1 over its width
    // (feet).
    soft: vec4<f32>,
    // The sky's colour over its top, linear (the ground's `sky_cap`), for the light the snow reflects.
    sky_cap: vec4<f32>,
#endif
};

@group(1) @binding(0) var<uniform> tracks: Tracks;
// The tread (`uTrackTread`): 1 where a lug presses.
@group(1) @binding(1) var tread: texture_2d<f32>;
@group(1) @binding(2) var tread_sampler: sampler;
// The snow's grain (`uTrackGrain`: noise-textures.js `detailNoise`) and the ground's cloud noise (`uGfxNoise`), which
// the snow's line reads as the ground does, repeating.
@group(1) @binding(3) var grain_noise: texture_2d<f32>;
@group(1) @binding(4) var cloud_noise: texture_2d<f32>;
@group(1) @binding(5) var noise_sampler: sampler;
// The ploughed snow's map (`uPlough`): r the highest ridge, g 4 ft less the deepest cut, b how much a body has scoured
// the snow (0 to 1), a how it is scored. Clamped at its edges.
@group(1) @binding(6) var plough_map: texture_2d<f32>;
@group(1) @binding(7) var plough_sampler: sampler;
#ifdef TRACK_POOLS
// Where water stands, as the ground draws it (render/ground-surface.js `POOL_GLSL`): its puddle map.
@group(1) @binding(8) var puddles: texture_2d<f32>;
#endif
#ifdef TRACK_PBR
// The sky the ground's PBR light reflects (ground.wgsl `sky_art`), and its sampler.
@group(1) @binding(9) var sky_art: texture_2d_array<f32>;
@group(1) @binding(10) var sky_sampler: sampler;
#endif

// A track lies this far over the ground, feet, so the ground does not cut it (`LIFT_FT`).
const LIFT_FT: f32 = 0.06;
// Each piece of track is twelve points: six across it at either end (`EACH`); each hollow's patch sixteen.
const EACH: u32 = 12u;
const PATCH_EACH: u32 = 16u;
// How hard a tire pressed and how deep the snow settles, in whole numbers of this many to the unit (`MARK_SCALE`).
const MARK_SCALE: f32 = 10000.0;
// A piece's flags (tire_tracks.rs): it lies on the ice over the water (`aTrackMark`'s 1); on no ground the ground
// draws, a bridge's deck or terrain left undrawn (OMC only).
const ON_ICE: u32 = 1u;
const OFF_GROUND: u32 = 2u;

// The numbers below are omc-rules' (tire_tracks.rs checks them): `RUT`, `TRACK_WIDTH_FT`, `TREAD_REPEAT_FT`
// (particles.rs).
const EARTH_0: f32 = 0.2;
const EARTH_1: f32 = 0.42;
const MUD_0: f32 = 0.3;
const MUD_1: f32 = 0.5;
const WALL: f32 = 0.1;
const RUBBER: f32 = 0.5;
const THIN_SNOW_0: f32 = 0.12;
const THIN_SNOW_1: f32 = 0.34;
const UNDER_WATER_0: f32 = 0.6;
const UNDER_WATER_1: f32 = 0.97;
const UNDER_WATER_FT: f32 = 0.08;
const TRACK_WIDTH_FT: f32 = 2.7;
const TREAD_REPEAT_FT: f32 = 4.0;
// `PLOUGH` (particles.rs).
const PACKED_FT: f32 = 0.06;
const PACKED: f32 = 0.12;
const BERM: f32 = 0.7;
const BERM_FT: f32 = 0.9;
const WALL_LEAN: f32 = 0.35;
const LIP_FT: f32 = 0.2;
// `PLOUGH_MAP` (particles.rs).
const TEXEL_FT: f32 = 0.25;
const CLUMPS_0: f32 = 0.65;
const CLUMPS_1: f32 = 1.35;
const RIM_FT: f32 = 0.1;
const RAGGED_FT: f32 = 0.3;
const SHOULDER_FT: f32 = 0.4;
const STEPS: i32 = 14;
const REFINE: i32 = 5;
const REACH_FT: f32 = 10.0;
const EDGE: f32 = 0.06;
const WALL_LIT: f32 = 0.7;
// `CREST_FT`, `LID_FT`, `FOOT_FT`, `RIM_MOST`, `LID_RAISE` (ploughed_snow.rs).
const CREST_FT: f32 = 1.25;
const LID_FT: f32 = 1.05;
const FOOT_FT: f32 = 2.25;
const RIM_MOST: f32 = 3.84;
const LID_RAISE: f32 = 1.4;
// `SCOUR` (snow_scour.rs).
const SCOUR_ROUND_FT: f32 = 1.5;
const SCOUR_FLOOR_FT: f32 = 0.04;
const SCOUR_RIM: f32 = 0.45;
const SCOUR_RIM_FT: f32 = 1.8;
const SCOUR_PILE: f32 = 1.4;
// `SNOW_LINE` (snow_cover.rs), as the ground reads it (ground.wgsl `snow_shown`).
const SHOWS_FROM_FT: f32 = 0.05;
const SHOWS_TO_FT: f32 = 0.36;
const WANDER_FT: f32 = 210.0;
const FRAY_FT: f32 = 6.0;
const FRAY_DEPTH_FT: f32 = 0.14;
const SOFT_DEPTH_FT: f32 = 0.2;
const CREEPS_UNTIL: f32 = 0.1;
#ifdef TRACK_PBR
// `SOFT_RUT`, `PRESS_MOST`, `SOFT_MAP`, `SNOW_PBR` (pbr_ruts.rs).
const SOFT_DUST_FT: f32 = 0.05;
const SOFT_MUD_FT: f32 = 0.25;
const SOFT_DUST_BERM: f32 = 0.25;
const SOFT_MUD_BERM: f32 = 0.4;
const SOFT_SHOULDER: f32 = 0.15;
const SOFT_BERM_REACH: f32 = 0.25;
const SOFT_BERM_PEAK: f32 = 0.3;
const PRESS_MOST: f32 = 1.5;
const SOFT_CUT_FT: f32 = 0.6;
const SOFT_BERM_FT: f32 = 0.25;
const SNOW_ROUGHNESS: f32 = 0.7;
const SNOW_CLEARCOAT: f32 = 0.16;
const SNOW_CLEARCOAT_ROUGHNESS: f32 = 0.12;
const SNOW_F0: f32 = 0.043264;
#endif

// The derivatives across the picture of the point's place on the ground (scene x, z), set first in each fragment stage
// for the reads in its branches.
var<private> gdx: vec2<f32>;
var<private> gdy: vec2<f32>;

fn sq(x: f32) -> f32 {
    return x * x;
}

// GLSL's smoothstep, as it is used with its edges either way round.
fn hermite(a: f32, b: f32, x: f32) -> f32 {
    let t = clamp((x - a) / (b - a), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

// The snow's grain at scene (x, z) `p`, `scale` feet a repeat and `o` along: read as the point's place changes across
// the picture.
fn grain(p: vec2<f32>, scale: f32, o: f32) -> vec4<f32> {
    return textureSampleGrad(grain_noise, noise_sampler, p / scale + o, gdx / scale, gdy / scale);
}

// How whole the piece point `index` is of is, 0 to 1, `each` points a piece, in a ring of `size` whose next place is
// `head`: whole until the ring comes near it, and nothing by the time its place is taken (game/tire-effects.js
// `trackShown`, `mtmTrackLife`, `mtmScourLife`).
fn life_of(index: u32, each: u32, head: f32, size: f32, fade: f32) -> f32 {
    let pool = u32(size);
    let behind = (u32(head + 0.5) + pool - 1u - index / each) % pool;
    return clamp((f32(pool - 1u) - f32(behind)) / fade, 0.0, 1.0);
}

// The mark as laid: what on (`TRACK_KINDS`), how hard the tire pressed, how deep the snow settles here (`mtmTrackLaid`).
fn laid_of(mark: vec4<u32>) -> vec3<f32> {
    return vec3<f32>(f32(mark.x), f32(mark.y) / MARK_SCALE, f32(mark.z) / MARK_SCALE);
}

// The trench a tire leaves in the snow here (game/particles.js `snowTrench`, `mtmTrackTrench`): x its floor over the bare
// ground, y the ridges' height over the snow, z how far its floor lies under their tops. As the track fades (`life`) the
// snow fills it in: the ridges settle and the floor rises to the snow's surface.
fn trench_of(laid: vec3<f32>, life: f32) -> vec3<f32> {
    let snow_kind = 1.0 - step(0.5, abs(laid.x - 1.0));
    let settled = life * snow_kind;
    let snow = laid.z * tracks.ring.y;
    let floor_ft = min(snow, PACKED_FT + PACKED * snow);
    let berm = BERM * (snow - floor_ft) * clamp(laid.y, 0.0, 1.0) * settled;
    return vec3<f32>(floor_ft, berm, snow + berm - mix(snow, floor_ft, settled));
}

// How deep a hollow that went `went` feet in is now, where the snow is `snow` deep now: no deeper than the snow that is
// down, less what the body packed, and filling in as it fades (`mtmScourDepth`).
fn scour_depth(went: f32, snow: f32, life: f32) -> f32 {
    return min(went, max(snow - SCOUR_FLOOR_FT, 0.0)) * life;
}

// Where a point at scene (x, z) `xz` falls on the ploughed snow's map, -1 to 1 across it, as drawn into it (wgpu's
// pictures run down from their top row).
fn plough_clip(xz: vec2<f32>) -> vec4<f32> {
    let at = (xz - tracks.plough.xy) * tracks.plough.w * 2.0 - 1.0;
    return vec4<f32>(at.x, -at.y, 0.0, 1.0);
}

// The map at scene (x, z).
fn plough_read(xz: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(plough_map, plough_sampler, (xz - tracks.plough.xy) * tracks.plough.w, 0.0);
}

// How high the snow stands at scene (x, z) over the snow that lay there, feet, as the ruts and the hollows have left it:
// the highest ridge, cut down by the deepest cut (`trackPloughed`).
fn ploughed(xz: vec2<f32>) -> f32 {
    let f = plough_read(xz);
    return min(f.r, 4.0 - f.g);
}

// How much anything has touched the snow at scene (x, z), 0 to 1: none where the map holds nothing (`trackTouched`).
fn touched(xz: vec2<f32>) -> f32 {
    let f = plough_read(xz);
    return clamp(max(max(f.r, f.g * 0.1), f.b) / 0.02, 0.0, 1.0);
}

// How much of a point at scene (x, z) is drawn through the map: none off it or while it is not drawn, and less over the
// last `EDGE` of the way to its edge, where each rut is drawn by itself as well.
fn mapped_at(xz: vec2<f32>) -> f32 {
    let uv = (xz - tracks.plough.xy) * tracks.plough.w;
    let edge = min(uv, 1.0 - uv);
    return tracks.plough.z * smoothstep(0.01, EDGE, min(edge.x, edge.y));
}

#ifdef TRACK_PBR
// How much of a soft rut at scene (x, z) the ground draws from the soft ground's map (ground.wgsl `rut_read`, which
// reckons it the same way): none off it or while it is not drawn, less over the last `EDGE` of the way to its edge.
fn soft_mapped_at(xz: vec2<f32>) -> f32 {
    let uv = (xz - tracks.soft.xy) * tracks.soft.w;
    let edge = min(uv, 1.0 - uv);
    return tracks.soft.z * smoothstep(0.01, EDGE, min(edge.x, edge.y));
}

// Where a point at scene (x, z) `xz` falls on the soft ground's map, -1 to 1 across it, as `plough_clip`.
fn soft_clip(xz: vec2<f32>) -> vec4<f32> {
    let at = (xz - tracks.soft.xy) * tracks.soft.w * 2.0 - 1.0;
    return vec4<f32>(at.x, -at.y, 0.0, 1.0);
}

// The light the snow reflects along `way` from a surface `roughness` rough, as the ground has it (ground.wgsl
// `ground_pbr_env`): the sky's picture blurred by the roughness, and the ground's light below the horizon.
fn snow_env(way: vec3<f32>, roughness: f32) -> vec3<f32> {
    let mip = clamp(roughness * 5.0, 0.0, 5.0);
#ifdef REALISTIC_SKY
    let sky_c = textureSampleLevel(sky_art, sky_sampler, sky_round_uv(way, mip), 0, mip).rgb;
#else
    let elevation = max(asin(clamp(way.y, 0.0, 1.0)), 0.06);
    let around = atan2(way.x, -way.z) / 6.2831853;
    let uv = vec2<f32>(around * sky_turns(textureDimensions(sky_art)), (254.0 - 252.0 * clamp(elevation / 1.1780972, 0.0, 1.0)) / 256.0);
    let sky_c = mix(textureSampleLevel(sky_art, sky_sampler, uv, 0, mip).rgb, tracks.sky_cap.rgb, smoothstep(1.0, 1.178, elevation));
#endif
    let sky_mean = textureSampleLevel(sky_art, sky_sampler, vec2<f32>(0.5), 0, f32(textureNumLevels(sky_art) - 1u)).rgb;
    let ground_c = mix(view.ground_light.rgb, view.gloss_ground.rgb, 0.5) * 0.45;
    return mix(ground_c, pbr_sky_radiance(sky_c, sky_mean), smoothstep(-0.2, 0.08, way.y)) * view.pbr.z;
}
#endif

// How far along the eye's line `ray`, through a lid at `world` standing `over` feet over snow `snow` deep, it meets the
// snow, as the map has it: in steps, then halving the last step (`trackMarch`). The snow lay level under the lid, so how
// high the line is over it is how far it has come down.
fn march(world: vec3<f32>, ray: vec3<f32>, over: f32, snow: f32) -> f32 {
    let down = max(-ray.y, 0.03);
    let reach = min((over + snow + 0.05) / down, REACH_FT);
    var near = 0.0;
    var far = 0.0;
    if ploughed(world.xz) < over {
        far = reach;
        for (var k = 1; k <= STEPS; k++) {
            let s = reach * f32(k) / f32(STEPS);
            if over - down * s <= ploughed(world.xz + ray.xz * s) {
                far = s;
                break;
            }
            near = s;
        }
        for (var k = 0; k < REFINE; k++) {
            let s = 0.5 * (near + far);
            if over - down * s <= ploughed(world.xz + ray.xz * s) {
                far = s;
            } else {
                near = s;
            }
        }
    }
    return far;
}

// The snow's lie at scene (x, z), from the map's slope (`trackPloughNormal`: the map is laid in the scene's own x, z).
fn plough_normal(at: vec2<f32>) -> vec3<f32> {
    let e = TEXEL_FT * 1.5;
    return normalize(vec3<f32>(ploughed(at - vec2<f32>(e, 0.0)) - ploughed(at + vec2<f32>(e, 0.0)), 2.0 * e,
        ploughed(at - vec2<f32>(0.0, e)) - ploughed(at + vec2<f32>(0.0, e))));
}

// `SCOUR_GLSL`: a hollow a truck's body leaves in the snow (game/snow-scour.js). How far a point `at` feet from a
// hollow's middle (along it, across it) lies outside its edge, feet (less than nothing inside): a rectangle `extent`
// feet in half, its corners rounded, its edge ragged by the snow at scene `xz`, in and out over a few inches and over
// many feet (less so for a small hollow, which would be lost in it) (`scourEdge`).
fn scour_edge(at: vec2<f32>, extent: vec2<f32>, xz: vec2<f32>) -> f32 {
    let round_ = min(min(extent.x, extent.y), SCOUR_ROUND_FT);
    let q = abs(at) - extent + round_;
    let s = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - round_;
    let ragged = (grain(xz, 2.6, 0.0).a - 0.5) * 0.8 + (grain(xz, 8.3, 0.0).g - 0.5) * 1.1 + (grain(xz, 23.0, 0.53).r - 0.5) * 1.3;
    return s + ragged * clamp(extent.y / 2.5, 0.35, 1.0);
}

// The snow's surface in and about a hollow `depth` feet deep, against the snow that lay, feet, at `s` from its edge,
// `ahead` how far ahead of a sliding body the point lies (0 to 1): x the surface, y the rim alone, z the cut alone
// (rising steeply outside the edge, so that the rim is what is there). The floor is lumpy, with clumps of broken crust
// standing in it; the rim is clumps, piled higher ahead (`scourSurface`).
fn scour_surface(s: f32, depth: f32, xz: vec2<f32>, ahead: f32) -> vec3<f32> {
    let wall = clamp(depth * 1.6, 0.3, 1.0);
    let lumps = 0.75 + 0.5 * grain(xz, 3.3, 0.0).r;
    let crust = smoothstep(0.68, 0.75, grain(xz, 4.3, 0.17).b) * smoothstep(0.3, 0.6, grain(xz, 3.7, 0.0).g);
    let top_grain = grain(xz, 1.4, 0.0).b;
    var cut = s * 4.0;
    if s < 0.0 {
        cut = (-depth * lumps + crust * min(depth * 0.4, 0.15)) * smoothstep(0.0, wall, -s);
    }
    let top = depth * SCOUR_RIM * (0.4 + 1.2 * top_grain) * (1.0 + SCOUR_PILE * ahead);
    let rim = top * exp(-sq((s - 0.35 * SCOUR_RIM_FT) / (0.4 * SCOUR_RIM_FT)));
    return vec3<f32>(min(rim, cut), rim, cut);
}

// How far ahead of a body that slid the way `way` (along the hollow and across it) a point `at` from its middle lies, 0
// to 1 (`scourAhead`).
fn scour_ahead(at: vec2<f32>, way: vec2<f32>) -> f32 {
    if dot(way, way) < 0.25 || dot(at, at) < 1e-8 {
        return 0.0;
    }
    return smoothstep(0.2, 0.9, dot(normalize(at), normalize(way)));
}

// How much of the hollow a point `s` from its edge is: its floor and its wall, 0 to 1 (`scourIn`).
fn scour_in(s: f32) -> f32 {
    return hermite(0.25, -0.2, s);
}

// How deeply scored the snow is at scene `xz` by a body that went the way `drag` (scene x, z; none where it went straight
// in): lines along the way it went, fine and coarse (`scourStreak`).
fn scour_streak(xz: vec2<f32>, drag: vec2<f32>) -> f32 {
    if dot(drag, drag) < 0.25 {
        return 0.0;
    }
    let way = normalize(drag);
    let perp = vec2<f32>(-way.y, way.x);
    let across = dot(xz, perp);
    let along = dot(xz, way);
    let dx = vec2<f32>(dot(gdx, perp), dot(gdx, way));
    let dy = vec2<f32>(dot(gdy, perp), dot(gdy, way));
    let fine = textureSampleGrad(grain_noise, noise_sampler, vec2<f32>(across / 0.8, along / 70.0), dx / vec2<f32>(0.8, 70.0), dy / vec2<f32>(0.8, 70.0)).r;
    let coarse = textureSampleGrad(grain_noise, noise_sampler, vec2<f32>(across / 2.3 + 0.37, along / 110.0), dx / vec2<f32>(2.3, 110.0), dy / vec2<f32>(2.3, 110.0)).g;
    return max(smoothstep(0.55, 0.85, fine), 0.6 * smoothstep(0.6, 0.9, coarse));
}

// The colour of the snow in a hollow at scene `xz`, scored `streak`, `h` feet under the snow's surface where the snow is
// `snow` thick (`scourTone`): pressed smooth, a shade greyer and bluer than fresh snow, unevenly, and scored faintly the
// way the body went; where the body went down to the ground, the ground shows through here and there, smeared with snow
// and drawn out along the scoring; clumps of the crust it broke left lying in it.
fn scour_tone(streak: f32, h: f32, snow: f32, xz: vec2<f32>) -> vec3<f32> {
    let fine = grain(xz, 3.7, 0.0);
    let broad = grain(xz, 13.0, 0.31);
    var pressed = vec3<f32>(0.74, 0.8, 0.89) * (0.92 + 0.08 * broad.r + 0.05 * fine.r) * (1.0 - 0.1 * streak);
    let bare = smoothstep(0.75, 0.95, -h / max(snow, 0.05)) * smoothstep(0.52, 0.7, broad.a * 0.5 + streak * 0.35 + fine.a * 0.15);
    pressed = mix(pressed, mix(tracks.scour_ground.rgb, pressed, 0.5), bare);
    let clump = smoothstep(0.68, 0.75, grain(xz, 4.3, 0.17).b) * smoothstep(0.3, 0.6, fine.g);
    return mix(pressed, vec3<f32>(0.9, 0.93, 0.97), clump * 0.6);
}

// `SNOW_TONE_GLSL`: the colour of ploughed snow, the same whichever way it is found (through the map, or a rut by itself
// beyond it): met `below` feet under the snow's surface or `above` it, on the trench's packed floor (`floored`, 0 to 1)
// or its wall, with the tread pressed `lug` deep there and the snow's grain `g`. The floor is packed snow in its own shade
// with the tread pressed in it; the walls are pressed rough; what stands over the snow is fresh, in clumps. The further
// down, the less of the sky is seen.
fn fresh_snow(g: f32) -> vec3<f32> {
    return vec3<f32>(0.93, 0.95, 0.99) * (0.86 + 0.16 * g);
}
fn snow_tone(below: f32, above: f32, floored: f32, lug: f32, g: f32) -> vec3<f32> {
    var t = mix(vec3<f32>(0.8, 0.86, 0.95) * (0.85 + 0.2 * g), mix(vec3<f32>(0.66, 0.73, 0.85), vec3<f32>(0.5, 0.58, 0.74), lug * (0.45 + 0.4 * g)), floored);
    t = mix(t, fresh_snow(g), smoothstep(0.0, 0.06, above));
    return t * (1.0 - 0.3 * smoothstep(0.0, 1.2, below));
}

#ifdef TRACK_SNOW_LINE
// The ground's cloud noise at game (x, z) `at`, `scale` feet a repeat.
fn cloud(at: vec2<f32>, scale: f32) -> vec4<f32> {
    return textureSampleGrad(cloud_noise, noise_sampler, at / scale, vec2<f32>(gdx.x, -gdx.y) / scale, vec2<f32>(gdy.x, -gdy.y) / scale);
}

// How much of the ground at game (x, z) `at` the snow covers (x), and how far over the depth it must have to show its
// settled depth is (y), by the ground's own reckoning (render/ground-surface.js `gfxSnowShown`, ground.wgsl
// `snow_shown`): `deep` how deep it lies there now, `grain_` and `patch_` the cloud noise at 41 and 430 ft.
fn snow_shown(at: vec2<f32>, deep: f32, grain_: vec4<f32>, patch_: vec4<f32>) -> vec2<f32> {
    let need = mix(SHOWS_FROM_FT, SHOWS_TO_FT, smoothstep(0.3, 0.7, cloud(at, WANDER_FT).r * 0.55 + patch_.g * 0.2 + grain_.b * 0.25));
    let fray = cloud(at, FRAY_FT).b;
    let over = deep / max(tracks.ring.y, CREEPS_UNTIL) - need + (fray - 0.5) * FRAY_DEPTH_FT;
    let thin = smoothstep(-SOFT_DEPTH_FT, SOFT_DEPTH_FT * 0.4, over);
    let speck = smoothstep(0.3, 0.7, grain_.a * 0.6 + fray * 0.4 + (thin - 0.5) * 1.1);
    return vec2<f32>(thin * mix(speck, 1.0, thin * thin), over);
}
#endif

#ifdef TRACK_POOLS
// The puddle map read through a cubic kernel (ground.wgsl `puddle_depth`, ground-surface.js `gfxPuddleDepth`).
fn puddle_depth(uv: vec2<f32>) -> f32 {
    let side = f32(textureDimensions(puddles).x);
    let st = uv * side - 0.5;
    let f = fract(st);
    let cell = floor(st);
    let w0 = (1.0 - f) * (1.0 - f) * (1.0 - f) / 6.0;
    let w3 = f * f * f / 6.0;
    let w1 = (3.0 * f * f * f - 6.0 * f * f + 4.0) / 6.0;
    let w2 = 1.0 - w0 - w1 - w3;
    let g0 = w0 + w1;
    let g1 = w2 + w3;
    let a = (cell + w1 / g0 - 0.5) / side;
    let b = (cell + w3 / g1 + 1.5) / side;
    return g0.y * (g0.x * textureSampleLevel(puddles, noise_sampler, a, 0.0).r + g1.x * textureSampleLevel(puddles, noise_sampler, vec2<f32>(b.x, a.y), 0.0).r)
        + g1.y * (g0.x * textureSampleLevel(puddles, noise_sampler, vec2<f32>(a.x, b.y), 0.0).r + g1.x * textureSampleLevel(puddles, noise_sampler, b, 0.0).r);
}

// The water standing at game (x, z) `at` now, at rest (ground-surface.js `gfxPoolAt`, ground.wgsl `pool_rest` and
// `pool_lifted`): how much of the point a puddle covers, and how deep it is (feet).
fn pool_at(at: vec2<f32>) -> vec2<f32> {
    let filled = tracks.more.w;
    if filled <= 0.0 {
        return vec2<f32>(0.0);
    }
    let adx = vec2<f32>(gdx.x, -gdx.y);
    let ady = vec2<f32>(gdy.x, -gdy.y);
    let line = 0.50196 + (1.0 - filled) * 0.19922 + (textureSampleGrad(cloud_noise, noise_sampler, at / 41.0, adx / 41.0, ady / 41.0).b - 0.5) * 0.03
        + (textureSampleGrad(cloud_noise, noise_sampler, at / 9.0, adx / 9.0, ady / 9.0).a - 0.5) * 0.02 - 0.012;
    let depth = puddle_depth(at / 8192.0);
    return vec2<f32>(smoothstep(line - 0.003, line + 0.01, depth), max(depth - line, 0.0) * 0.50197);
}
#endif

// `OUTPUT_GLSL`: the fog between the eye and the point, worked out once (`trackFog`) for the two that lay it on, the
// rut's own colour (`lay_fog`) and what is given back of what is there (`fog_light`): x, y, z its light as it is added
// to the picture (in the picture's encoding where the volume mixes it there), w how much it hides.
fn track_fog(world: vec3<f32>, depth: f32, frag: vec2<f32>) -> vec4<f32> {
#ifdef VOLUMETRIC
    if atm::on() {
        let off = world - view.eye.xyz;
        let dist = length(off);
        let dir = off / max(dist, 1e-4);
        return atm::over_from(view.eye.xyz, dir, dist, fog::along(dir, dist, atm::jitter(frag)));
    }
#endif
    let f = clamp((depth - view.fog.x) / max(view.fog.y - view.fog.x, 1e-3), 0.0, 1.0) * view.fog.z;
    return vec4<f32>(view.fog_color.rgb * f, f);
}

// A colour of light `c` seen through the fog `f` (fog.wgsl `fog_volume`, view.wgsl `fog_mix`).
fn lay_fog(c: vec3<f32>, f: vec4<f32>) -> vec3<f32> {
#ifdef VOLUMETRIC
    if atm::on() {
        return atm::from_screen(atm::to_screen(c) * (1.0 - f.a) + f.rgb);
    }
#endif
    return c * (1.0 - f.a) + f.rgb;
}

// The fog's own light in front of a point, linear.
fn fog_light(f: vec4<f32>) -> vec3<f32> {
#ifdef VOLUMETRIC
    if atm::on() {
        return atm::from_screen(f.rgb);
    }
#endif
    return f.rgb;
}

// What is given to the picture (`trackOutput`): `lit` the rut's own lit colour over `cover` of the point, and what is
// there darkened by `dark`. What is there is the ground seen through the fog, and the fog itself: only the ground's share
// may be darkened, or a rut would stand out of the fog as a dark line, so the fog's own share is given back.
fn track_output(lit: vec3<f32>, cover: f32, dark: f32, f: vec4<f32>) -> vec4<f32> {
    let keep = 1.0 - dark;
    return vec4<f32>(lay_fog(lit, f) * cover + (1.0 - cover) * (1.0 - keep) * fog_light(f), (1.0 - cover) * keep);
}

// A lit colour `c` facing `n` at `world` (geometric normal `geo`, view depth `depth`) as the ground lights the snow:
// the sun let through by the hills' shadows, the sky's and the ground's light, the lights on the ground, the curve.
// With PBR material layers, as the ground's PBR path lights the snow that covers it (ground.wgsl: the snow's
// roughness, metal and clear coat, `SNOW_PBR`), its light reflected as the ground reflects it.
fn lit_as_ground(c: vec3<f32>, n: vec3<f32>, geo: vec3<f32>, world: vec3<f32>, depth: f32) -> vec3<f32> {
    var shadow = 1.0;
    if dot(n, view.sun.xyz) > 0.0 {
        shadow = sun_shadow(world, geo, depth);
    }
#ifdef TRACK_PBR
    let v = normalize(view.eye.xyz - world);
    let s = PbrSurface(c, n, SNOW_ROUGHNESS, 0.0, SNOW_CLEARCOAT, SNOW_CLEARCOAT_ROUGHNESS, 1.0, SNOW_F0, 0.0, n);
    let back = reflect(-v, n);
    var rgb = pbr_sun_light(s, v, shadow) + pbr_indirect_light(s, v, snow_env(back, SNOW_ROUGHNESS), snow_env(back, SNOW_CLEARCOAT_ROUGHNESS));
#ifdef POOLS
    rgb += pbr_pools_light(s, world, v, geo);
#endif
#else
    var rgb = lambert(c, n, shadow);
#ifdef POOLS
    rgb += c * pools_light(world, n, geo) / 3.14159265;
#endif
#endif
    return tone(rgb);
}

struct RutIn {
    @builtin(vertex_index) index: u32,
    // Where the bare ground is under the point (scene feet).
    @location(0) pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    // The ground's lie under the piece; w which of the track's parts the point is of: a ridge's foot (1, the left's -1),
    // its crest (a half), the rut (0).
    @location(2) lie: vec4<f32>,
    // The way across the track, in the scene's x and z.
    @location(3) across: vec2<f32>,
    // What it was laid on, how hard the tire pressed and how deep the snow settles (both in `MARK_SCALE`ths), and its
    // flags: `ON_ICE` where the piece lies on the ice over the water (`aTrackMark`), `OFF_GROUND` off the drawn ground.
    @location(4) mark: vec4<u32>,
};

struct RutOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    // What it was laid on, how hard the tire pressed, how deep the snow settles, how whole it is shown (`vTrackMark`).
    @location(1) mark: vec4<f32>,
    @location(2) normal: vec3<f32>,
    @location(3) depth: f32,
    @location(4) world: vec3<f32>,
    @location(5) across: vec2<f32>,
    // How far the trench's floor lies under the snow's surface (`vTrackDeep`); how high this point of the ribbon stands
    // over the snow and how deep the snow is now (`vTrackOver`); how high the ridges stand (`vTrackRidge`).
    @location(6) deep: vec4<f32>,
#ifdef TRACK_PBR
    // 1 for a rut the soft ground's map holds: in dust or mud, on the drawn ground.
    @location(7) @interpolate(flat) soft: f32,
#endif
};

// `VERTEX_LIFT`, `VERTEX`: the snow that is down lifts a track as it lifts the ground. A rut in deep snow lies on the
// snow's surface, the lid over its trench, and nothing of it stands over the snow but its ridges, which are the ribbon's
// own shape: their feet and the lid's edges on the snow, their crests raised by the ridge's height.
@vertex
fn vs_main(v: RutIn) -> RutOut {
    let laid = laid_of(v.mark);
    let life = life_of(v.index, EACH, tracks.ring.x, tracks.more.y, tracks.more.z);
    let trench = trench_of(laid, life);
    let snow = laid.z * tracks.ring.y;
    let part = abs(v.lie.w);
    var raise = 0.0;
    if part > 0.25 && part < 0.75 {
        raise = trench.y;
    }
    let world = v.pos + vec3<f32>(0.0, snow + LIFT_FT + raise, 0.0);
    let dist = length(world - view.eye.xyz);
    // Whole until the ring comes round near it, and then fades; far off it is not drawn. One on the ice goes with the ice
    // when it thaws.
    let shown = life * (1.0 - smoothstep(tracks.ring.z, tracks.ring.w, dist)) * (1.0 - f32(v.mark.w & ON_ICE) * (1.0 - tracks.more.x));
    var o: RutOut;
    o.uv = v.uv;
    o.mark = vec4<f32>(laid, shown);
    o.normal = v.lie.xyz;
    o.depth = dot(world - view.eye.xyz, view.forward.xyz);
    o.world = world;
    o.across = v.across;
    o.deep = vec4<f32>(trench.z - trench.y, LIFT_FT + raise, snow, trench.y);
#ifdef TRACK_PBR
    o.soft = select(0.0, 1.0, (v.mark.x == 0u || v.mark.x == 2u) && (v.mark.w & OFF_GROUND) == 0u);
#endif
    o.clip = view.view_proj * vec4<f32>(world, 1.0);
    if shown <= 0.0 {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    }
    return o;
}

// `ALBEDO`, `NORMAL`, `OUTPUT`: a rut does two things to the picture: it darkens what is there (`dark`, 0 to 1), and it
// lays its own lit colour over it (`own`, over `cover` of it).
@fragment
fn fs_main(i: RutOut) -> @location(0) vec4<f32> {
    gdx = dpdx(i.world.xz);
    gdy = dpdy(i.world.xz);
    let uvdx = dpdx(i.uv);
    let uvdy = dpdy(i.uv);
#ifdef TRACK_PBR
    // A rut in soft ground within the soft ground's map is the ground's own there: the ribbon gives way to it, but for
    // its lugs.
    var given = 0.0;
    if i.soft > 0.5 {
        given = soft_mapped_at(i.world.xz);
    }
#endif
    let fogged = track_fog(i.world, i.depth, i.clip.xy);
    let u = i.uv.x;
    // The floor of the rut, and where its walls stand: toward the middle from either side.
    let floor_in = smoothstep(0.02, 0.2, u) * hermite(0.98, 0.8, u);
    let left = exp(-sq((u - 0.12) / 0.08));
    let right = exp(-sq((u - 0.88) / 0.08));
    let lug = textureSampleGrad(tread, tread_sampler, i.uv, uvdx, uvdy).r;
    let kind = i.mark.x;
    let press = i.mark.y * i.mark.w;
    var own = vec3<f32>(1.0);
    var face = vec3<f32>(0.0, 1.0, 0.0);
    var cover = 0.0;
    var dark = 0.0;
    // How what the eye meets takes the light: as the ground lies (0), as it faces (1), or the ground's lie leant (2).
    var lid = 0.0;
    if kind < 0.5 {
        // Earth pressed dark, darkest where the lugs bit and at the foot of the walls.
        dark = floor_in * mix(EARTH_0, EARTH_1, lug) + WALL * (left + right);
    } else if kind < 1.5 {
        // Where the snow will settle thin (and may not show at all) the tire is through it: there it darkens what is
        // there, as on earth. Where it lies deep the tire ploughs it: a trench between ridges.
        let thin = 1.0 - smoothstep(THIN_SNOW_0, THIN_SNOW_1, i.mark.z);
        // Within the map, the snow as the map has it; at its edge, the two, one into the other.
        let mapped = mapped_at(i.world.xz);
        // How far from the rut's middle, feet, and on which side.
        let out = abs(u - 0.5) * TRACK_WIDTH_FT;
        let side = select(1.0, -1.0, u < 0.5);
        let across3 = normalize(vec3<f32>(i.across.x, 0.0, i.across.y));
        if out > LID_FT + 0.001 {
            // A ridge of the snow the tire pushed aside, which is the ribbon's own shape here: fresh and in clumps, running
            // into the snow at its foot, and lit as it leans, out from its crest on the one side and in to the rut on the
            // other (its crest rounded, its inner face, all but upright, lit as no steeper than one in one).
            let clumps = grain(i.world.xz, 2.3, 0.0);
            own = fresh_snow(clumps.r);
            let foot = (out - CREST_FT) / (FOOT_FT - CREST_FT);
            cover = (1.0 - smoothstep(0.55, 1.0, foot + (clumps.a - 0.5) * 0.5)) * (1.0 - thin);
            let ridge = i.deep.w;
            let lean = mix(-min(ridge / LIP_FT, 1.0), ridge / (FOOT_FT - CREST_FT), smoothstep(CREST_FT - 0.1, CREST_FT + 0.1, out))
                * (1.0 - smoothstep(0.7, 1.0, foot));
            face = across3 * (side * lean) + vec3<f32>(clumps.g - 0.5, 0.0, clumps.b - 0.5) * 0.9;
            lid = 2.0;
            // Where another rut's trench, or a hollow, has cut this ridge, it is gone: the map has the snow there lower
            // than this rut's own wall ever is under its ridge.
            cover *= mix(1.0, smoothstep(-0.3, -0.14, ploughed(i.world.xz)), mapped);
        } else {
            if mapped < 0.999 {
                // The trench by itself, seen through its opening in the snow's surface: the eye's line followed down into
                // it meets its packed floor, or a wall.
                let ray = normalize(i.world - view.eye.xyz);
                let down = max(-ray.y, 0.04);
                let aside = dot(ray, across3) / down;
                let on = dot(ray, cross(vec3<f32>(0.0, 1.0, 0.0), across3)) / down;
                let at = (u - 0.5) * TRACK_WIDTH_FT;
                let deep = i.deep.x;
                // Its rims are ragged: each stands in from the lid's edge by its own amount along the way, as the map's do.
                let rim_l = LID_FT - RAGGED_FT * textureSampleGrad(grain_noise, noise_sampler, vec2<f32>(i.uv.y * 0.31, 0.21), vec2<f32>(uvdx.y * 0.31, 0.0), vec2<f32>(uvdy.y * 0.31, 0.0)).a;
                let rim_r = LID_FT - RAGGED_FT * textureSampleGrad(grain_noise, noise_sampler, vec2<f32>(i.uv.y * 0.31, 0.63), vec2<f32>(uvdx.y * 0.31, 0.0), vec2<f32>(uvdy.y * 0.31, 0.0)).a;
                let floor_l = max(0.05, rim_l - deep * WALL_LEAN);
                let floor_r = max(0.05, rim_r - deep * WALL_LEAN);
                var hit = deep;
                var hit_at = at + deep * aside;
                var tface = vec3<f32>(0.0, 1.0, 0.0);
                let outside = at < -rim_l || at > rim_r;
                if outside {
                    // Beyond the rim: the foot of the ridge, on the snow.
                    hit = 0.0;
                    hit_at = at;
                } else if hit_at < -floor_l || hit_at > floor_r {
                    // A wall: the one the line runs toward, leaning out as it rises, lit as the map's slope would have it
                    // (`PLOUGH_MAP.wallLit`), which is taken across more than the wall's width.
                    let tside = select(1.0, -1.0, aside < 0.0);
                    let rim = select(rim_r, rim_l, tside < 0.0);
                    hit = clamp((tside * rim - at) / (aside + tside * WALL_LEAN), 0.0, deep);
                    hit_at = at + hit * aside;
                    tface = normalize(vec3<f32>(0.0, WALL_LIT, 0.0) - across3 * tside);
                }
                // Where the line meets it, in the world, for the snow's own grain there.
                let point = i.world + ray * (hit / down);
                let tg = grain(point.xz, 1.7, 0.0);
                let tlug = textureSampleGrad(tread, tread_sampler, vec2<f32>(hit_at / TRACK_WIDTH_FT + 0.5, i.uv.y + hit * on / TREAD_REPEAT_FT), uvdx, uvdy).r;
                let floored = !outside && hit >= deep - 1e-3;
                own = snow_tone(hit, select(0.0, 1.0, outside), select(0.0, 1.0, floored), tlug, tg.r);
                face = normalize(tface + vec3<f32>(tg.g - 0.5, 0.0, tg.b - 0.5) * select(0.6, 0.25, floored));
                cover = 1.0 - thin;
                lid = 1.0;
            }
            if mapped > 0.001 {
                // The eye's line through the lid followed down through the map to where it meets the snow, whichever rut
                // ploughed it, and the snow's lie there.
                let ray = normalize(i.world - view.eye.xyz);
                let at = i.world.xz + ray.xz * march(i.world, ray, i.deep.y, i.deep.z);
                let h = ploughed(at);
                let pn = plough_normal(at);
                let pg = grain(at, 1.7, 0.0);
                let below = max(-h, 0.0);
                let above = max(h, 0.0);
                // The tread pressed in the floor, read where the line met it, across and along the rut whose lid this is.
                let pacross = normalize(i.across);
                let off = at - i.world.xz;
                let plug = textureSampleGrad(tread, tread_sampler, vec2<f32>(u + dot(off, pacross) / TRACK_WIDTH_FT, i.uv.y + dot(off, vec2<f32>(pacross.y, -pacross.x)) / TREAD_REPEAT_FT), uvdx, uvdy).r;
                let pfloor = smoothstep(0.8, 0.95, pn.y) * smoothstep(0.03, 0.12, below);
                var ptone = snow_tone(below, above, pfloor, plug, pg.r);
                // Where a truck's body has scoured the snow, it is as the body left it, whichever rut crossed it.
                let pm = plough_read(at);
                ptone = mix(ptone, scour_tone(pm.a, h, i.deep.z, at), pm.b);
                let pface = normalize(pn + vec3<f32>(pg.g - 0.5, 0.0, pg.b - 0.5) * mix(0.6, 0.25, max(pfloor, pm.b)));
                // Snow the ruts have not touched is the ground's own, drawn already: there the lid shows nothing.
                let pcover = touched(at) * (1.0 - thin);
                own = mix(own, ptone, mapped);
                cover = mix(cover, pcover, mapped);
                if mapped > 0.5 {
                    lid = 1.0;
                    face = pface;
                }
            }
        }
#ifdef TRACK_SNOW_LINE
        // Ploughed snow is drawn only where the ground under it is drawn as snow: where the snow does not show, a ridge of
        // it would stand white on the bare ground.
        let ground_at = vec2<f32>(i.world.x, -i.world.z);
        cover *= snow_shown(ground_at, i.mark.z * tracks.ring.y, cloud(ground_at, 41.0), cloud(ground_at, 430.0)).x;
#endif
        dark = thin * (floor_in * mix(EARTH_0, EARTH_1, lug) + WALL * (left + right));
    } else if kind < 2.5 {
        // Mud: pressed darker and wetter than the wet ground.
        dark = floor_in * mix(MUD_0, MUD_1, lug) + WALL * (left + right);
    } else if kind < 3.5 {
        // Ice scuffed pale, in streaks along the way.
        own = vec3<f32>(0.84, 0.9, 0.94);
        let scuff = textureSampleGrad(tread, tread_sampler, vec2<f32>(u * 3.0, i.uv.y * 0.06), uvdx * vec2<f32>(3.0, 0.06), uvdy * vec2<f32>(3.0, 0.06)).r;
        cover = floor_in * (0.08 + 0.3 * scuff);
    } else {
        // Rubber a sliding tire leaves on hard ground: dark, drawn out along the slide, with no tread in it.
        let slid = textureSampleGrad(tread, tread_sampler, vec2<f32>(u * 2.0, i.uv.y * 0.05), uvdx * vec2<f32>(2.0, 0.05), uvdy * vec2<f32>(2.0, 0.05)).r;
        dark = floor_in * RUBBER * (0.6 + 0.4 * slid);
    }
    cover *= press;
    dark = min(dark * press, 0.9);
#ifdef TRACK_PBR
    if given > 0.0 {
        // The ground has darkened the floor between the lugs and the foot of each wall, as much as the map gives it
        // (`fs_soft`, pbr_ruts.rs `soft_dark`); the ribbon darkens the rest (`lug_dark`), so that the two leave the light
        // the ribbon alone left: the lugs, read from the tread as the ribbon reads them, at the picture's own size.
        let shares = select(vec2<f32>(EARTH_0, EARTH_1), vec2<f32>(MUD_0, MUD_1), kind > 1.5);
        let ground_dark = min((floor_in * shares.x + WALL * (left + right)) * press, 0.9) * given;
        dark = max(dark - ground_dark, 0.0) / (1.0 - ground_dark);
    }
#endif
#ifdef TRACK_POOLS
    // Under standing water a rut is seen through it, the less the deeper it lies: the water's face, which the ground has
    // drawn already, lies over it.
    let pool = pool_at(vec2<f32>(i.world.x, -i.world.z));
    let under = pool.x * mix(UNDER_WATER_0, UNDER_WATER_1, smoothstep(0.0, UNDER_WATER_FT, pool.y));
    cover *= 1.0 - under;
    dark *= 1.0 - under;
#endif
    // A rut that lays no colour of its own only darkens what is there: its own light is not worked out.
    if cover <= 0.0 {
        return track_output(vec3<f32>(0.0), 0.0, dark, fogged);
    }
    // What the eye meets in a trench in the snow takes the light as it faces (`NORMAL`).
    let geo = normalize(i.normal);
    var n = geo;
    if lid > 1.5 {
        n = normalize(geo + face);
    } else if lid > 0.5 {
        n = normalize(face);
    }
    return track_output(lit_as_ground(own, n, geo, i.world, i.depth), cover, dark, fogged);
}

struct PloughOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) u: f32,
    @location(1) xz: vec2<f32>,
    // How deep the trench lies under the snow, and how high the ridges stand over it (feet).
    @location(2) cut: vec2<f32>,
};

// `PLOUGH_VERTEX`: each piece of rut in deep snow is drawn into the ploughed snow's map flat, from above.
@vertex
fn vs_plough(v: RutIn) -> PloughOut {
    let laid = laid_of(v.mark);
    let snow_kind = 1.0 - step(0.5, abs(laid.x - 1.0));
    let life = life_of(v.index, EACH, tracks.ring.x, tracks.more.y, tracks.more.z);
    let trench = trench_of(laid, life);
    let snow = laid.z * tracks.ring.y;
    var cut = vec2<f32>(snow - trench.x, trench.y) * snow_kind;
    cut.x *= life;
    var o: PloughOut;
    o.u = v.uv.x;
    o.xz = v.pos.xz;
    o.cut = cut;
    o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    if snow_kind > 0.5 && cut.x > 0.005 {
        o.clip = plough_clip(v.pos.xz);
    }
    return o;
}

// `PLOUGH_FRAGMENT`: two numbers, of which the map keeps the larger each: red, how high its ridges stand over the snow;
// green, 4 ft less how low its trench lies (so the deepest is kept). Across a rut, from its middle out: the packed floor,
// a wall that leans out as it rises, the rim, standing as high as the ridges, and the ridge falling away to nothing.
@fragment
fn fs_plough(i: PloughOut) -> @location(0) vec4<f32> {
    gdx = dpdx(i.xz);
    gdy = dpdy(i.xz);
    let out = abs(i.u - 0.5) * TRACK_WIDTH_FT;
    // Its rims are ragged, each its own way along the rut.
    let rim = TRACK_WIDTH_FT / 2.0 - RIM_FT - RAGGED_FT * grain(i.xz, 3.1, 0.0).a;
    // The wall leans out as it rises, and is the tire's rounded shoulder however shallow the rut.
    let floor_half = max(0.05, rim - max((i.cut.x + i.cut.y) * WALL_LEAN, SHOULDER_FT));
    // 1 on the floor, 0 at the rim.
    let wall = hermite(rim, floor_half, out);
    let top = i.cut.y * mix(CLUMPS_0, CLUMPS_1, grain(i.xz, 2.3, 0.0).r);
    var ridge = top;
    // Past the rim the trench's own height goes on rising steeply, so that between the map's points it never jumps.
    var trench = 4.0 - mix(top, -i.cut.x, wall);
    if out > rim {
        ridge = top * hermite(rim + BERM_FT, rim, out);
        trench = 4.0 - min(top + (out - rim) * 4.0, 4.0);
    }
    return vec4<f32>(ridge, trench, 0.0, 0.0);
}

#ifdef TRACK_PBR
struct SoftOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    // How deep its trench, how high its berms (feet), how hard it was pressed (all as it fades), how much of it is mud.
    @location(1) cut: vec4<f32>,
};

// Each piece of rut in soft ground drawn into the soft ground's map flat, from above, out to its berms' feet (the
// points the ridges have in the snow; off the snow the ribbon's own lie at its edges): its trench as deep as how hard
// the tire pressed, filling in as the rut fades, as its ribbon fades (pbr_ruts.rs `soft_trench`). Not on a deck, whose
// ground is its own, nor on terrain left undrawn, where nothing reads the map, nor where the ice it lay on has gone.
@vertex
fn vs_soft(v: RutIn) -> SoftOut {
    let laid = laid_of(v.mark);
    let life = life_of(v.index, EACH, tracks.ring.x, tracks.more.y, tracks.more.z) * (1.0 - f32(v.mark.w & ON_ICE) * (1.0 - tracks.more.x));
    let mud = select(0.0, 1.0, v.mark.x == 2u);
    let press = clamp(laid.y, 0.0, PRESS_MOST) * life;
    var o: SoftOut;
    o.uv = v.uv;
    o.cut = vec4<f32>(mix(SOFT_DUST_FT, SOFT_MUD_FT, mud) * press, mix(SOFT_DUST_FT * SOFT_DUST_BERM, SOFT_MUD_FT * SOFT_MUD_BERM, mud) * press, laid.y * life, mud * life);
    o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    if (v.mark.x == 0u || v.mark.x == 2u) && (v.mark.w & OFF_GROUND) == 0u && press > 0.0 {
        o.clip = soft_clip(v.pos.xz);
    }
    return o;
}

// Four numbers, of which the map keeps the larger each but the last, which it multiplies (pbr_ruts.rs `SOFT_MAP`): red,
// how deep the trench lies, as the root of its share of `SOFT_CUT_FT`; green, how high a berm stands, its share of
// `SOFT_BERM_FT`; blue, how much is a mud rut's trench; alpha, how much of the ground's light the rut leaves. Across a
// rut (`soft_profile`): its floor, a wall up the tire's rounded shoulder to the rim, and a berm out to its foot. It
// darkens its own width as its ribbon does with no lug pressed (`soft_dark`): the lugs are the ribbon's, which a quarter
// foot a point would blur.
@fragment
fn fs_soft(i: SoftOut) -> @location(0) vec4<f32> {
    let u = i.uv.x;
    let edge = min(u, 1.0 - u);
    var cut = 0.0;
    var berm = 0.0;
    var dark = 0.0;
    var trench = 0.0;
    if edge >= 0.0 {
        trench = hermite(0.0, SOFT_SHOULDER, edge);
        cut = i.cut.x * trench;
        let floor_in = smoothstep(0.02, 0.2, u) * hermite(0.98, 0.8, u);
        let walls = exp(-sq((u - 0.12) / 0.08)) + exp(-sq((u - 0.88) / 0.08));
        let floor_share = select(EARTH_0, MUD_0, i.cut.w > 0.0);
        dark = min((floor_in * floor_share + WALL * walls) * i.cut.z, 0.9);
    } else {
        let t = -edge / SOFT_BERM_REACH;
        berm = i.cut.y * hermite(0.0, SOFT_BERM_PEAK, t) * hermite(1.0, SOFT_BERM_PEAK, t);
    }
    return vec4<f32>(sqrt(clamp(cut / SOFT_CUT_FT, 0.0, 1.0)), clamp(berm / SOFT_BERM_FT, 0.0, 1.0), i.cut.w * trench, 1.0 - dark);
}
#endif

struct PatchIn {
    @builtin(vertex_index) index: u32,
    // Where the bare ground is under the point (scene feet).
    @location(0) pos: vec3<f32>,
    // Its place from the hollow's middle, feet, along it and across it (`aScourAt`).
    @location(1) at: vec2<f32>,
    // The hollow's half length and half width, how deep it went (feet), and how deep the snow settles at the point
    // (`aScourShape`).
    @location(2) shape: vec4<f32>,
    // The way the body went (scene x, z, and along the hollow and across it), or nothing (`aScourDrag`).
    @location(3) drag: vec4<f32>,
    // Whether this hollow has a lid (game/snow-scour.js `scourLid`): one without is drawn into the map, and seen through
    // another's (`aScourLid`).
    @location(4) lid: f32,
};

struct PatchOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) depth: f32,
    @location(2) at: vec2<f32>,
    // How high the lid stands over the snow, and how deep the snow is now (`vTrackOver`).
    @location(3) over: vec2<f32>,
    // The hollow's half length and half width, how deep it is now, and how deep the snow is now (`vScourShape`).
    @location(4) shape: vec4<f32>,
    @location(5) drag: vec4<f32>,
    @location(6) shown: f32,
};

// `PATCH_LIFT`, `PATCH_VERTEX`: the snow that is down lifts the patch as it lifts the ground; its lid stands over the
// rim's highest clump.
@vertex
fn vs_patch(v: PatchIn) -> PatchOut {
    let life = life_of(v.index, PATCH_EACH, tracks.scour.x, tracks.scour.y, tracks.scour.z);
    let snow = v.shape.w * tracks.ring.y;
    let depth = scour_depth(v.shape.z, snow, life);
    let raise = depth * SCOUR_RIM * RIM_MOST * LID_RAISE + LIFT_FT;
    let world = v.pos + vec3<f32>(0.0, snow + raise, 0.0);
    var o: PatchOut;
    o.world = world;
    o.depth = dot(world - view.eye.xyz, view.forward.xyz);
    o.at = v.at;
    o.over = vec2<f32>(raise, snow);
    o.shape = vec4<f32>(v.shape.xy, depth, snow);
    o.drag = v.drag;
    o.shown = life * (1.0 - smoothstep(tracks.ring.z, tracks.ring.w, length(world - view.eye.xyz)));
    o.clip = view.view_proj * vec4<f32>(world, 1.0);
    if o.shown <= 0.0 || depth <= 0.005 || v.lid < 0.5 {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    }
    return o;
}

// `PATCH_ALBEDO`: within the ploughed snow's map, the hollow as the map has it, with every rut and every other hollow in
// it: the eye's line through the lid is followed down to where it meets the snow, as a rut's is. Beyond the map, the
// hollow by itself, as it would be seen from straight over it: its own shape, lit as it lies.
@fragment
fn fs_patch(i: PatchOut) -> @location(0) vec4<f32> {
    gdx = dpdx(i.world.xz);
    gdy = dpdy(i.world.xz);
    let fogged = track_fog(i.world, i.depth, i.clip.xy);
    let s = scour_edge(i.at, i.shape.xy, i.world.xz);
    let own_surface = scour_surface(s, i.shape.z, i.world.xz, scour_ahead(i.at, i.drag.zw));
    let p = vec3<f32>(i.world.x, own_surface.x, i.world.z);
    var sn = normalize(cross(dpdx(p), dpdy(p)));
    sn *= select(1.0, -1.0, sn.y < 0.0);
    let inside = scour_in(s);
    let sg = grain(i.world.xz, 2.3, 0.0);
    var own = mix(fresh_snow(sg.r), scour_tone(scour_streak(i.world.xz, i.drag.xy) * inside, own_surface.x, i.shape.w, i.world.xz), inside);
    var cover = 1.0 - smoothstep(0.6 * SCOUR_RIM_FT, 1.2 * SCOUR_RIM_FT, s);
    var face = normalize(sn + vec3<f32>(sg.g - 0.5, 0.0, sg.b - 0.5) * mix(0.5, 0.15, inside));
    let mapped = mapped_at(i.world.xz);
    let ray = normalize(i.world - view.eye.xyz);
    // As far as the eye's line through the lid can reach the snow: where the map holds nothing all along it, the lid
    // shows nothing.
    let reach = min((i.over.x + i.over.y + 0.05) / max(-ray.y, 0.03), REACH_FT);
    if mapped > 0.001 && touched(i.world.xz) + touched(i.world.xz + ray.xz * reach * 0.5) + touched(i.world.xz + ray.xz * reach) < 0.001 {
        cover *= 1.0 - mapped;
    } else if mapped > 0.001 {
        let at = i.world.xz + ray.xz * march(i.world, ray, i.over.x, i.over.y);
        let pm = plough_read(at);
        let h = min(pm.r, 4.0 - pm.g);
        let pn = plough_normal(at);
        let pg = grain(at, 1.7, 0.0);
        let below = max(-h, 0.0);
        let above = max(h, 0.0);
        // A rut it meets: packed snow, its floor in its own shade; the ridges and rims fresh, in clumps; the hollow
        // scoured.
        let pfloor = smoothstep(0.8, 0.95, pn.y) * smoothstep(0.03, 0.12, below);
        var ptone = mix(vec3<f32>(0.8, 0.86, 0.95) * (0.85 + 0.2 * pg.r), vec3<f32>(0.6, 0.67, 0.8) * (0.9 + 0.2 * pg.r), pfloor);
        ptone = mix(ptone, fresh_snow(pg.r), smoothstep(0.0, 0.06, above));
        ptone *= 1.0 - 0.3 * smoothstep(0.0, 1.2, below) * (1.0 - pm.b);
        ptone = mix(ptone, scour_tone(pm.a, h, i.over.y, at), pm.b);
        own = mix(own, ptone, mapped);
        cover = mix(cover, touched(at), mapped);
        if mapped > 0.5 {
            face = normalize(pn + vec3<f32>(pg.g - 0.5, 0.0, pg.b - 0.5) * mix(0.5, 0.15, max(pfloor, pm.b)));
        }
    }
    cover *= i.shown;
    if cover <= 0.0 {
        return track_output(vec3<f32>(0.0), 0.0, 0.0, fogged);
    }
    return track_output(lit_as_ground(own, face, vec3<f32>(0.0, 1.0, 0.0), i.world, i.depth), cover, 0.0, fogged);
}

struct PatchPloughOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) at: vec2<f32>,
    @location(1) xz: vec2<f32>,
    @location(2) drag: vec4<f32>,
    // The hollow's half length and half width, and how deep it is now.
    @location(3) shape: vec3<f32>,
};

// `PATCH_PLOUGH_VERTEX`: a hollow drawn into the ploughed snow's map, flat, from above.
@vertex
fn vs_patch_plough(v: PatchIn) -> PatchPloughOut {
    let life = life_of(v.index, PATCH_EACH, tracks.scour.x, tracks.scour.y, tracks.scour.z);
    let depth = scour_depth(v.shape.z, v.shape.w * tracks.ring.y, life);
    var o: PatchPloughOut;
    o.at = v.at;
    o.xz = v.pos.xz;
    o.drag = v.drag;
    o.shape = vec3<f32>(v.shape.xy, depth);
    o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    if depth > 0.005 {
        o.clip = plough_clip(v.pos.xz);
    }
    return o;
}

// `PATCH_PLOUGH_FRAGMENT`: its rim (r), its cut (g, as 4 ft less), how scoured (b) and scored (a).
@fragment
fn fs_patch_plough(i: PatchPloughOut) -> @location(0) vec4<f32> {
    gdx = dpdx(i.xz);
    gdy = dpdy(i.xz);
    let s = scour_edge(i.at, i.shape.xy, i.xz);
    let surface = scour_surface(s, i.shape.z, i.xz, scour_ahead(i.at, i.drag.zw));
    let inside = scour_in(s);
    return vec4<f32>(max(surface.y, 0.0), 4.0 - surface.z, inside, scour_streak(i.xz, i.drag.xy) * inside);
}
