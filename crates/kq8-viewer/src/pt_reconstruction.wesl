// The trace uses the display camera's projection in a different raster grid.
// The raster depth is affine across a projected triangle, including at
// grazing angles. The perspective camera uses reverse Z, so this is
// proportional to reciprocal distance. Predict it at the lighting texel.
struct Receiver {
    pixel: vec2f,
    raster_depth: f32,
    slope: vec2f,
    normal: vec3f,
}

struct Reconstruction {
    rgb: vec3f,
    // 0: missing, 1: one tap, 2: filtered, 3: search ring.
    quality: u32,
    nearest_matches: bool,
}

fn receiver_matches(receiver: Receiver, texel: vec2i, sample: vec4f) -> bool {
    let offset = vec2f(texel) - receiver.pixel;
    let predicted = receiver.raster_depth + dot(receiver.slope, offset);
    // Allow raster rounding and small coordinate differences between terrain
    // cells and their parent triangle. Keep the tolerance in reciprocal depth.
    let tolerance = 0.0002 * (receiver.raster_depth + dot(abs(receiver.slope), abs(offset)));
    return sample.w != 0.0 && predicted > 0.0
        && abs(predicted - abs(sample.w)) <= tolerance
        && dot(receiver.normal, sample.xyz) > 0.995;
}

fn reconstruct(image: texture_2d<f32>, geometry: texture_2d<f32>, position: vec4f,
               eye_relative: vec3f, viewport: vec4f) -> Reconstruction {
    let size = vec2i(textureDimensions(geometry));
    let scale = vec2f(size) / viewport.zw;
    let pixel = (position.xy - viewport.xy) * scale - 0.5;
    let face = cross(dpdyFine(eye_relative), dpdxFine(eye_relative));
    let unit = face * inverseSqrt(max(dot(face, face), 1e-30));
    let normal = select(-unit, unit, dot(unit, -eye_relative) >= 0.0);
    let slope = vec2f(dpdxFine(position.z), dpdyFine(position.z)) / scale;
    let receiver = Receiver(pixel, position.z, slope, normal);
    let nearest = clamp(vec2i(floor(pixel + 0.5)), vec2i(0), size - 1);
    let centre = textureLoad(geometry, nearest, 0);
    let nearest_matches = receiver_matches(receiver, nearest, centre);
    // At matching resolutions the native texel already contains the answer.
    if nearest_matches && all(abs(pixel - vec2f(nearest)) < vec2f(0.0002)) {
        return Reconstruction(textureLoad(image, nearest, 0).rgb, 1u, true);
    }

    let base = vec2i(floor(pixel));
    let fraction = fract(pixel);
    var open = vec4f(0.0);
    var blocked = vec4f(0.0);
    var open_count = 0u;
    var blocked_count = 0u;
    var nearest_distance = 1e10;
    var nearest_blocked = false;
    for (var i = 0u; i < 4u; i++) {
        let offset = vec2i(i32(i & 1u), i32(i >> 1u));
        let texel = base + offset;
        let weight = (1.0 - abs(fraction.x - f32(offset.x)))
                   * (1.0 - abs(fraction.y - f32(offset.y)));
        if weight <= 0.0 || any(texel < vec2i(0)) || any(texel >= size) { continue; }
        var sample = centre;
        if any(texel != nearest) { sample = textureLoad(geometry, texel, 0); }
        if !receiver_matches(receiver, texel, sample) { continue; }
        let light = textureLoad(image, texel, 0).rgb;
        let d = dot(vec2f(texel) - pixel, vec2f(texel) - pixel);
        if d < nearest_distance {
            nearest_distance = d;
            nearest_blocked = sample.w < 0.0;
        }
        // Preserve the nearest compatible sample's direct-shadow side.
        if sample.w < 0.0 {
            blocked += vec4f(light * weight, weight);
            blocked_count++;
        } else {
            open += vec4f(light * weight, weight);
            open_count++;
        }
    }
    if nearest_distance < 1e10 {
        let sum = select(open, blocked, nearest_blocked);
        let count = select(open_count, blocked_count, nearest_blocked);
        return Reconstruction(sum.rgb / sum.w, min(count, 2u), nearest_matches);
    }

    // A silhouette can cover the whole bilinear footprint even though the
    // receiver is sampled just outside it. Use only the closest plane match.
    var found = vec2i(0);
    for (var y = -1; y <= 2; y++) {
        for (var x = -1; x <= 2; x++) {
            if x >= 0 && x <= 1 && y >= 0 && y <= 1 { continue; }
            let texel = base + vec2i(x, y);
            if any(texel < vec2i(0)) || any(texel >= size) { continue; }
            let offset = vec2f(texel) - pixel;
            let d = dot(offset, offset);
            if d < nearest_distance && receiver_matches(receiver, texel, textureLoad(geometry, texel, 0)) {
                nearest_distance = d;
                found = texel;
            }
        }
    }
    if nearest_distance < 1e10 {
        return Reconstruction(textureLoad(image, found, 0).rgb, 3u, nearest_matches);
    }
    return Reconstruction(vec3f(0.0), 0u, nearest_matches);
}

