// Physically based shading (Cook-Torrance GGX, automotive clearcoat, split-sum IBL approximation, PBR spot lights
// and weather wetness) for OpenMetalCrush desktop PBR material layers (docs/PBR_MATERIALS.md).
enable wgpu_ray_query;
#define_import_path omc::pbr
#import omc::view::view
#import omc::light::{sun_light, ambient_light, ambient_at, model_pools, pool_spot}
#ifdef RT_LAMP_SHADOWS
#import omc::rt::{rt_blocked, RT_MASK_ALL, RT_MASK_CARDS}
#import omc::light::owner_exit
#import omc::lamps::lamps_light_of
#endif

const PBR_PI: f32 = 3.14159265;
const PBR_LAMP_GAP: f32 = 1.0;

struct PbrSurface {
    albedo: vec3<f32>,
    normal: vec3<f32>,
    roughness: f32,
    metallic: f32,
    clearcoat: f32,
    clearcoat_roughness: f32,
    ao: f32,
    f0_dielectric: f32,
    foliage: f32,
    // The clear coat's own normal: a lacquer or a film of water lies over the surface's finest relief, not in it. The
    // surface's normal where the coat follows every bump (paint, glass); the ground's film a smoother one (ground.wgsl).
    coat_normal: vec3<f32>,
};

// Trowbridge-Reitz GGX normal distribution function.
fn pbr_d_ggx(ndh: f32, a2: f32) -> f32 {
    let d = (ndh * ndh) * (a2 - 1.0) + 1.0;
    return a2 / max(PBR_PI * d * d, 1e-6);
}

// Height-correlated Smith-GGX visibility term (V = G / (4 * ndv * ndl)).
fn pbr_v_smith_ggx(ndv: f32, ndl: f32, a2: f32) -> f32 {
    let gv = ndl * sqrt(ndv * ndv * (1.0 - a2) + a2);
    let gl = ndv * sqrt(ndl * ndl * (1.0 - a2) + a2);
    return 0.5 / max(gv + gl, 1e-5);
}

// Schlick Fresnel.
fn pbr_f_schlick(vdh: f32, f0: vec3<f32>) -> vec3<f32> {
    let x = clamp(1.0 - vdh, 0.0, 1.0);
    let x2 = x * x;
    return f0 + (vec3<f32>(1.0) - f0) * (x2 * x2 * x);
}

// The direction most of a rough lobe's reflection comes from, between the mirror direction and the normal, the more
// so the rougher (Lagarde and de Rousiers, "Moving Frostbite to PBR", 2014, `getSpecularDominantDir`). A rough surface
// seen low reflects the sky above it more than the horizon in front of it.
fn pbr_spec_dir(n: vec3<f32>, v: vec3<f32>, roughness: f32) -> vec3<f32> {
    let r = clamp(roughness, 0.0, 1.0);
    let smooth_ = 1.0 - r;
    return normalize(mix(n, reflect(-v, n), smooth_ * (sqrt(smooth_) + r)));
}

// The sky's picture `sky_c` brought to the light the scene's faces take from the sky. The picture is drawn as bright as
// the eye sees the sky, while a face's own colour takes the sky as `ambient_light` (irradiance, Lambert's c / pi), so
// reflected at the picture's brightness the sky laid a pale veil over every dark or glossy face (the paint, the
// ground seen low), and with no sky at all (the garage) a white one. `mean` is the picture's mean light, from its most
// blurred level: the picture is scaled until that mean is the sky's radiance (ambient / pi), keeping its hue and its
// pattern, and what stands well over the mean (the sun's disc, already the direct light's) is held to a few times it.
fn pbr_sky_radiance(sky_c: vec3<f32>, mean: vec3<f32>) -> vec3<f32> {
    let luma = vec3<f32>(0.2126, 0.7152, 0.0722);
    let sky_radiance = dot(ambient_light(vec3<f32>(0.0, 1.0, 0.0)), luma) / PBR_PI;
    let k = sky_radiance / max(dot(mean, luma), 0.02);
    return min(sky_c, mean * 3.0) * k;
}

