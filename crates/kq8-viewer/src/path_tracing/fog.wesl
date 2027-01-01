enable wgpu_ray_query;

// One thread follows one camera ray. Slice i stores the integral through
// (i + 1) / depth of the range, so surfaces can interpolate along the ray.
// Same position/core radius, colour/fade and reach/scale as sunlight.wesl.
struct LocalLight {
    position: vec4f,
    colour: vec4f,
    falloff: vec4f,
}

struct FootPath {
    start: vec4f, // xyz at the feet, strength after fading
    delta: vec4f, // xyz displacement, fraction of lifetime elapsed
}

struct Camera {
    world_from_clip: mat4x4<f32>,
    eye_and_range: vec4<f32>,
    // Width, height, inverse node spacing and simulation seconds.
    map_info: vec4<f32>,
    to_sun: vec4f,
    sunlight: vec4f,
    local: vec4f, // emitter count, density scale, ground mist enabled, path count
    air: vec4f, // linear RGB, density multiplier
    mist: vec4f, // linear RGB, density multiplier
    landscape: vec4f, // water and hollow weights, wind along X and Z
    shafts: vec4f, // linear shaft tint and indoor air weight
    near_mist: vec4f, // dry ground boost, fade start and end, spare
    vaults: array<vec4f, 5>,
    wake_min: vec4f,
    wake_max: vec4f,
    paths: array<FootPath, 18>,
    lights: array<LocalLight, 128>,
}

@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var volume: texture_storage_3d<rgba16float, write>;

// Row-major along game X,Y (Bevy X,-Z). Height values use Bevy units.
@group(0) @binding(2) var<storage, read> terrain: array<vec4f>;

// Four independent lattice values on the lower and upper faces of a cell.
fn lattice(keys: vec4u) -> vec4f {
    var n = (keys ^ (keys >> vec4u(16u))) * 0x7feb352du;
    n = (n ^ (n >> vec4u(15u))) * 0x846ca68bu;
    return vec4f(n ^ (n >> vec4u(16u))) * (1.0 / 4294967296.0);
}

fn noise(p: vec3f) -> f32 {
    let cell = bitcast<vec3u>(vec3i(floor(p)));
    let f = fract(p);
    let w = f * f * (3.0 - 2.0 * f);
    let key = cell.x + cell.y * 157u + cell.z * 113047u;
    let xy = vec4u(key) + vec4u(0u, 1u, 157u, 158u);
    let plane = mix(lattice(xy), lattice(xy + vec4u(113047u)), w.z);
    return mix(mix(plane.x, plane.y, w.x), mix(plane.z, plane.w, w.x), w.y);
}

// Interpolate shelter weights, never roof heights across an open doorway.
fn sample_node(index: u32, y: f32) -> vec4f {
    let node = terrain[index];
    let covered = node.w >= 0.0 && y < node.w;
    return vec4f(node.xyz, select(1.0, 0.0, covered));
}

// Return clearing and displaced mist separately. Rising banks spread
// sideways with age. Use the strongest step, so tight turns stay bounded.
fn wake_weights(p: vec3f, ripple: f32) -> vec2f {
    if any(p < camera.wake_min.xyz) || any(p > camera.wake_max.xyz) { return vec2f(0.0); }
    var core = 0.0;
    var bank = 0.0;
    for (var i = 0u; i < u32(camera.local.w); i++) {
        let path = camera.paths[i];
        let offset = p - path.start.xyz;
        let axis = path.delta.xz;
        let t = clamp(dot(offset.xz, axis) / dot(axis, axis), 0.0, 1.0);
        let d = offset - t * path.delta.xyz;
        let vertical = smoothstep(-2.0, 0.0, d.y) * (1.0 - smoothstep(3.5, 8.0, d.y));
        let weight = path.start.w * vertical;
        let radius = length(d.xz);
        core = max(core, weight * (1.0 - smoothstep(2.4, 5.6, radius)));
        // Taper along the direction of travel so the newest step never
        // draws a ring ahead of Connor, or across the cleared path.
        let along = abs(dot(d.xz, normalize(axis)));
        let spread = 5.4 + 3.6 * path.delta.w + ripple;
        let crest = 1.0 - smoothstep(0.5, 3.0, abs(radius - spread));
        bank = max(bank, weight * crest * (1.0 - smoothstep(1.0, 4.0, along)));
    }
    return vec2f(core, bank * (1.0 - core));
}

