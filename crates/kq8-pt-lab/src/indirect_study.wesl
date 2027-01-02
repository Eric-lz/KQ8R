// The offline study keeps the original direct light. Only live draws
// supply negative tags for partial direct shadows.
@group(0) @binding(0) var light: texture_2d<f32>;
@group(0) @binding(1) var geometry: texture_2d<f32>;
@group(0) @binding(2) var indirect: texture_2d<f32>;
@group(0) @binding(3) var<storage,read_write> output_pixels: array<vec4f>;

@group(0) @binding(4) var filtered: texture_storage_2d<rgba16float,write>;

// Matches Frame in sunlight.wesl up to the last 5 vectors.
struct TemporalFrame {
    lighting: array<vec4f, 393>,
    previous_from_clip: mat4x4f,
    control: vec4f,
}
@group(0) @binding(5) var<uniform> frame: TemporalFrame;
@group(0) @binding(6) var<storage,read_write> history: array<vec4u>;

// Each pixel owns its current slot. Reprojection reads only older slots.
// Store the current spatial estimate before averaging, so even a missed
// rejection cannot propagate beyond three frames or trail through a pan.
fn accumulate(p: vec2i, size: vec2i, g: vec4f, current: vec3f, direct: vec3f, dry: bool) -> vec3f {
    let slot = i32(frame.control.x);
    let stride = size.x*size.y;
    let index = p.y*size.x + p.x;
    let brightness = dot(direct,vec3f(0.2126,0.7152,0.0722));
    let valid = dry && g.w != 0.;
    let own = slot*stride+index;
    let encoded = vec4u(pack2x16float(current.rg),pack2x16float(vec2f(current.b,brightness)),
        pack4x8snorm(vec4f(g.xyz,0.)),bitcast<u32>(select(0.,g.w,valid)));
    // A different ray pattern can look like a lighting change. Once the
    // camera has stayed still for a full cycle, compare like with like.
    // The old colour here only sets a confidence bit, never a blend input.
    var repeats = false;
    if frame.control.y >= 4. {
        let prior = history[own];
        repeats = all(encoded == (prior & vec4u(0xffffffffu,0xffffffffu,0xffffffu,0xffffffffu)));
    }
    if frame.control.w == 1. {
        history[own] = encoded | vec4u(0u,0u,select(0u,0x1000000u,repeats),0u);
    }
    if !valid || frame.control.y == 0. { return current; }

    var previous = index;
    var depth = g.w;
    let moving = frame.control.z != 0.;
    if moving {
        let centre = vec2f(p)+0.5;
        let ndc = (centre/vec2f(size)-0.5)*vec2f(2.,-2.);
        let clip = frame.previous_from_clip*vec4f(ndc,abs(g.w),1.);
        if clip.w <= 0. { return current; }
        let projected = (clip.xy/clip.w*vec2f(0.5,-0.5)+0.5)*vec2f(size);
        if any(projected < vec2f(0.)) || any(projected >= vec2f(size))
            || distance(centre,projected) > 8. { return current; }
        let q = vec2i(projected);
        previous = q.y*size.x + q.x;
        depth = sign(g.w)*clip.z/clip.w;
    }
    var sum = current;
    var count = 1.;
    for (var age=1; age<=min(3,i32(frame.control.y)); age++) {
        let h = history[((slot+4-age)%4)*stride+previous];
        let old_depth = bitcast<f32>(h.w);
        if abs(old_depth-depth) > 0.003*abs(depth)
            || dot(unpack4x8snorm(h.z).xyz,g.xyz) < 0.99 { break; }
        let pair = unpack2x16float(h.y);
        if abs(pair.y-brightness) > 0.006+0.06*abs(brightness) { break; }
        let old = vec3f(unpack2x16float(h.x),pair.x);
        repeats = repeats && (h.z >> 24u) != 0u;
        if !repeats && any(abs(old-current) > 0.012+0.35*min(old,current)) { break; }
        if moving { return mix(current,old,0.2); }
        sum += old;
        count += 1.;
    }
    return sum/count;
}

struct Spatial { bounce: vec3f, correction: vec3f, edge: f32 }

