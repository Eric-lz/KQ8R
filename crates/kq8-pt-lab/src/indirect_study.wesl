// Shared by live lighting and the study. Keep the centre's direct
// light, even when neighbouring pixels share a plane but see other lamps.
@group(0) @binding(0) var light: texture_2d<f32>;
@group(0) @binding(1) var geometry: texture_2d<f32>;
@group(0) @binding(2) var indirect: texture_2d<f32>;
@group(0) @binding(3) var<storage,read_write> output_pixels: array<vec4f>;

@group(0) @binding(4) var filtered: texture_storage_2d<rgba16float,write>;

fn filter_pixel(p: vec2i) -> vec4f {
    let size = vec2i(textureDimensions(light));
    let centre = textureLoad(geometry,p,0);
    let value = textureLoad(light,p,0).rgb;
    let centre_bounce = textureLoad(indirect,p,0);
    let base = centre_bounce.rgb;
    var sum = base;
    var weight = 1.0;
    var edge = 0.;
    for (var y = -RADIUS; y <= RADIUS; y++) {
        for (var x = -RADIUS; x <= RADIUS; x++) {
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
            if neighbour.w != centre_bounce.w { continue; }
            let w = exp(-0.5*f32(x*x+y*y));
            sum += w*neighbour.rgb;
            weight += w;
        }
    }
    return vec4f(value + (sum/weight-base),edge);
}

@compute @workgroup_size(8,8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let size = textureDimensions(light);
    if any(id.xy >= size) { return; }
    output_pixels[id.y*size.x+id.x] = filter_pixel(vec2i(id.xy));
}

// The viewer requires the original signed depth in alpha, not the
// study's edge counter. The output is separate from all sampled inputs.
@compute @workgroup_size(8,8)
fn live(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= textureDimensions(light)) { return; }
    let p = vec2i(id.xy);
    let depth = textureLoad(light,p,0).w;
    textureStore(filtered,p,vec4f(filter_pixel(p).rgb,depth));
}
