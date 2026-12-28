enable wgpu_ray_query;

struct Vertex { p: vec4f, paint: vec4f }
@group(0) @binding(0) var scene: acceleration_structure;
@group(0) @binding(1) var<storage, read> vertices: array<Vertex>;
@group(0) @binding(2) var<storage, read_write> distances: array<f32>;
@group(0) @binding(3) var<uniform> counts: vec4u;

// Two groups, sampling terrain and buildings separately. Look back at
// triangle centres from 10 cm away. A closer hit can be overlapping geometry.
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let wall = id.x >= 64u;
    let base = select(0u, counts.x, wall);
    let count = select(counts.x, counts.y, wall);
    let i = 3u * (base + (id.x % 64u) * count / 64u);
    let a = vertices[i].p.xyz;
    let b = vertices[i+1u].p.xyz;
    let c = vertices[i+2u].p.xyz;
    let n = normalize(cross(b-a,c-a));
    let p = (a+b+c)/3.0 + 0.1*n;
    var q: ray_query;
    rayQueryInitialize(&q,scene,RayDesc(0u,255u,0.0001,0.105,p,-n));
    _ = rayQueryProceed(&q);
    let hit = rayQueryGetCommittedIntersection(&q);
    distances[id.x] = select(-1.0,hit.t,hit.kind != 0u);
}
