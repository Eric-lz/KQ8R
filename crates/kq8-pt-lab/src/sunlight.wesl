enable wgpu_ray_query;

struct Vertex { p: vec4f, paint: vec4f }
struct LocalLight {
    position: vec4f, // metres, w is the full-strength radius
    colour: vec4f, // linear RGB, w is the original fade length
    falloff: vec4f, // cutoff, falloff scale, pub chandelier flag, unused
}
struct Frame {
    clip: mat4x4f,
    eye: vec4f,
    sun: vec4f,
    ambient: vec4f,
    direct: vec4f, // RGB sun intensity, w selects bounce material
    local: vec4f, // count, reach multiplier, shadow floor, occlusion strength
    lights: array<LocalLight, 128>,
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

// Test the cheap bounds before tracing. Only geometry between the
// receiver and this light can block it. A scale of one keeps the
// cottage prototype's linear fade. Longer tails fade smoothly to zero.
fn local_lighting(start: vec3f, normal: vec3f) -> vec3f {
    var sum = vec3f(0);
    for (var i = 0u; i < u32(frame.local.x); i++) {
        let source = frame.lights[i];
        let delta = source.position.xyz - start;
        let radius = source.position.w;
        let fade = source.colour.w;
        let base = radius + fade;
        let reach = source.falloff.x;
        let squared = dot(delta, delta);
        let facing = dot(normal, delta);
        if squared >= reach*reach || squared <= 0.0001 || facing <= 0.0 { continue; }
        let distance = sqrt(squared);
        let d = max(0.0, distance - radius);
        var scale = 1.0 - d / fade;
        if reach > base {
            let x = d / (reach - radius);
            let edge = 1.0 - x*x;
            let r = d / source.falloff.y;
            scale = edge*edge / (1.0 + r*r);
        }
        if !trace_to(start,delta/distance,distance-0.005).valid {
            sum += source.colour.rgb * (facing / distance * scale);
        }
    }
    return sum;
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
// RGB is incoming light. W measures nearby obstruction on the first
// segment only, so changing bounce depth cannot change contact shadows.
fn incoming(origin: vec3f, initial: vec3f, seed: u32) -> vec4f {
    var blocked = 0.0;
    let radius = 12.0;
    let limit = min(u32(frame.ambient.w),8u);
    var start = origin;
    var dir = initial;
    var weight = vec3f(1);
    var light = vec3f(0);
    var random = seed;
    for (var depth = 0u; depth <= limit; depth++) {
        let below = depth == limit && dir.y <= 0.0;
        // At zero bounces even downward rays need a short AO query.
        if below && (depth != 0u || frame.local.w == 0.0) { break; }
        let hit = trace_to(start,dir,select(10000.0, radius, below));
        if depth == 0u && hit.valid {
            blocked = 1.0 - smoothstep(0.0, radius, hit.distance);
        }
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
        var direct = local_lighting(start,face);
        let c = dot(face,frame.sun.xyz);
        if c > 0.0 && !trace(start,frame.sun.xyz).valid {
            direct += frame.direct.rgb*c;
        }
        light += weight * direct;
        random = hash_bits(random);
        dir = direction(face,f32(random & 65535u)*(6.2831853/65536.0),
                        (f32(random >> 16u)+0.5)/65536.0);
    }
    return vec4f(light,blocked);
}

// Stratify the radius and rotate the spiral per pixel. Keep the pattern
// fixed at rest until temporal filtering is available.
fn bounce(start: vec3f, n: vec3f, pixel: vec2f) -> vec4f {
    let xy = vec2u(pixel);
    let seed = hash_bits(xy.x + xy.y*960u);
    let rotation = f32(seed & 65535u) * (6.2831853/65536.0);
    let jitter = (f32(seed >> 16u)+0.5)/65536.0;
    var sum = vec4f(0);
    for (var k = 0u; k < 8u; k++) {
        let angle = rotation + f32(k)*2.3999632;
        let dir = direction(n,angle,(f32(k)+jitter)*0.125);
        sum += incoming(start,dir,seed+k);
    }
    return sum * 0.125;
}

struct TraceSample {
    @location(0) light: vec4f,
    @location(1) geometry: vec4f,
}

// Signed depth records direct occlusion even when the point receives bounce.
@fragment
fn illuminate(s: Surface) -> TraceSample {
    let start = s.p + 0.005*s.normal;
    let cosine = dot(s.normal, frame.sun.xyz);
    var depth = 1.0 / s.clip.w;
    var light = vec3f(0);
    var floor_light = 0.0;
    if frame.sun.w > 0.5 {
        let paths = bounce(start,s.normal,s.clip.xy);
        floor_light = frame.local.z * (1.0 - frame.local.w * paths.w);
        light = paths.rgb + local_lighting(start,s.normal);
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
    let luma = vec3f(0.2126,0.7152,0.0722);
    let before = dot(light,luma);
    if floor_light > 0.0 {
        // Smooth minimum in linear light. At zero the lift equals the
        // floor. At twice the floor both the lift and its slope vanish.
        let gap = max(0.0, 1.0 - 0.5 * before / floor_light);
        light += vec3f(floor_light * gap * gap);
    }
    // A separate measurement draw labels only the Pub's surfaces.
    // Keep the normal depth output intact in every displayed frame.
    if frame.eye.w == 0.0 {
        let group = select(select(2.0,3.0,s.normal.y < -0.8),1.0,s.normal.y > 0.8);
        // Measure surfaces beyond the former 64 m cutoff of every
        // chandelier node, only during the diagnostic pass.
        var nearest = 1e10;
        for (var i = 0u; i < u32(frame.local.x); i++) {
            if frame.lights[i].falloff.z > 0.0 {
                nearest = min(nearest, distance(s.p, frame.lights[i].position.xyz));
            }
        }
        let distant = select(0.0, 4.0, nearest > 64.0 && nearest < 1e10);
        // Same box as the offline study, expressed in renderer axes.
        let low = vec3f(1988.0,82.85,-2665.0);
        let high = vec3f(2050.0,110.25,-2626.75);
        let ramp = select(0.0, 8.0, all(s.p >= low) && all(s.p <= high));
        return TraceSample(vec4f(dot(light,luma),dot(reflectance(s.paint.rgb),luma),before,
                                 (group+distant+ramp)*s.paint.w), vec4f(0.0));
    }
    return TraceSample(vec4f(light,depth), vec4f(s.normal, sign(depth) * s.clip.z));
}
