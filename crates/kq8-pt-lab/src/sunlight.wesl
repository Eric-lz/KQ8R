enable wgpu_ray_query;

// Only the opt-in profiler uses negative local.y for replay switches.
// Normal pipelines specialize these branches away.
override SMOOTH_SHADOWS: bool = false;
override REVERSE_VERTEX_COUNT: u32 = 0u;
override PROFILE: bool = false;
override INDIRECT_STUDY: bool = false;
struct Vertex { p: vec4f, paint: vec4f }
struct LocalLight {
    position: vec4f, // metres, w is the full-strength radius
    colour: vec4f, // linear RGB, w is the original fade length
    falloff: vec4f, // cutoff, falloff scale, pub chandelier flag, unused
}
struct Frame {
    clip: mat4x4f,
    eye: vec4f,
    sun: vec4f, // w: 0 direct, 1 eight paths, 2 four filtered surface paths
    ambient: vec4f,
    direct: vec4f, // RGB sun intensity, w selects bounce material
    local: vec4f, // count, reach multiplier, shadow floor, occlusion strength
    lights: array<LocalLight, 128>,
    previous_from_clip: mat4x4f,
    history: vec4f, // phase, available frames, moving, enabled
}
@group(0) @binding(0) var world: acceleration_structure;
@group(0) @binding(1) var<storage, read> vertices: array<Vertex>;
@group(0) @binding(2) var<uniform> frame: Frame;

struct Surface {
    @invariant @builtin(position) clip: vec4f,
    @location(0) p: vec3f,
    @location(1) @interpolate(flat) normal: vec3f,
    @location(2) @interpolate(flat) paint: vec4f,
}

@vertex
fn project(@builtin(vertex_index) vertex: u32) -> Surface {
    var index = vertex;
    if REVERSE_VERTEX_COUNT != 0u {
        index = REVERSE_VERTEX_COUNT - 3u - (vertex / 3u) * 3u + vertex % 3u;
    }
    let i = (index / 3u) * 3u;
    let a = vertices[i].p.xyz;
    let n = normalize(cross(vertices[i+1u].p.xyz-a, vertices[i+2u].p.xyz-a));
    let p = vertices[index].p.xyz;
    return Surface(frame.clip * vec4f(p,1.0), p, select(-n,n,dot(n,frame.eye.xyz-a)>=0.0),vertices[i].paint);
}

struct Hit { valid: bool, first: u32, distance: f32, caster: bool }

fn trace_segment(start: vec3f, dir: vec3f, limit: f32, flags: u32) -> Hit {
    var q: ray_query;
    // Negative eye.w selects a diagnostic inclusion mask. Static geometry
    // accepts every mask. Moving groups use 2, 4 and 8. Static and scripted props use 16 and 32.
    let mask = u32(select(255.0, -frame.eye.w, frame.eye.w < 0.0));
    rayQueryInitialize(&q,world,RayDesc(flags,mask,0.001,limit,start,dir));
    _ = rayQueryProceed(&q);
    let hit = rayQueryGetCommittedIntersection(&q);
    if hit.kind == 0u { return Hit(); }
    return Hit(true, 3u*hit.primitive_index, hit.t, hit.instance_custom_data != 0u);
}

// Opaque visibility queries need any blocker (TerminateOnFirstHit).
// Keep closest hits for surface material, distance and reflection queries.
fn occluded(start: vec3f, dir: vec3f, limit: f32) -> bool {
    return trace_segment(start,dir,limit,4u).valid;
}

fn trace_to(start: vec3f, dir: vec3f, limit: f32) -> Hit {
    return trace_segment(start,dir,limit,0u);
}

fn trace(start: vec3f, dir: vec3f) -> Hit {
    return trace_to(start,dir,10000.0);
}