// Roughness-attenuated Schlick Fresnel for IBL (prevents bright rim halos on rough surfaces).
fn pbr_f_schlick_rough(ndv: f32, f0: vec3<f32>, roughness: f32) -> vec3<f32> {
    let x = clamp(1.0 - ndv, 0.0, 1.0);
    let x2 = x * x;
    return f0 + (max(vec3<f32>(1.0 - roughness), f0) - f0) * (x2 * x2 * x);
}

// Karis analytical environment BRDF split-sum approximation (no LUT texture needed).
fn pbr_env_brdf(f0: vec3<f32>, roughness: f32, ndv: f32) -> vec3<f32> {
    let c0 = vec4<f32>(-1.0, -0.0275, -0.572, 0.022);
    let c1 = vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let r = roughness * c0 + c1;
    let a004 = min(r.x * r.x, exp2(-9.28 * ndv)) * r.x + r.y;
    let ab = vec2<f32>(-1.04, 1.04) * a004 + r.zw;
    return f0 * ab.x + vec3<f32>(ab.y);
}

// Screen-space cotangent frame normal perturbation (OpenGL +X right, +Y up, +Z out tangent space).
// WGSL's dpdy runs down the screen, so `face_dir` flips appropriately for front vs back faces.
fn pbr_perturb_normal(
    q0: vec3<f32>,
    q1: vec3<f32>,
    st0: vec2<f32>,
    st1: vec2<f32>,
    n: vec3<f32>,
    map_n: vec3<f32>,
    face_dir: f32,
) -> vec3<f32> {
    let q1perp = cross(q1, n);
    let q0perp = cross(n, q0);
    let t = q1perp * st0.x + q0perp * st1.x;
    let b = q1perp * st0.y + q0perp * st1.y;
    let det = max(dot(t, t), dot(b, b));
    let scale = select(face_dir * inverseSqrt(det), 0.0, det < 1e-10);
    // OpenGL +Y up maps to -b because image V runs top-to-bottom.
    return normalize(t * (map_n.x * scale) - b * (map_n.y * scale) + n * map_n.z);
}

// Applies dynamic rain wetness to a PBR surface: porous surfaces darken and smooth out, and upward faces
// develop a thin water film (clearcoat). `sheen`: how much of the smoothing and the film the surface holds (1 all; earth
// that drinks the rain only darkens).
fn pbr_wet_surface(s: PbrSurface, wet: f32, wet_roughness: f32, wet_darken: f32, sheen: f32) -> PbrSurface {
    var out = s;
    if wet <= 0.001 {
        return out;
    }
    // The film lies on the coat's face.
    let up_facing = smoothstep(-0.1, 0.65, s.coat_normal.y);
    let w = wet * mix(0.45, 1.0, up_facing);
    // Porous non-metals darken and become more saturated when wet.
    let porosity = (1.0 - s.metallic) * wet_darken * w;
    let luma = dot(out.albedo, vec3<f32>(0.2126, 0.7152, 0.0722));
    out.albedo = max(mix(vec3<f32>(luma), out.albedo, 1.0 + 0.25 * porosity), vec3<f32>(0.0)) * (1.0 - porosity);
    out.roughness = clamp(mix(out.roughness, out.roughness * wet_roughness, w * sheen), 0.04, 1.0);
    let film = w * up_facing * (1.0 - s.foliage) * 0.55 * sheen;
    out.clearcoat = max(out.clearcoat, film);
    // Water that a surface holds only in part lies broken over its grains and scatters a lamp's light: smooth as a mirror
    // it threw white spots on wet grass (user, 2026-12-22). The surface's own coat (a mud's) keeps its share.
    let film_rough = mix(0.45, min(s.clearcoat_roughness, 0.06), sheen);
    let film_share = mix(film / max(film + s.clearcoat, 1e-4), film, sheen);
    out.clearcoat_roughness = mix(s.clearcoat_roughness, film_rough, film_share);
    return out;
}

