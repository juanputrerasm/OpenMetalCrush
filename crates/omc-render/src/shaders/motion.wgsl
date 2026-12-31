// Per-object screen-space motion vectors for dynamic geometry (trucks, wheels, axles, moved props,
// 3D cockpit, helicopters) used by temporal AA. Velocity clears to (256.0, 256.0)
// (sentinel meaning static pixel: use camera depth reprojection).
// Matches visible pixels against `scene_depth` to automatically reject occluded objects and
// discarded alpha cut-out texels without modifying the world pipelines.

struct MotionUniform {
    drawn_view_proj: mat4x4<f32>,
    curr_view_proj: mat4x4<f32>,
    prev_view_proj: mat4x4<f32>,
};

struct MotionInstance {
    curr_model: mat4x4<f32>,
    prev_model: mat4x4<f32>,
    drawn_clip: mat4x4<f32>,
    clip_space: vec4<u32>,
};

@group(0) @binding(0) var<uniform> motion: MotionUniform;
@group(0) @binding(1) var<storage, read> instances: array<MotionInstance>;
#ifdef DEPTH_MS
@group(0) @binding(2) var scene_depth: texture_depth_multisampled_2d;
#else
@group(0) @binding(2) var scene_depth: texture_depth_2d;
#endif

struct VertexIn {
    @location(0) position: vec3<f32>,
};

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) curr_clip: vec4<f32>,
    @location(1) prev_clip: vec4<f32>,
};

@vertex
fn vs_main(v: VertexIn, @builtin(instance_index) ii: u32) -> VertexOut {
    let inst = instances[ii];
    let world_curr = (inst.curr_model * vec4<f32>(v.position, 1.0)).xyz;
    let world_prev = (inst.prev_model * vec4<f32>(v.position, 1.0)).xyz;
    var out: VertexOut;
    if inst.clip_space.x != 0u {
        let local = vec4<f32>(v.position, 1.0);
        out.clip = inst.drawn_clip * local;
        out.curr_clip = inst.curr_model * local;
        out.prev_clip = inst.prev_model * local;
        return out;
    }
    out.clip = motion.drawn_view_proj * vec4<f32>(world_curr, 1.0);
    out.curr_clip = motion.curr_view_proj * vec4<f32>(world_curr, 1.0);
    out.prev_clip = motion.prev_view_proj * vec4<f32>(world_prev, 1.0);
    return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let size = vec2<i32>(textureDimensions(scene_depth));
    let p = clamp(vec2<i32>(in.clip.xy), vec2<i32>(0), size - 1);
    let scene_z = textureLoad(scene_depth, p, 0);
    // Reject occluded dynamic pixels and transparent cut-out pixels that did not write `scene_depth`.
    if abs(in.clip.z - scene_z) > 2.5e-4 || in.curr_clip.w <= 1e-4 || in.prev_clip.w <= 1e-4 {
        discard;
    }
    let curr_uv = vec2<f32>(in.curr_clip.x / in.curr_clip.w * 0.5 + 0.5, 0.5 - in.curr_clip.y / in.curr_clip.w * 0.5);
    let prev_uv = vec2<f32>(in.prev_clip.x / in.prev_clip.w * 0.5 + 0.5, 0.5 - in.prev_clip.y / in.prev_clip.w * 0.5);
    // Perspective clip W is linear view depth in feet. The compact RT-only
    // target drops ZW. Temporal filters can validate both ends of the motion.
    return vec4<f32>(prev_uv - curr_uv, in.prev_clip.w, in.curr_clip.w);
}