// Integrate visibility over a disk perpendicular to the source direction.
// Probe opposite sides of the rim first. Refine only where they disagree with each
// other or the centre. Slope is radius / distance for a local emitter.
fn disk_visibility(start: vec3f, n: vec3f, dir: vec3f, limit: f32, slope: f32,
                   lamp: bool, surface: bool, spin: vec3f) -> f32 {
    let reference = lamp && PROFILE && frame.local.y == -8.;
    let flags = select(4u,0u,reference);
    let compact = lamp && surface && !reference;
    let axis = select(vec3f(0,1,0),vec3f(1,0,0),abs(dir.y)>0.9);
    let tangent = normalize(cross(axis,dir));
    let x = spin.x*tangent + spin.y*cross(dir,tangent);
    let y = cross(dir,x);
    // Scatter the central vote inside its own small disk. An exact centre
    // shared by all pixels would still leave a 1/17 or 1/9 step.
    let middle = dir + spin.z*slope*x;
    let scale = select(1.,length(middle),spin.z != 0.);
    let centre = select(1.0, 0.0, trace_segment(start,middle/scale,limit*scale,flags).valid);
    var count = centre;
    let offsets = array<vec2f,16>(
        vec2f(0.91,0.13), vec2f(-0.91,-0.13), vec2f(-0.13,0.91), vec2f(0.13,-0.91),
        vec2f(0.53,0.71), vec2f(-0.53,-0.71), vec2f(-0.71,0.53), vec2f(0.71,-0.53),
        vec2f(0.65,-0.17), vec2f(-0.65,0.17), vec2f(0.17,0.65), vec2f(-0.17,-0.65),
        vec2f(0.36,0.23), vec2f(-0.36,-0.23), vec2f(-0.23,0.36), vec2f(0.23,-0.36));
    // Shared rim keeps the previous early-out and penumbra width.
    // Four diagonal probes cover the interior on dense surface samples.
    // Sparse model vertices retain all sixteen offsets before interpolation.
    let inner = array<vec2f,4>(vec2f(0.41,0.35),vec2f(-0.41,-0.35),
                               vec2f(-0.35,0.41),vec2f(0.35,-0.41));
    let taps = select(16u,8u,compact);
    for (var i = 0u; i < taps; i++) {
        var offset = offsets[i];
        if compact && i >= 4u { offset = inner[i-4u]; }
        let p = offset * slope;
        let ray = dir + p.x*x + p.y*y;
        let len = length(ray);
        if dot(n,ray) > 0.0 && !trace_segment(start,ray/len,limit*len,flags).valid {
            count += 1.0;
        }
        if i == 3u && (count == 0.0 || count == 5.0) { return centre; }
    }
    return count / f32(taps + 1u);
}

// Test the cheap bounds before tracing. Only geometry between the
// receiver and this light can block it. A scale of one keeps the
// cottage prototype's linear fade. Longer tails fade smoothly to zero.
struct DirectLight { diffuse: vec3f, highlight: vec3f, partial: bool }

// A broad Blinn-Phong lobe tolerates the sparse normals on the original
// models. The light already includes incidence, attenuation and visibility.
fn sheen(n: vec3f, eye: vec3f, source: vec3f) -> f32 {
    let h = eye + source;
    if dot(eye,n) <= 0.0 || dot(h,h) < 1e-8 { return 0.0; }
    let c = clamp(dot(n,normalize(h)),0.0,1.0);
    // The narrow peak alone often falls between the sword's vertices.
    // Retain a broader shoulder as the camera moves off the reflection.
    let c2 = c*c;
    let c4 = c2*c2;
    let c8 = c4*c4;
    return 0.58*c2 + 1.02*c8*c8;
}

