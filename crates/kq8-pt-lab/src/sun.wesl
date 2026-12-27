enable wgpu_ray_query;

// World units, Z up. Sample directions are cosine-weighted on the hemisphere.
// The four-component rows match the lab triangle data and the viewer samples.
struct Point { p: vec4f, value: vec4f }
@group(0) @binding(0) var world: acceleration_structure;
@group(0) @binding(1) var<storage,read> vertices: array<Point>;
@group(0) @binding(2) var<storage,read> inputs: array<Point>;
@group(0) @binding(3) var<storage,read_write> output_light: array<vec4f>;
@group(0) @binding(4) var<uniform> sun_count: vec4f;

// Return plain fields, keeping the backend's intersection type inside one function.
struct Hit { valid: bool, index: u32, distance: f32 }
fn trace(p: vec3f, dir: vec3f) -> Hit {
    var q: ray_query;
    rayQueryInitialize(&q,world,RayDesc(0u,255u,1.0,800000.0,p,dir));
    _ = rayQueryProceed(&q);
    let hit = rayQueryGetCommittedIntersection(&q);
    if hit.kind == 0u { return Hit(); }
    return Hit(true,hit.primitive_index*3u,hit.t);
}

fn sunlight(p: vec3f, n: vec3f) -> vec3f {
    let sun = sun_count.xyz;
    let c = dot(n,sun);
    if c <= 0.0 { return vec3f(0); }
    if trace(p,sun).valid { return vec3f(0); }
    return c * vec3f(0.54,0.43,0.29);
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x;
    if i >= u32(sun_count.w) { return; }
    let n = inputs[i].value.xyz;
    let p = inputs[i].p.xyz + 3.0*n;
    let axis = select(vec3f(0,1,0),vec3f(1,0,0),abs(n.y)>0.9);
    let x = normalize(cross(axis,n));
    let y = cross(n,x);
    let sky = vec3f(0.092,0.126,0.174);
    var indirect = vec3f(0);
    var open = 0.0;
    // Rotated spiral to spread the 24 paths evenly over the hemisphere.
    let rotation = fract(0.61803399 * f32(i % 997u)) * 6.2831853;
    for(var k=0u; k<24u; k++) {
        let phi = rotation + f32(k)*2.3999632;
        let u = (f32(k)+0.5)/24.0;
        let dir = sqrt(u)*(cos(phi)*x+sin(phi)*y)+sqrt(1.0-u)*n;
        let h = trace(p,dir);
        if !h.valid {
            open += 1.0;
        } else {
            let j = h.index;
            let a = vertices[j].p.xyz;
            let m = normalize(cross(vertices[j+1u].p.xyz-a,vertices[j+2u].p.xyz-a));
            let face = select(m,-m,dot(m,dir)>0.0);
            let at_hit = p + h.distance*dir + 3.0*face;
            indirect += vertices[j].value.xyz * (sunlight(at_hit,face)+sky*0.35);
        }
    }
    let light = sunlight(p,n) + (indirect+sky*open)/24.0 + vec3f(0.023);
    output_light[i] = vec4f(light,dot(indirect,vec3f(1.0/72.0)));
}