// Direct light evaluation (sun or spot light) with Cook-Torrance GGX base + automotive clearcoat lobe.
fn pbr_direct_light(s: PbrSurface, v: vec3<f32>, l: vec3<f32>, radiance: vec3<f32>) -> vec3<f32> {
    let raw_ndl = dot(s.normal, l);
    let ndl_diff = mix(max(raw_ndl, 0.0), abs(raw_ndl), s.foliage);
    if ndl_diff <= 1e-5 {
        return vec3<f32>(0.0);
    }
    let ndl = max(raw_ndl, 0.0);
    let ndv = max(dot(s.normal, v), 1e-4);
    let h = normalize(v + l);
    let ndh = max(dot(s.normal, h), 0.0);
    let vdh = max(dot(v, h), 0.0);

    let r = clamp(s.roughness, 0.04, 1.0);
    let a = r * r;
    let a2 = max(a * a, 1e-5);
    let f0 = mix(vec3<f32>(s.f0_dielectric), s.albedo, s.metallic);

    // OMC: the grazing Fresnel held to the surface's smoothness, as the sky's reflection has it (`pbr_f_schlick_rough`).
    // A rough face's clumps and grains shade and hide one another where the eye and the sun both skim it, which GGX's
    // Smith term does not know: with the full Schlick rise every rough face seen toward the sun (the ground, grass, a
    // dusty panel) took a white sheen, the ground as if under frost; a smooth face (paint, glass, water) keeps it whole.
    let f = pbr_f_schlick_rough(vdh, f0, r);
    let d = pbr_d_ggx(ndh, a2);
    let vis = pbr_v_smith_ggx(ndv, max(ndl, 1e-4), a2);
    let spec_base = (d * vis) * f * ndl;

    let kd = (vec3<f32>(1.0) - f) * (1.0 - s.metallic);
    let diff = kd * (s.albedo / PBR_PI) * ndl_diff;

    var brdf = diff + spec_base;

    // Automotive / lacquer clearcoat layer (glTF KHR_materials_clearcoat), on the coat's own normal.
    let cndl = max(dot(s.coat_normal, l), 0.0);
    if s.clearcoat > 0.005 && cndl > 1e-5 {
        let cr = clamp(s.clearcoat_roughness, 0.02, 1.0);
        let ca = cr * cr;
        let ca2 = max(ca * ca, 1e-5);
        let cndv = max(dot(s.coat_normal, v), 1e-4);
        let cndh = max(dot(s.coat_normal, h), 0.0);
        let fc = pbr_f_schlick(vdh, vec3<f32>(0.04)).x;
        let dc = pbr_d_ggx(cndh, ca2);
        let vc = pbr_v_smith_ggx(cndv, cndl, ca2);
        let coat_spec = (dc * vc * fc) * s.clearcoat * cndl;
        brdf = brdf * (1.0 - s.clearcoat * fc) + vec3<f32>(coat_spec);
    }

    return brdf * radiance;
}

// Indirect hemisphere diffuse + split-sum specular IBL (base + clearcoat).
// `env_base` and `env_coat` are the pre-blurred sky/ground/RT reflection colors along `reflect(-v, n)`.
fn pbr_indirect_light(s: PbrSurface, v: vec3<f32>, env_base: vec3<f32>, env_coat: vec3<f32>) -> vec3<f32> {
    return pbr_indirect_light_at(s, v, env_base, env_coat, false);
}

