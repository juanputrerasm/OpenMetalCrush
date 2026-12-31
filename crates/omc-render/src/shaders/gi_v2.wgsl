// Desktop RTGI V2 (docs/RAY_TRACING.md). One bounce, spatial reconstruction, then temporal integration.
// The guide holds linear view distance and a world normal. Alpha in the
// filtered history is confidence in frames. A zero guide marks empty space.
enable wgpu_ray_query;
#import omc::post::{post, Quad, quad, t0, t1, t2, t3, t4, scene_depth}
#ifdef GI_TRACE
#import omc::rt::{rt_nearest, rt_surface, rt_blocked, rt_hemisphere, RT_MASK_ALL, RT_MASK_CARDS, RT_MASK_UNCAST}
#endif

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> Quad {
    return quad(i);
}

fn position_at(p: vec2<i32>) -> vec3<f32> {
    let size = vec2<i32>(textureDimensions(scene_depth));
    let loc = clamp(p, vec2<i32>(0), size - 1);
    let uv = (vec2<f32>(loc) + 0.5) / vec2<f32>(size);
    let z = textureLoad(scene_depth, loc, 0);
    let h = post.inv_proj * vec4<f32>(uv * vec2<f32>(2.0,-2.0) + vec2<f32>(-1.0,1.0), z, 1.0);
    return h.xyz / max(h.w, 1e-8);
}

// Shorter depth differences avoid taking normals across the edge of the cab.
fn surface_normal(p: vec2<i32>, pos: vec3<f32>) -> vec3<f32> {
    let l = pos - position_at(p - vec2<i32>(1,0));
    let r = position_at(p + vec2<i32>(1,0)) - pos;
    let u = pos - position_at(p - vec2<i32>(0,1));
    let d = position_at(p + vec2<i32>(0,1)) - pos;
    let v = cross(select(u,d,abs(d.z) < abs(u.z)),select(l,r,abs(r.z) < abs(l.z)));
    var n = vec3<f32>(0.0,0.0,1.0);
    if dot(v,v) > 1e-22 { n = normalize(v); }
    return normalize((post.cam_world * vec4<f32>(select(n,-n,dot(n,pos)>0.0),0.0)).xyz);
}

#ifdef GI_TRACE
struct Bounce {
    @location(0) light: vec4<f32>,
    @location(1) guide: vec4<f32>,
};

// Cranley-Patterson rotation of two base-2 digits and a stratified radius.
// Offset sample positions independently per cell, repeat after 64 frames.
fn directions(p: vec2<u32>, i: u32, count: u32) -> vec2<f32> {
    let a = fract(vec2<f32>(p) * vec2<f32>(0.754877666,0.569840296));
    let rot = fract(vec2<f32>(a.x + a.y, a.x - a.y));
    let j = u32(post.extra.z);
    let radius = (f32(i) + fract(rot.x + f32(j) * (25.0/64.0))) / f32(count);
    let angle = fract(rot.y + f32(reverseBits(j) >> 26u) / 64.0 + f32(i)*0.618033989);
    return vec2<f32>(radius, angle);
}

fn incoming(origin: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    let h = rt_nearest(origin,dir,64.0,RT_MASK_ALL & ~(RT_MASK_CARDS | RT_MASK_UNCAST));
    if h.hit == 0u { return vec3<f32>(0.0); }
    let hit = rt_surface(h);
    let n = select(hit.normal,-hit.normal,dot(hit.normal,dir)>0.0);
    let hemi = mix(post.gi_ground.rgb,post.gi_sky.rgb,0.5+0.5*n.y);
    var diffuse = select(post.gi_ground.rgb,hemi,post.gi_sun_light.w>0.5);
    var sun = max(dot(n,post.gi_sun.xyz),0.0);
    if sun > 0.0 && post.gi_sun.w > 0.0 {
        if rt_blocked(origin + dir*h.t + n*0.06,post.gi_sun.xyz,10000.0,RT_MASK_ALL) {
            sun *= 1.0 - post.gi_sun.w;
        }
    }
    diffuse = hit.colour.rgb * (diffuse + sun * post.gi_sun_light.rgb) * 0.318309886;
    let emission = f32((hit.flags >> 12u) & 15u) / 15.0;
    let energy = max(diffuse + vec3<f32>(emission),vec3<f32>(0.0));
    // Bound isolated very bright hits before averaging, preserving hue.
    let peak = max(energy.r,max(energy.g,energy.b));
    return energy * ((1.0 - smoothstep(32.0,64.0,h.t)) / max(1.0,peak/1.5));
}