fn local_lighting(start: vec3f, normal: vec3f, primary: bool, surface: bool, eye: vec3f, spin: vec3f) -> DirectLight {
    var sum = DirectLight();
    if PROFILE && ((primary && frame.local.y == -4.) || (!primary && frame.local.y == -3.)) {
        return sum;
    }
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
        var visibility = 0.0;
        if primary && !(PROFILE && frame.local.y == -1.) {
            // The attenuation radius is much larger than the flame.
            visibility = disk_visibility(start,normal,delta/distance,distance-0.005,min(0.25,0.65/distance),true,surface,spin);
            sum.partial = sum.partial || (visibility > 0. && visibility < 1.);
        } else {
            visibility = select(1.0,0.0,occluded(start,delta/distance,distance-0.005));
        }
        let incident = source.colour.rgb * (facing / distance * scale * visibility);
        sum.diffuse += incident;
        if any(eye != vec3f(0.)) {
            sum.highlight += incident * sheen(normal,eye,delta/distance);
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
        // A moving blocker has no entry in the static paint buffer.
        if hit.caster || depth == limit { break; }
        let i = hit.first;
        let a = vertices[i].p.xyz;
        let n = normalize(cross(vertices[i+1u].p.xyz-a, vertices[i+2u].p.xyz-a));
        let face = select(-n,n,dot(n,dir)<0.0);
        start = start + hit.distance*dir + 0.005*face;
        weight *= reflectance(vertices[i].paint.rgb);
        var direct = local_lighting(start,face,false,false,vec3f(0.),vec3f(1.,0.,0.)).diffuse;
        let c = dot(face,frame.sun.xyz);
        if c > 0.0 && !occluded(start,frame.sun.xyz,10000.0) {
            direct += frame.direct.rgb*c;
        }
        light += weight * direct;
        random = hash_bits(random);
        dir = direction(face,f32(random & 65535u)*(6.2831853/65536.0),
                        (f32(random >> 16u)+0.5)/65536.0);
    }
    return vec4f(light,blocked);
}

// Cycle four independent patterns on eligible surfaces. Models and
// profiler draws keep their original sample sequences.
fn bounce(start: vec3f, n: vec3f, pixel: vec2f, surface: bool, temporal: bool) -> vec4f {
    let xy = vec2u(pixel);
    // Negative local.y encodes path count only in the indirect study.
    let reference = INDIRECT_STUDY && frame.local.y == -128.;
    let phase = select(0u,u32(frame.history.x),temporal);
    let seed = hash_bits((xy.x + xy.y*960u + phase*691200u) ^ select(0u,0xa78d659bu,reference));
    let rotation = f32(seed & 65535u) * (6.2831853/65536.0);
    let jitter = (f32(seed >> 16u)+0.5)/65536.0;
    var sum = vec4f(0);
    let four = (surface && frame.sun.w == 2.) || (PROFILE && frame.local.y == -6.);
    var paths = select(8u,4u,four);
    if INDIRECT_STUDY && frame.local.y < 0. { paths = u32(-frame.local.y); }
    for (var k = 0u; k < paths; k++) {
        let angle = rotation + f32(k)*2.3999632;
        let dir = direction(n,angle,(f32(k)+jitter)/f32(paths));
        sum += incoming(start,dir,seed+k);
    }
    return sum / f32(paths);
}

struct TraceSample {
    @location(0) light: vec4f,
    @location(1) geometry: vec4f,
}

struct Lighting { rgb: vec3f, before: f32, sign_z: f32, indirect: vec3f, highlight: vec3f, sun_visibility: f32, partial: bool }

fn lighting(start: vec3f, n: vec3f, sample_id: vec2f, surface: bool, eye: vec3f, spin: vec3f) -> Lighting {
    var partial = false;
    var highlight = vec3f(0.);
    var sun_visibility = 0.0;
    let cosine = dot(n, frame.sun.xyz);
    var depth = 1.0;
    var light = vec3f(0);
    var indirect = vec3f(0.);
    var floor_light = 0.0;
    if frame.sun.w > 0.5 {
        var paths = vec4f(0.);
        if !(PROFILE && frame.local.y == -5.) { paths = bounce(start,n,sample_id,surface,spin.z > 0. && frame.history.w > 0.); }
        floor_light = frame.local.z * (1.0 - frame.local.w * paths.w);
        indirect = paths.rgb;
        let lamps = local_lighting(start,n,true,surface,eye,spin);
        partial = lamps.partial;
        light = paths.rgb + lamps.diffuse;
        highlight = lamps.highlight;
    } else {
        light = frame.ambient.rgb;
    }
    if cosine > 0.0 {
        var visibility = 0.0;
        if PROFILE && frame.local.y == -7. {
            visibility = select(1.,0.,occluded(start,frame.sun.xyz,10000.0));
        } else {
            visibility = disk_visibility(start,n,frame.sun.xyz,10000.0,0.025,false,false,spin);
            partial = partial || (visibility > 0. && visibility < 1.);
        }
        sun_visibility = visibility;
        if visibility == 0.0 { depth = -depth; }
        let incident = frame.direct.rgb * (cosine * visibility);
        light += incident;
        if any(eye != vec3f(0.)) { highlight += incident * sheen(n,eye,frame.sun.xyz); }
    }
    let luma = vec3f(0.2126,0.7152,0.0722);
    let before = dot(light,luma);
    if floor_light > 0.0 {
        // Smooth minimum in linear light. At zero the lift equals the
        // floor. At twice the floor both the lift and its slope vanish.
        let gap = max(0.0, 1.0 - 0.5 * before / floor_light);
        let fill = vec3f(floor_light * gap * gap);
        light += fill;
        indirect += fill;
    }
    return Lighting(light, before, depth, indirect, highlight, sun_visibility, partial);
}