// `pbr_indirect_light`, inside the 3D cockpit where `cab` (light.wgsl `ambient_at`).
fn pbr_indirect_light_at(s: PbrSurface, v: vec3<f32>, env_base: vec3<f32>, env_coat: vec3<f32>, cab: bool) -> vec3<f32> {
    let ndv = max(dot(s.normal, v), 1e-4);
    let r = clamp(s.roughness, 0.04, 1.0);
    let f0 = mix(vec3<f32>(s.f0_dielectric), s.albedo, s.metallic);

    let f_ibl = pbr_f_schlick_rough(ndv, f0, r);
    let kd = (vec3<f32>(1.0) - f_ibl) * (1.0 - s.metallic);
    let diffuse_ibl = kd * s.albedo * (ambient_at(s.normal, cab) / PBR_PI) * s.ao;

    // Specular occlusion derived from AO and roughness (Lagarde horizon specular AO).
    let spec_ao = clamp(pow(ndv + s.ao, exp2(-16.0 * r - 1.0)) - 1.0 + s.ao, 0.0, 1.0);
    let spec_weight = pbr_env_brdf(f0, r, ndv);
    var out = diffuse_ibl + env_base * spec_weight * spec_ao;

    if s.clearcoat > 0.005 {
        let cr = clamp(s.clearcoat_roughness, 0.02, 1.0);
        let cndv = max(dot(s.coat_normal, v), 1e-4);
        let fc = pbr_f_schlick_rough(cndv, vec3<f32>(0.04), cr).x * s.clearcoat;
        let coat_ao = mix(1.0, spec_ao, 0.5);
        out = out * (1.0 - fc) + env_coat * fc * coat_ao;
    }

    return out;
}

// Evaluates the scene sun with PBR direct shading and shadow.
fn pbr_sun_light(s: PbrSurface, v: vec3<f32>, shadow: f32) -> vec3<f32> {
    return pbr_direct_light(s, v, view.sun.xyz, sun_light() * shadow);
}

#ifdef POOLS
// Evaluates all active spot lights (truck headlights, start gantry, CP3 track lights) with full PBR specular.
fn pbr_pools_light(s: PbrSurface, world: vec3<f32>, v: vec3<f32>, plane: vec3<f32>) -> vec3<f32> {
    return pbr_pools_light_of(s, world, v, false, false, false, plane);
}

// `pbr_pools_light` on a model or a camera-facing card (`model`, `card`; light.wgsl `pools_light_of`).
fn pbr_pools_light_of(s: PbrSurface, world: vec3<f32>, v: vec3<f32>, card: bool, model: bool, cockpit: bool, plane: vec3<f32>) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
#ifdef RT_LAMP_SHADOWS
    let mask = select(RT_MASK_ALL, RT_MASK_ALL & ~RT_MASK_CARDS, card);
#endif
    let count = u32(view.pools.x);
    for (var i = 0u; i < count; i++) {
        // The seated truck's roof shields its interior even without the exterior mesh.
        if cockpit && view.pool_colour[i].w > 0.5 { continue; }
        let to = view.pool_at[i].xyz - world;
        let d = max(length(to), 1e-4);
        let l = to / d;
        let cone = view.pool_cone[i];
        let spot = pool_spot(i, -l);
        var fall = 1.0;
        if cone.z > 0.0 {
            fall = 1.0 / max(pow(d, cone.z), 0.01);
        }
        let cutoff = view.pool_way[i].w;
        if cutoff > 0.0 {
            let r = d / cutoff;
            let k = clamp(1.0 - r * r * r * r, 0.0, 1.0);
            fall *= k * k;
        }
        let atten = view.pool_at[i].w * spot * fall;
        if atten <= 1e-4 {
            continue;
        }
#ifdef RT_LAMP_SHADOWS
        let lift = select(-s.normal, s.normal, dot(s.normal, l) >= 0.0);
        let reach = d - max(PBR_LAMP_GAP, owner_exit(view.pool_owner[i], view.pool_at[i].xyz, -l));
        if reach > 0.0 && rt_blocked(world + lift * 0.03 + l * 0.03, l, reach, mask) {
            continue;
        }
#endif
        sum += pbr_direct_light(s, v, l, view.pool_colour[i].rgb * atten);
    }
    sum *= select(1.0, model_pools(), model);
#ifdef RT_LAMP_SHADOWS
    // The trucks' lamps as lights (lamps.wgsl), diffuse: with PBR materials on they lit nothing, the trucks and the
    // PBR ground dark in a lamp's light (user, 2026-12-17).
    sum += s.albedo * (1.0 - s.metallic) * lamps_light_of(world, s.normal, card, model, cockpit, plane) / PBR_PI;
#endif
    return sum;
}
#endif