@fragment
fn trace_gi(q: Quad) -> Bounce {
    let size = vec2<i32>(textureDimensions(scene_depth));
    let p = clamp(vec2<i32>(q.uv * vec2<f32>(size)),vec2<i32>(0),size-1);
    let pos = position_at(p);
    let z = -pos.z;
    if z >= 400.0 || textureLoad(scene_depth,p,0) >= 0.99999 {
        return Bounce(vec4<f32>(0.0),vec4<f32>(0.0));
    }
    let n = surface_normal(p,pos);
    let origin = (post.cam_world * vec4<f32>(pos,1.0)).xyz + n*clamp(z*0.001,0.018,0.24);
    let count = clamp(u32(post.taa.w),1u,4u);
    var total = vec3<f32>(0.0);
    for (var i=0u; i<count; i++) {
        let dir = rt_hemisphere(n,directions(vec2<u32>(q.clip.xy),i,count));
        total += incoming(origin,dir);
    }
    let light = total * ((1.0-smoothstep(310.0,400.0,z))/f32(count));
    return Bounce(vec4<f32>(light,1.0),vec4<f32>(z,n));
}
#else
fn agreement(g: vec4<f32>, z: f32, n: vec3<f32>, tolerance: f32) -> f32 {
    if g.x <= 0.0 { return 0.0; }
    let dz = abs(g.x-z)/max(tolerance,0.012);
    return smoothstep(0.58,0.97,dot(g.yzw,n)) * max(0.0,1.0-dz*dz);
}

