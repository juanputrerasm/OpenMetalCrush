// The keyframed placed models' poses (keyframed.rs, OpenMTM2 render/track-scene.js `updateTrackWorld`): each vertex of
// a placed model's run of the track's vertices is its frames' positions and normals, weighted (three.js's morph
// targets, the morph drawer's blend in evo_life.wgsl), written in place for the world's draws to read.

struct Pose {
    // x: the first vertex's first word in `vertices`; y: the vertices; z: the frames' first vec4; w: the frames.
    mesh: vec4<u32>,
    frames: vec4<u32>,
    weights: vec4<f32>,
};

// Every frame's positions, then every frame's normals: frame f's vertex v at z + f * y + v, its normal w frames on.
@group(0) @binding(0) var<storage, read> frames: array<vec4<f32>>;
// The track's vertices (renderer.rs `Vertex`, twelve words: the position at 0, the normal at 7).
@group(0) @binding(1) var<storage, read_write> vertices: array<u32>;
@group(0) @binding(2) var<uniform> pose: Pose;

const VERTEX_WORDS: u32 = 12u;
const NORMAL_WORD: u32 = 7u;

@compute @workgroup_size(64)
fn cs_main(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = pose.mesh.y;
    let v = id.x;
    if v >= n {
        return;
    }
    let normals = pose.mesh.z + pose.mesh.w * n;
    var p = vec3<f32>(0.0);
    var q = vec3<f32>(0.0);
    for (var j = 0u; j < 4u; j++) {
        let w = pose.weights[j];
        if w != 0.0 {
            let f = pose.frames[j];
            p += w * frames[pose.mesh.z + f * n + v].xyz;
            q += w * frames[normals + f * n + v].xyz;
        }
    }
    let at = pose.mesh.x + v * VERTEX_WORDS;
    vertices[at] = bitcast<u32>(p.x);
    vertices[at + 1u] = bitcast<u32>(p.y);
    vertices[at + 2u] = bitcast<u32>(p.z);
    vertices[at + NORMAL_WORD] = bitcast<u32>(q.x);
    vertices[at + NORMAL_WORD + 1u] = bitcast<u32>(q.y);
    vertices[at + NORMAL_WORD + 2u] = bitcast<u32>(q.z);
}
