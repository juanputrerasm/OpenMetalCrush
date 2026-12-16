// 3D VR overlays, modelled cab, idle stage grid, laser beams and desktop companion mirror.

struct OverlayUniform {
    view_proj: mat4x4<f32>,
    tint: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: OverlayUniform;
@group(1) @binding(0) var board_tex: texture_2d<f32>;
@group(1) @binding(1) var board_smp: sampler;

struct SolidIn {
    @location(0) pos: vec3<f32>,
    @location(1) color: vec4<f32>,
};

struct SolidOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_solid(v: SolidIn) -> SolidOut {
    var o: SolidOut;
    o.clip = u.view_proj * vec4<f32>(v.pos, 1.0);
    o.color = v.color * u.tint;
    return o;
}

@fragment
fn fs_solid(v: SolidOut) -> @location(0) vec4<f32> {
    return v.color;
}

struct QuadIn {
    @location(0) pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
};

struct QuadOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_quad(v: QuadIn) -> QuadOut {
    var o: QuadOut;
    o.clip = u.view_proj * vec4<f32>(v.pos, 1.0);
    o.uv = v.uv;
    return o;
}

@fragment
fn fs_quad(v: QuadOut) -> @location(0) vec4<f32> {
    let c = textureSample(board_tex, board_smp, v.uv) * u.tint;
    if c.a < 0.01 {
        discard;
    }
    return c;
}

// The menus' pane's picture over the previews (OMC's own): its colour is already times its cover.
@fragment
fn fs_quad_premul(v: QuadOut) -> @location(0) vec4<f32> {
    return textureSample(board_tex, board_smp, v.uv) * u.tint;
}

// A preview window in the menus' pane (OMC's own): the farthest depth over it, so the world drawn next shows there alone.
@vertex
fn vs_mask(v: SolidIn) -> @builtin(position) vec4<f32> {
    let c = u.view_proj * vec4<f32>(v.pos, 1.0);
    return vec4<f32>(c.xy, c.w, c.w);
}

@fragment
fn fs_mask() -> @location(0) vec4<f32> {
    return vec4<f32>(0.0);
}

// Desktop companion mirror blit: full-screen triangle reading left eye (or side-by-side stereo).
struct MirrorUniform {
    // x: 0 = single eye (left), 1 = side-by-side stereo (mock); y: aspect ratio correction.
    params: vec4<f32>,
};

@group(0) @binding(0) var<uniform> mirror_u: MirrorUniform;
@group(0) @binding(1) var left_eye: texture_2d<f32>;
@group(0) @binding(2) var right_eye: texture_2d<f32>;
@group(0) @binding(3) var mirror_smp: sampler;

struct MirrorOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_mirror(@builtin(vertex_index) idx: u32) -> MirrorOut {
    let x = f32((idx & 1u) << 2u) - 1.0;
    let y = f32((idx & 2u) << 1u) - 1.0;
    var o: MirrorOut;
    o.clip = vec4<f32>(x, y, 0.0, 1.0);
    o.uv = vec2<f32>(x * 0.5 + 0.5, 0.5 - y * 0.5);
    return o;
}

@fragment
fn fs_mirror(v: MirrorOut) -> @location(0) vec4<f32> {
    if mirror_u.params.x > 0.5 {
        if v.uv.x < 0.5 {
            return textureSample(left_eye, mirror_smp, vec2<f32>(v.uv.x * 2.0, v.uv.y));
        }
        return textureSample(right_eye, mirror_smp, vec2<f32>((v.uv.x - 0.5) * 2.0, v.uv.y));
    }
    return textureSample(left_eye, mirror_smp, v.uv);
}