// Separate thin air from ground mist so the latter can be brighter and denser.
fn density_at(p: vec3f, distance: f32) -> vec2f {
    let grid = vec2f(p.x, -p.z) * camera.map_info.z;
    let last = camera.map_info.xy - 1.0;
    if any(grid < vec2f(0.0)) || any(grid > last) { return vec2f(0.0); }
    let origin = min(floor(grid), last - 1.0);
    let f = grid - origin;
    let width = u32(camera.map_info.x);
    let i = u32(origin.x) + width * u32(origin.y);
    let a = mix(sample_node(i, p.y), sample_node(i + 1u, p.y), f.x);
    let b = mix(sample_node(i + width, p.y), sample_node(i + width + 1u, p.y), f.x);
    let land = mix(a, b, f.y);
    let h = p.y - land.x;
    let exposure = mix(land.w, 1.0, camera.shafts.w);
    if h < 0.0 || exposure == 0.0 { return vec2f(0.0); }

    // The tallest wisps fade out just below first-person eye height.
    let near = smoothstep(12.0, 56.0, distance);
    // Shorter sight lines in enclosed rooms. Only thin air survives a roof.
    let indoor = camera.shafts.w;
    let air = 0.00094 * camera.air.w * smoothstep(20.0 - 16.0 * indoor, 85.0 - 57.0 * indoor, distance);
    var mist = 0.0;
    if camera.local.z > 0.0 && h < 11.8 && land.w > 0.0 {
        let wind = vec3f(camera.landscape.z, 0.0, camera.landscape.w) * camera.map_info.w;
        let broad = noise((p - wind) * vec3f(0.019, 0.065, 0.019));
        let middle = noise((p - wind * 1.15) * vec3f(0.052, 0.16, 0.052));
        let fine = noise((p - wind * 1.34) * vec3f(0.128, 0.25, 0.128));
        let cloud = smoothstep(0.31, 0.63, 0.50 * broad + 0.34 * middle + 0.16 * fine);
        // Raise the dense core of occasional patches to chest level.
        let crest = smoothstep(0.52, 0.98, cloud);
        let low = 1.0 - smoothstep(3.0 + 4.0 * crest, 7.5 + 4.3 * crest, h);
        let pooling = 1.0 + camera.landscape.x * land.y + camera.landscape.y * land.z;
        mist = (0.00105 + 0.00525 * cloud) * low * pooling * camera.mist.w;
        if camera.near_mist.x > 0.0 {
            let fade = 1.0 - smoothstep(camera.near_mist.y, camera.near_mist.z, distance);
            mist *= 1.0 + camera.near_mist.x * (1.0 - land.y) * fade;
        }
        if camera.local.w > 0.0 {
            let wake = wake_weights(p, (fine + middle - 1.0) * 1.4);
            // The usual fade near the camera hides most of a short wake.
            // Keep it on the undisturbed air and use a shorter fade only
            // on the two narrow banks. Retain terrain, shelter and density.
            let disturbed = mist * (1.0 - 0.96 * wake.x);
            let bank = (0.00225 + 2.1 * mist) * wake.y * smoothstep(6.0, 24.0, distance);
            return vec2f(air * near * exposure, (disturbed * near + bank) * land.w) * camera.local.y;
        }
    }
    return vec2f(air, mist) * near * vec2f(exposure, land.w) * camera.local.y;
}

@group(1) @binding(0) var world: acceleration_structure;

fn unblocked(p: vec3f, direction: vec3f, limit: f32) -> bool {
    var q: ray_query;
    // All six caster groups, stop at the first opaque hit.
    rayQueryInitialize(&q, world, RayDesc(4u, 255u, 0.001, limit, p, direction));
    _ = rayQueryProceed(&q);
    return rayQueryGetCommittedIntersection(&q).kind == 0u;
}

// Henyey-Greenstein relative to uniform scattering. A modest forward
// preference makes shafts brighter toward the sun without a white halo.
fn shaft_light(ray: vec3f) -> vec3f {
    let g = 0.42;
    let cosine = clamp(dot(ray, camera.to_sun.xyz), -1.0, 1.0);
    let d = 1.0 + g * g - 2.0 * g * cosine;
    let phase = (1.0 - g * g) / (d * sqrt(d));
    return camera.sunlight.rgb * camera.shafts.rgb * phase;
}

