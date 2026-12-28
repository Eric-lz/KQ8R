enable wgpu_ray_query;

struct Vertex { p: vec4f, paint: vec4f }
struct Frame {
    clip: mat4x4f,
    eye: vec4f,
    sun: vec4f,
    ambient: vec4f,
    direct: vec4f, // RGB sun intensity, w selects bounce material
    lamp: vec4f, // position in metres, full-strength radius
    flame: vec4f, // current RGB, fade length (zero disables)
}
@group(0) @binding(0) var world: acceleration_structure;
@group(0) @binding(1) var<storage, read> vertices: array<Vertex>;
@group(0) @binding(2) var<uniform> frame: Frame;

struct Surface {
    @builtin(position) clip: vec4f,
    @location(0) p: vec3f,
    @location(1) @interpolate(flat) normal: vec3f,
    @location(2) @interpolate(flat) paint: vec4f,
}

@vertex
fn project(@builtin(vertex_index) index: u32) -> Surface {
    let i = (index / 3u) * 3u;
    let a = vertices[i].p.xyz;
    let n = normalize(cross(vertices[i+1u].p.xyz-a, vertices[i+2u].p.xyz-a));
    let p = vertices[index].p.xyz;
    return Surface(frame.clip * vec4f(p,1.0), p, select(-n,n,dot(n,frame.eye.xyz-a)>=0.0),vertices[i].paint);
}

struct Hit { valid: bool, first: u32, distance: f32 }

fn trace_to(start: vec3f, dir: vec3f, limit: f32) -> Hit {
    var q: ray_query;
    rayQueryInitialize(&q,world,RayDesc(0u,255u,0.001,limit,start,dir));
    _ = rayQueryProceed(&q);
    let hit = rayQueryGetCommittedIntersection(&q);
    if hit.kind == 0u { return Hit(); }
    return Hit(true, 3u*hit.primitive_index, hit.t);
}

fn trace(start: vec3f, dir: vec3f) -> Hit {
    return trace_to(start,dir,10000.0);
}

// Start is already offset along the receiver normal. Only geometry
// between the receiver and the flame can block this light.
fn lantern(start: vec3f, normal: vec3f) -> vec3f {
    if frame.flame.w <= 0.0 { return vec3f(0); }
    let delta = frame.lamp.xyz - start;
    let reach = frame.lamp.w + frame.flame.w;
    let squared = dot(delta,delta);
    if squared >= reach*reach || squared <= 0.0001 { return vec3f(0); }
    let distance = sqrt(squared);
    let dir = delta / distance;
    let cosine = dot(normal,dir);
    if cosine <= 0.0 || trace_to(start,dir,distance-0.005).valid {
        return vec3f(0);
    }
    let scale = min(1.0,(reach-distance)/frame.flame.w);
    return frame.flame.rgb * (cosine*scale);
}

// Bevy uses Y up. A miss below the horizon (for example beyond the
// terrain boundary) must not introduce light from underneath the world.
fn sky(dir: vec3f) -> vec3f {
    if dir.y <= 0.0 { return vec3f(0); }
    return frame.ambient.rgb * (1.0 + dir.y);
}

fn hash_bits(seed: u32) -> u32 {
    var h = seed * 747796405u + 2891336453u;
    h = ((h >> ((h >> 28u) + 4u)) ^ h) * 277803737u;
    return (h >> 22u) ^ h;
}

// Cosine-weighted sampling cancels the diffuse cosine and pi factors.
fn direction(n: vec3f, angle: f32, u: f32) -> vec3f {
    let axis = select(vec3f(0,1,0),vec3f(1,0,0),abs(n.y)>0.9);
    let x = normalize(cross(axis,n));
    let y = cross(n,x);
    return sqrt(u)*(cos(angle)*x+sin(angle)*y)+sqrt(1.0-u)*n;
}