fn filter_pixel(p: vec2i, smooth_bounce: bool, temporal: bool, lamps: bool) -> Spatial {
    let size = vec2i(textureDimensions(light));
    let centre = textureLoad(geometry,p,0);
    let value = textureLoad(light,p,0).rgb;
    let centre_bounce = textureLoad(indirect,p,0);
    let base = centre_bounce.rgb;
    let partial = centre_bounce.w < 0.;
    let dry = abs(centre_bounce.w) == 1.;
    if !temporal && !smooth_bounce && !partial { return Spatial(base,vec3f(0.),0.); }
    let direct = value-base;
    var direct_sum = direct;
    var direct_weight = 1.;
    var sum = base;
    var weight = 1.0;
    var edge = 0.;
    // Animated lamps can invalidate older samples every frame. On dim
    // surfaces give the current frame more weight from matching neighbours.
    // Use direct light for the decision so a noisy bounce cannot select
    // its own blur strength. Water and the offline study stay unchanged.
    var dim = 0.;
    if temporal && dry && lamps {
        dim = 1.-smoothstep(0.04,0.16,dot(direct,vec3f(0.2126,0.7152,0.0722)));
    }
    let normal_radius = select(RADIUS,1,temporal && !smooth_bounce && !partial);
    // The round footprint contains 37 samples. The direct shadow filter
    // stays within its original 5 by 5 area, even in dim light.
    let radius = select(normal_radius,3,dim > 0.);
    for (var y = -radius; y <= radius; y++) {
        for (var x = -radius; x <= radius; x++) {
            if dim > 0. && x*x+y*y > 10 { continue; }
            let q = p + vec2i(x,y);
            if all(q == p) || any(q < vec2i(0)) || any(q >= size) { continue; }
            let sample = textureLoad(geometry,q,0);
            // Signed reverse depth also rejects the opposite shadow side.
            if centre.w == 0. || abs(sample.w-centre.w) > 0.02*abs(centre.w)
                || dot(sample.xyz,centre.xyz) < 0.995 {
                if abs(x) <= 1 && abs(y) <= 1 { edge = 1.; }
                continue;
            }
            // A flat bank can share the water plane.
            let neighbour = textureLoad(indirect,q,0);
            if abs(neighbour.w) != abs(centre_bounce.w) { continue; }
            let d2 = f32(x*x+y*y);
            let inside = abs(x)<=RADIUS && abs(y)<=RADIUS;
            let near = (smooth_bounce && inside) || (temporal && dry && abs(x)<=1 && abs(y)<=1);
            let w = mix(select(0.,exp(-0.5*d2),near),1./(1.+0.15*d2),dim);
            sum += w*neighbour.rgb;
            weight += w;
            if partial && inside {
                // Only the direct component. The colour texture and the
                // optional bounce blur never enter this average.
                let nearby = textureLoad(light,q,0).rgb-neighbour.rgb;
                let spatial = 1.0 / (1.0 + 0.15*f32(x*x+y*y));
                direct_sum += spatial*nearby;
                direct_weight += spatial;
            }
        }
    }
    return Spatial(sum/weight, direct_sum/direct_weight-direct, edge);
}

@compute @workgroup_size(8,8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let size = textureDimensions(light);
    if any(id.xy >= size) { return; }
    let p = vec2i(id.xy);
    let spatial = filter_pixel(p,true,false,false);
    let result = textureLoad(light,p,0).rgb + (spatial.bounce-textureLoad(indirect,p,0).rgb);
    output_pixels[id.y*size.x+id.x] = vec4f(result,spatial.edge);
}

// The offline study has no camera history bindings. Keep accumulation
// reachable only from live entry points and preserve signed depth.
fn display(p: vec2i, smooth_bounce: bool) {
    let size = vec2i(textureDimensions(light));
    if any(p >= size) { return; }
    let value = textureLoad(light,p,0);
    let base = textureLoad(indirect,p,0);
    let temporal = frame.control.w > 0.;
    let spatial = filter_pixel(p,smooth_bounce,temporal,frame.lighting[8].x > 0.);
    var bounce = spatial.bounce;
    if temporal {
        bounce = accumulate(p,size,textureLoad(geometry,p,0),bounce,value.rgb-base.rgb,abs(base.w)==1.);
    }
    textureStore(filtered,p,vec4f(value.rgb + (bounce-base.rgb) + spatial.correction,value.w));
}

@compute @workgroup_size(8,8)
fn live(@builtin(global_invocation_id) id: vec3u) {
    display(vec2i(id.xy),true);
}

@compute @workgroup_size(8,8)
fn shadows(@builtin(global_invocation_id) id: vec3u) {
    display(vec2i(id.xy),false);
}