// The castle is sealed. Project soft pools from just inside the vaults.
// Stop the shadow ray at the source so the roof above cannot block it.
fn shaft_visibility(p: vec3f) -> f32 {
    let dir = camera.to_sun.xyz;
    var limit = 10000.0;
    var weight = 1.0;
    if camera.vaults[0].w > 0.0 {
        weight = 0.0;
        for (var i = 0u; i < 5u; i++) {
            let v = camera.vaults[i];
            let t = (v.z - p.y) / max(dir.y, 0.001);
            if t <= 0.01 { continue; }
            let offset = (p.xz + dir.xz * t - v.xy) / v.w;
            let r2 = dot(offset, offset);
            if r2 < 1.0 {
                weight = (1.0 - smoothstep(0.10, 1.0, r2)) * smoothstep(0.01, 4.0, t);
                limit = t;
                break;
            }
        }
        if weight == 0.0 { return 0.0; }
    }
    return select(0.0, weight, unblocked(p, dir, limit));
}

fn local_light(p: vec3f) -> vec3f {
    var incident = vec3f(0.0);
    for (var i = 0u; i < u32(camera.local.x); i++) {
        let light = camera.lights[i];
        let offset = light.position.xyz - p;
        let squared = dot(offset, offset);
        let reach = light.falloff.x;
        if squared >= reach * reach { continue; }

        // Match the surface light's core and extended falloff. Mist can
        // receive light from any direction, including behind the viewer.
        let distance = sqrt(squared);
        let radius = light.position.w;
        let fade = light.colour.w;
        let d = max(0.0, distance - radius);
        var scale = 1.0 - d / fade;
        if reach > radius + fade {
            let x = d / (reach - radius);
            let edge = 1.0 - x * x;
            let r = d / light.falloff.y;
            scale = edge * edge / (1.0 + r * r);
        }
        // Stop before the emitter. Geometry beyond the flame cannot block it.
        if distance > 0.01 && !unblocked(p, offset / distance, distance - 0.005) {
            continue;
        }
        incident += light.colour.rgb * scale;
    }
    // Roll off overlapping sources together to retain their colour ratios.
    let peak = max(incident.r, max(incident.g, incident.b));
    return incident * (0.32 / (1.0 + 0.32 * peak));
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(volume);
    if any(id.xy >= size.xy) {
        return;
    }

    // Bevy uses reverse Z. Use an interior depth to avoid subtracting
    // nearly equal positions at the eye or dividing by zero at infinity.
    let uv = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(size.xy);
    let ndc = vec2<f32>(2.0 * uv.x - 1.0, 1.0 - 2.0 * uv.y);
    let point = camera.world_from_clip * vec4<f32>(ndc, 0.005, 1.0);
    let eye = camera.eye_and_range.xyz;
    let ray = normalize(point.xyz / point.w - eye);
    let sun = shaft_light(ray);
    let step_length = camera.eye_and_range.w / f32(size.z);

    var transmission = 1.0;
    var scattered = vec3f(0.0);
    var mist_depth = 0.0;
    for (var i = 0u; i < size.z; i++) {
        let distance = (f32(i) + 0.5) * step_length;
        let p = eye + ray * distance;
        let depth = density_at(p, distance) * step_length;
        // Long, low views across water can cross many dense patches. Ease
        // the extra extinction toward a limit while keeping short paths vivid.
        let remaining = max(0.0, 1.0 - mist_depth / 0.42);
        let mist = depth.y * remaining;
        mist_depth += mist;
        let total = depth.x + mist;
        let through = exp(-total);
        var tint = mix(camera.air.rgb, camera.mist.rgb, mist / max(total, 1e-8));
        if total > 0.0 {
            if any(sun > vec3f(0.0)) {
                tint += sun * shaft_visibility(p);
            }
            if camera.local.x > 0.0 {
                tint += local_light(p);
            }
        }
        scattered += transmission * (1.0 - through) * tint;
        transmission *= through;
        textureStore(volume, vec3<u32>(id.xy, i), vec4<f32>(scattered, transmission));
    }
}
