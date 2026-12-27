// Plain WGSL subset. All radiance calculations are in linear RGB.
enable wgpu_ray_query;

struct Vertex { p: vec4f, paint: vec4f }
struct Hit { p: vec3f, n: vec3f, paint: vec3f, valid: bool }
struct Settings { width: u32, height: u32, samples: u32, seed: u32 }
@group(0) @binding(0) var world: acceleration_structure;
@group(0) @binding(1) var<storage,read> vertices: array<Vertex>;
@group(0) @binding(2) var<storage,read_write> image: array<vec4f>;
@group(0) @binding(3) var<uniform> cfg: Settings;

// All triangles are opaque. A single proceed finishes traversal.
fn trace(origin: vec3f, dir: vec3f, limit: f32) -> Hit {
    var q: ray_query;
    rayQueryInitialize(&q, world, RayDesc(0u, 255u, 0.001, limit, origin, dir));
    _ = rayQueryProceed(&q);
    let hit = rayQueryGetCommittedIntersection(&q);
    if hit.kind == 0u { return Hit(); }
    let i = 3u * hit.primitive_index;
    let a = vertices[i].p.xyz;
    let normal = normalize(cross(vertices[i+1u].p.xyz-a, vertices[i+2u].p.xyz-a));
    let n = select(normal, -normal, dot(normal, dir) > 0.0);
    return Hit(origin + hit.t*dir + 0.001*n, n, vertices[i].paint.rgb, true);
}

fn direct(h: Hit) -> vec3f {
    let to_light = vec3f(1.55, 3.8, 0.0) - h.p;
    let dist = length(to_light);
    let d = to_light / dist;
    let cosine = dot(h.n, d);
    if cosine <= 0.0 || trace(h.p, d, dist-0.001).valid { return vec3f(0.0); }
    return h.paint * (12.0 * cosine / (dist*dist));
}

fn uniform01(state: ptr<function,u32>) -> f32 {
    var v = *state;
    v ^= v << 13u;
    v ^= v >> 17u;
    v ^= v << 5u;
    *state = v;
    return f32(v >> 8u) / 16777216.0;
}

// Sampling directions proportional to the cosine cancels the cosine and
// pi in the diffuse reflection integral, leaving just the surface colour.
fn bounce(h: Hit, state: ptr<function,u32>) -> vec3f {
    let axis = select(vec3f(0,1,0), vec3f(1,0,0), abs(h.n.y) > 0.9);
    let x = normalize(cross(axis,h.n));
    let y = cross(h.n,x);
    let u = uniform01(state);
    let phi = 6.2831853*uniform01(state);
    let d = sqrt(u)*(x*cos(phi) + y*sin(phi)) + h.n*sqrt(1.0-u);
    let next = trace(h.p,d,20.0);
    if !next.valid { return vec3f(0.0); }
    return h.paint * direct(next);
}

@compute @workgroup_size(8,8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= cfg.width || id.y >= cfg.height { return; }
    let index = id.y*cfg.width + id.x;
    let uv = (vec2f(id.xy)+0.5-0.5*vec2f(f32(cfg.width),f32(cfg.height)))/f32(cfg.height);
    let dir = normalize(vec3f(uv.x*0.83, -uv.y*0.83-0.18, -1));
    let h = trace(vec3f(0,2.35,7.6),dir,20.0);
    if !h.valid {
        image[index] = vec4f(0.014,0.018,0.027,0.0);
        return;
    }
    let lit = direct(h);
    var indirect = vec3f(0.0);
    var seed = (index+1u)*747796405u + cfg.seed;
    for(var i=0u; i<cfg.samples; i++) {
        indirect += bounce(h,&seed);
    }
    // The fourth channel tags a fixed floor patch behind the tall block.
    // Select by position alone so a broken shadow test cannot hide failures.
    let sheltered = h.p.y < 0.002 && h.p.x > -2.35 && h.p.x < -1.55 && abs(h.p.z) < 0.35;
    let surface = select(0.0, 2.0, h.p.y < 0.002 && h.p.z > 2.0);
    image[index] = vec4f(lit + indirect / f32(max(cfg.samples,1u)), select(surface,1.0,sheltered));
}