// Each point covers one texel. The alpha channel stores the packed
// normal index plus one. Empty entries clear to zero.
struct ModelPoint {
    @builtin(position) clip: vec4f,
    @location(0) position_key: vec4f,
    @location(1) normal_seed: vec4f,
}

@vertex
fn model_point(@builtin(vertex_index) i: u32, @location(0) p: vec4f,
               @location(1) n: vec4f) -> ModelPoint {
    // Each draw starts at its row's first vertex, even when two models
    // share every animation index. WebGPU's texture origin is top left.
    let x = (f32(i % 2048u) + 0.5) / 1024.0 - 1.0;
    let y = 1.0 - (f32(i / 2048u) + 0.5) / 256.0;
    return ModelPoint(vec4f(x, y, 0.0, 1.0), p, n);
}

@fragment
fn model_light(s: ModelPoint) -> @location(0) vec4f {
    // A door corner carries (-first grid column, u, v, normal key).
    // Preserve the key for vertex lookup and reconstruction diagnostics.
    // Fragment position y identifies the model row. Connor's packed
    // highlight seeds can also be negative, but only in row zero.
    if s.clip.y >= 256. && s.clip.y < 320. && s.normal_seed.w == -4. {
        let key = s.position_key.w;
        return vec4f(s.position_key.xyz, select(key, -key, frame.eye.w == 2.));
    }
    let n = normalize(s.normal_seed.xyz);
    // Offset from the skin and use a stable pattern across animation frames.
    let gear = s.normal_seed.w < 0.0;
    // A half-step selects the plate trial without changing the diffuse seed.
    let plate = gear && fract(-s.normal_seed.w) == 0.5;
    let seed = select(s.normal_seed.w, floor(-1.0 - s.normal_seed.w), gear);
    var eye = vec3f(0.);
    if gear { eye = normalize(frame.eye.xyz - s.position_key.xyz); }
    let result = lighting(s.position_key.xyz + 0.015*n, n, vec2f(seed, 0.0),false,eye,vec3f(1.,0.,0.));
    if gear && frame.eye.w != 2.0 && (plate || any(result.highlight > vec3f(0.0005))) {
        // Rgba32Float: keep the exact key, pack diffuse and highlight as
        // half floats per channel. Bias the upper half to avoid subnormal
        // or non-finite transport values. Negative signals a packed entry.
        let spec = 1.0 + min(result.highlight,vec3f(4.));
        var packed = vec3u(pack2x16float(vec2f(result.rgb.r,spec.r)),
                           pack2x16float(vec2f(result.rgb.g,spec.g)),
                           pack2x16float(vec2f(result.rgb.b,spec.b)));
        if plate {
            // Blue upper word below half(1) tags plate. Store all 18 possible
            // visibility counts and 9 bits of sqrt-encoded blue highlight.
            // Bias away from float subnormals and preserve diffuse blue.
            let count = u32(round(result.sun_visibility * 17.0));
            let blue = u32(round(sqrt(spec.b - 1.0) * 255.5));
            packed.b = (packed.b & 65535u) | ((4096u + count*512u + blue) << 16u);
        }
        return vec4f(-bitcast<vec3f>(packed),s.position_key.w);
    }
    // Mark the in-memory reconstruction diagnostic without changing the key.
    return vec4f(result.rgb, select(s.position_key.w, -s.position_key.w, frame.eye.w == 2.0));
}