// Tags for in-memory diagnostic capture. Red identifies walls/terrain and
// grazing angles, green identifies the capture, and blue packs the decisions.
fn reconstruction_tag(image: texture_2d<f32>, position: vec4f, eye_relative: vec3f,
                      viewport: vec4f, result: Reconstruction, kind: u32,
                      original: vec3f, enhanced: vec3f) -> vec3f {
    let size = vec2i(textureDimensions(image));
    let uv = (position.xy - viewport.xy) / viewport.zw;
    let texel = clamp(vec2i(uv * vec2f(size)), vec2i(0), size - 1);
    let sample = textureLoad(image, texel, 0);
    let depth = 1.0 / position.w;
    let old_accepted = sample.a != 0.0 && abs(abs(sample.a) - depth) < max(0.05, depth * 0.005);
    let face = normalize(cross(dpdyFine(eye_relative), dpdxFine(eye_relative)));
    let grazing = abs(dot(face, normalize(eye_relative))) < 0.1391731; // sin(8 degrees)
    let category = kind + select(0u, 2u, grazing);
    let decisions = result.quality + select(0u, 4u, old_accepted)
                                   + select(0u, 8u, result.nearest_matches);
    let luma = vec3f(0.2126, 0.7152, 0.0722);
    let brighter_map = dot(original - enhanced, luma) > max(0.005, 0.2 * dot(enhanced, luma));
    return vec3f(f32(41u + 19u * category), select(197.0, 241.0, brighter_map),
                 f32(24u + 13u * decisions)) / 255.0;
}


// RGB is linear light arriving through the mist. W is the remaining
// visibility. Distance haze still reaches the scripted colour at its end.
struct FoggedSurface {
    rgb: vec3f,
    haze: f32,
}

fn surface_fog(volume: texture_3d<f32>, volume_sampler: sampler, position: vec4f, viewport: vec4f,
               lit: vec3f, d: f32, dy: f32, start: f32, base_h: f32, atmosphere: vec4f,
               opaque: bool) -> FoggedSurface {
    let hf = atmosphere.y;
    let roof_mask = smoothstep(-400.0, 1400.0, dy);
    let mid_bell = base_h * (1.0 - base_h) * 4.0;
    let h_cleared = clamp(base_h - roof_mask * (hf * 0.65) * mid_bell, 0.0, 1.0);
    // The shared buffer enables this only in traced view 4. Bevy binds a
    // single texel for a missing volume, so retain ordinary mist there.
    if atmosphere.z > 0.5 && opaque && all(textureDimensions(volume, 0) > vec3u(1u)) {
        let uv = (position.xy - viewport.xy) / viewport.zw;
        let slices = f32(textureDimensions(volume, 0).z);
        // Each slice stores the integral through its far boundary. Interpolate
        // the first interval from clear air and clamp past the final slice.
        let slice_end = clamp(d / 18000.0, 0.0, 1.0) * slices;
        let depth = (max(slice_end, 1.0) - 0.5) / slices;
        let sample = textureSampleLevel(volume, volume_sampler, vec3f(uv, depth), 0.0);
        let fog = mix(vec4f(0.0, 0.0, 0.0, 1.0), sample, min(slice_end, 1.0));
        return FoggedSurface(lit * fog.a + fog.rgb, h_cleared);
    }
    let mist_start = start * 0.35;
    let mist_end = max(start * 1.05, mist_start + 1.0);
    let mist_dist = smoothstep(mist_start, mist_end, d);
    let ground_mask = 1.0 - smoothstep(-1800.0, -100.0, dy);
    let early_mist = mist_dist * ground_mask * min(hf * 0.55, 0.50);
    return FoggedSurface(lit, clamp(h_cleared + early_mist * (1.0 - h_cleared), 0.0, 1.0));
}