// Match the exact depth pixel picked by trace_gi, including odd window sizes.
@fragment
fn filter_gi(q: Quad) -> @location(0) vec4<f32> {
    let c = vec2<i32>(q.clip.xy);
    let size = vec2<i32>(textureDimensions(t0));
    let g = textureLoad(t1,c,0);
    let z = g.x;
    if z <= 0.0 { return vec4<f32>(0.0); }
    let n = g.yzw;
    let full = vec2<f32>(textureDimensions(scene_depth));
    let grid = vec2<f32>(size);
    let p = vec2<i32>(q.uv*full);
    let uv = (vec2<f32>(p)+0.5)/full;
    let pos = position_at(p);
    let facing = abs(dot(n,normalize((post.cam_world * vec4<f32>(pos,0.0)).xyz)));
    let footprint = 2.0*z/(abs(post.proj[1][1])*grid.y*max(0.12,facing));
    let tolerance = 0.012*z + 2.5*footprint;
    var sum = vec3<f32>(0.0);
    var sq = vec3<f32>(0.0);
    var weight = 0.0;
    for (var j=-1; j<=1; j++) {
        for (var i=-1; i<=1; i++) {
            let a = clamp(c+vec2<i32>(i,j),vec2<i32>(0),size-1);
            let w = agreement(textureLoad(t1,a,0),z,n,tolerance)*f32((2-abs(i))*(2-abs(j)));
            let light = textureLoad(t0,a,0).rgb;
            weight += w;
            sum += light*w;
            sq += light*light*w;
        }
    }
    let current = sum/max(weight,0.001);
    let fresh = vec4<f32>(current,1.0);
    if post.texel.z <= 0.0 { return fresh; }
    let world = post.cam_world * vec4<f32>(pos,1.0);
    let prev = post.prev_view_proj * world;
    var old_uv = prev.xy / max(0.0001,prev.w) * vec2<f32>(0.5,-0.5)+0.5;
    var old_z = -(post.prev_view*world).z;
    var tracked = false;
    if post.extra.w > 0.5 {
        let velocity = textureLoad(t4,p,0).xy;
        if all(abs(velocity)<vec2<f32>(2.0)) {
            old_uv = uv - post.sky.xy + velocity;
            old_z = z;
            tracked = true;
        }
    }
    if old_z <= 0.0 || any(old_uv < vec2<f32>(0.0)) || any(old_uv >= vec2<f32>(1.0)) { return fresh; }
    let offset = old_uv*grid - 0.5 - (uv-q.uv)*grid;
    let base = vec2<i32>(floor(offset));
    let f = fract(offset);
    var kept = vec4<f32>(0.0);
    var valid = 0.0;
    let allowance = tolerance + select(0.0,0.025*z,tracked);
    for (var j=0; j<2; j++) {
        for (var i=0; i<2; i++) {
            let a = base + vec2<i32>(i,j);
            if all(a>=vec2<i32>(0)) && all(a<size) {
                let w = select(1.0-f.x,f.x,i==1)*select(1.0-f.y,f.y,j==1)
                      * agreement(textureLoad(t3,a,0),old_z,n,allowance);
                kept += textureLoad(t2,a,0)*w;
                valid += w;
            }
        }
    }
    if valid < 0.15 { return fresh; }
    kept /= valid;
    let speed = length((old_uv-uv)*grid);
    let moving = smoothstep(0.12,2.5,speed);
    let sigma = sqrt(max(vec3<f32>(0.0),sq/max(weight,0.001)-current*current));
    let radius = (sigma+vec3<f32>(0.018))*mix(3.5,1.6,moving);
    let past = clamp(kept.rgb,current-radius,current+radius);
    let age = min(kept.a*smoothstep(0.15,0.85,valid)+1.0,mix(64.0,5.0,moving));
    return vec4<f32>(mix(past,current,1.0/age),age);
}

@fragment
fn compose_gi(q: Quad) -> @location(0) vec4<f32> {
    let p = vec2<i32>(q.clip.xy);
    let scene = textureLoad(t0,p,0);
    let pos = position_at(p);
    let z = -pos.z;
    if z>=400.0 || textureLoad(scene_depth,p,0)>=0.99999 {
        return scene;
    }
    let n = surface_normal(p,pos);
    let size = vec2<i32>(textureDimensions(t1));
    let uv = q.uv*vec2<f32>(size)-0.5;
    let f = fract(uv);
    let base = vec2<i32>(floor(uv));
    let facing = abs(dot(n,normalize((post.cam_world*vec4<f32>(pos,0.0)).xyz)));
    let tol = 0.018*z + 4.0*z/(abs(post.proj[1][1])*f32(size.y)*max(facing,0.12));
    var sum = vec3<f32>(0.0);
    var weight = 0.0;
    for (var j=0; j<2; j++) {
        for (var i=0; i<2; i++) {
            let a = clamp(base+vec2<i32>(i,j),vec2<i32>(0),size-1);
            let bilinear = select(1.0-f.x,f.x,i==1)*select(1.0-f.y,f.y,j==1);
            let w = bilinear*agreement(textureLoad(t2,a,0),z,n,tol);
            sum += textureLoad(t1,a,0).rgb*w;
            weight += w;
        }
    }
    let bounce = sum/max(0.25,weight);
    let albedo = clamp(scene.rgb/(vec3<f32>(0.25)+scene.rgb),vec3<f32>(0.0),vec3<f32>(1.0));
    // Apply the fixed 2x gain to indirect diffuse only, after filtering.
    let added = (albedo*bounce)*2.0;
    return vec4<f32>(scene.rgb + added,scene.a);
}
#endif