// Plain Daventry water. Trace a single smooth reflection. Static surfaces
// have average paint, while moving blockers have geometry only.
fn reflected_light(start: vec3f, dir: vec3f) -> vec3f {
    let hit = trace(start, dir);
    if !hit.valid { return sky(dir); }
    if hit.caster { return vec3f(0.0); }
    let i = hit.first;
    let a = vertices[i].p.xyz;
    let n = normalize(cross(vertices[i+1u].p.xyz-a, vertices[i+2u].p.xyz-a));
    let face = select(-n, n, dot(n,dir) < 0.0);
    let point = start + hit.distance * dir + 0.005 * face;
    var light = frame.ambient.rgb * (0.5 + 0.5 * face.y);
    let c = dot(face, frame.sun.xyz);
    if c > 0.0 && !occluded(point,frame.sun.xyz,10000.0) {
        light += frame.direct.rgb * c;
    }
    return reflectance(vertices[i].paint.rgb) * light;
}

fn water_enabled(s: Surface) -> bool {
    // eye.w = 0 for pub measurements, 3 for the matte comparison.
    return s.paint.w < 0.0 && frame.sun.w > 0.5 && frame.eye.w != 0.0 && frame.eye.w != 3.0;
}

fn surface_lighting(s: Surface) -> Lighting {
    let start = s.p + 0.005*s.normal;
    var spin = vec3f(1.,0.,0.);
    if SMOOTH_SHADOWS && frame.sun.w > 0.5 && frame.eye.w != 0. && !water_enabled(s) {
        // Interleaved gradient noise distributes angles locally. No frame
        // index, history or new random rays are needed while standing still.
        let angle = 6.2831853*fract(52.9829189*fract(dot(floor(s.clip.xy),vec2f(0.06711056,0.00583715))));
        spin = vec3f(cos(angle),sin(angle),0.18);
    }
    var result = lighting(start, s.normal, s.clip.xy, true, vec3f(0.), spin);
    if water_enabled(s) {
        let incident = normalize(s.p - frame.eye.xyz);
        // Schlick approximation with water's normal-incidence reflectance.
        let grazing = 1.0 - clamp(-dot(incident, s.normal), 0.0, 1.0);
        let amount = 0.02 + 0.98 * grazing*grazing*grazing*grazing*grazing;
        let reflected = reflected_light(start, reflect(incident, s.normal));
        // The display multiplies by the animated texture. Compensate its
        // mean brightness, with a limit on gain for very dark textures.
        let mean = dot(s.paint.rgb, vec3f(0.2126,0.7152,0.0722));
        result.rgb = mix(result.rgb, reflected / max(0.125, mean), amount);
        result.indirect *= 1.0 - amount;
    }
    return result;
}

// Signed depth records direct occlusion even when the point receives bounce.
@fragment
fn illuminate(s: Surface) -> TraceSample {
    let result = surface_lighting(s);
    return surface_output(s,result);
}

struct StudySample {
    @location(0) light: vec4f,
    @location(1) geometry: vec4f,
    @location(2) indirect: vec4f,
}

@fragment
fn split_surface(s: Surface) -> StudySample {
    let result = surface_lighting(s);
    let surface = surface_output(s,result);
    // Only the live pipeline marks partially occluded dry surfaces.
    let dry = select(1.,-1.,SMOOTH_SHADOWS && result.partial);
    return StudySample(surface.light, surface.geometry, vec4f(result.indirect,select(dry,2.,water_enabled(s))));
}

fn surface_output(s: Surface, result: Lighting) -> TraceSample {
    let light = result.rgb;
    let before = result.before;
    let depth = result.sign_z / s.clip.w;
    let luma = vec3f(0.2126,0.7152,0.0722);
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
                                 (group+distant+ramp)*max(s.paint.w,0.)), vec4f(0.0));
    }
    return TraceSample(vec4f(light,depth), vec4f(s.normal, sign(depth) * s.clip.z));
}
