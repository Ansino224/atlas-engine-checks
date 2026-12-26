// Skinning pre-pass (AN-5): one invocation per vertex of one skinned mesh. The rest vertex
// (position, normal, texture coordinates, tangent: 12 floats, the layout of the vertex buffer)
// is moved by the blend of four palette matrices and written to the mesh's vertex buffer, which
// the lit, PBR and shadow pipelines then draw as any other mesh. The formulas and their order
// are those of `atlas_anim::skin` on the CPU: the blended matrix moves the position; the normal
// goes through the cofactor matrix (|det| times the inverse transpose) with the sign of the
// determinant, then is normalised; the tangent goes through the linear part, is normalised,
// and its handedness turns under a mirror.

struct Params {
    // The first palette matrix of this mesh.
    offset: u32,
    // Its vertices.
    count: u32,
    pad0: u32,
    pad1: u32,
};

struct Influence {
    joints: vec4<u32>,
    weights: vec4<f32>,
};

@group(0) @binding(0) var<storage, read> rest: array<f32>;
@group(0) @binding(1) var<storage, read> influences: array<Influence>;
@group(0) @binding(2) var<storage, read> palette: array<mat4x4<f32>>;
@group(0) @binding(3) var<uniform> params: Params;
@group(0) @binding(4) var<storage, read_write> skinned: array<f32>;

fn normalised(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let length = sqrt(dot(v, v));
    if (length > 0.0) {
        return v / length;
    }
    return fallback;
}

@compute @workgroup_size(64)
fn skin(@builtin(global_invocation_id) id: vec3<u32>) {
    let v = id.x;
    if (v >= params.count) {
        return;
    }
    let influence = influences[v];
    let j = influence.joints + vec4<u32>(params.offset);
    let w = influence.weights;
    let b = palette[j.x] * w.x + palette[j.y] * w.y + palette[j.z] * w.z + palette[j.w] * w.w;
    let at = v * 12u;
    let p = vec3<f32>(rest[at], rest[at + 1u], rest[at + 2u]);
    let n = vec3<f32>(rest[at + 3u], rest[at + 4u], rest[at + 5u]);
    let t = vec4<f32>(rest[at + 8u], rest[at + 9u], rest[at + 10u], rest[at + 11u]);
    let moved = (b * vec4<f32>(p, 1.0)).xyz;
    let x = b[0].xyz;
    let y = b[1].xyz;
    let z = b[2].xyz;
    let sign = select(1.0, -1.0, dot(x, cross(y, z)) < 0.0);
    let cofactor = mat3x3<f32>(cross(y, z) * sign, cross(z, x) * sign, cross(x, y) * sign);
    let normal = normalised(cofactor * n, n);
    let along = normalised(mat3x3<f32>(x, y, z) * t.xyz, t.xyz);
    skinned[at] = moved.x;
    skinned[at + 1u] = moved.y;
    skinned[at + 2u] = moved.z;
    skinned[at + 3u] = normal.x;
    skinned[at + 4u] = normal.y;
    skinned[at + 5u] = normal.z;
    skinned[at + 6u] = rest[at + 6u];
    skinned[at + 7u] = rest[at + 7u];
    skinned[at + 8u] = along.x;
    skinned[at + 9u] = along.y;
    skinned[at + 10u] = along.z;
    skinned[at + 11u] = t.w * sign;
}