// The display shader still samples the original texture. Only reflected
// light uses this estimate. Lift the brightest channel toward 35% at
// the dark end, retaining channel ratios and capping the peak at 85%.
// Below 1% fade the lift to zero so true black stays black.
fn reflectance(rgb: vec3f) -> vec3f {
    if frame.direct.w == 2.0 { return vec3f(0.5); }
    if frame.direct.w == 1.0 {
        let peak = max(rgb.r, max(rgb.g, rgb.b));
        return rgb * (min(0.85, 0.35 + 0.65 * peak) / max(0.01, peak));
    }
    return clamp(rgb, vec3f(0.04), vec3f(0.85));
}

// Each hit consumes one diffuse reflection. A terminal sky lookup is
// direct illumination at the last surface, including when the limit is 0.
// Use the same random prefix at every limit so each step only adds energy.
fn incoming(origin: vec3f, initial: vec3f, seed: u32) -> vec3f {
    let limit = min(u32(frame.ambient.w),8u);
    var start = origin;
    var dir = initial;
    var weight = vec3f(1);
    var light = vec3f(0);
    var random = seed;
    for (var depth = 0u; depth <= limit; depth++) {
        if depth == limit && dir.y <= 0.0 { break; }
        let hit = trace(start,dir);
        if !hit.valid {
            light += weight * sky(dir);
            break;
        }
        if depth == limit { break; }
        let i = hit.first;
        let a = vertices[i].p.xyz;
        let n = normalize(cross(vertices[i+1u].p.xyz-a, vertices[i+2u].p.xyz-a));
        let face = select(-n,n,dot(n,dir)<0.0);
        start = start + hit.distance*dir + 0.005*face;
        weight *= reflectance(vertices[i].paint.rgb);
        var direct = lantern(start,face);
        let c = dot(face,frame.sun.xyz);
        if c > 0.0 && !trace(start,frame.sun.xyz).valid {
            direct += frame.direct.rgb*c;
        }
        light += weight * direct;
        random = hash_bits(random);
        dir = direction(face,f32(random & 65535u)*(6.2831853/65536.0),
                        (f32(random >> 16u)+0.5)/65536.0);
    }
    return light;
}

// Stratify the radius and rotate the spiral per pixel. Keep the pattern
// fixed at rest until temporal filtering is available.
fn bounce(start: vec3f, n: vec3f, pixel: vec2f) -> vec3f {
    let xy = vec2u(pixel);
    let seed = hash_bits(xy.x + xy.y*960u);
    let rotation = f32(seed & 65535u) * (6.2831853/65536.0);
    let jitter = (f32(seed >> 16u)+0.5)/65536.0;
    var sum = vec3f(0);
    for (var k = 0u; k < 8u; k++) {
        let angle = rotation + f32(k)*2.3999632;
        let dir = direction(n,angle,(f32(k)+jitter)*0.125);
        sum += incoming(start,dir,seed+k);
    }
    return sum * 0.125;
}

// Signed depth records direct occlusion even when the point receives bounce.
@fragment
fn illuminate(s: Surface) -> @location(0) vec4f {
    let start = s.p + 0.005*s.normal;
    let cosine = dot(s.normal, frame.sun.xyz);
    var depth = 1.0 / s.clip.w;
    var light = vec3f(0);
    if frame.sun.w > 0.5 {
        light = bounce(start,s.normal,s.clip.xy) + lantern(start,s.normal);
    } else {
        light = frame.ambient.rgb;
    }
    if cosine > 0.0 {
        if trace(start,frame.sun.xyz).valid {
            depth = -depth;
        } else {
            light += frame.direct.rgb*cosine;
        }
    }
    // A separate measurement draw labels only the Pub's surfaces.
    // Keep the normal depth output intact in every displayed frame.
    if frame.eye.w == 0.0 {
        let group = select(select(2.0,3.0,s.normal.y < -0.8),1.0,s.normal.y > 0.8);
        let luma = vec3f(0.2126,0.7152,0.0722);
        return vec4f(dot(light,luma),dot(reflectance(s.paint.rgb),luma),0.0,group*s.paint.w);
    }
    return vec4f(light,depth);
}
