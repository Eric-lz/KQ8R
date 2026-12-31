// The ground (surface, floor view, flowing squares) with its own haze
// (M1 step 6e, docs/DESIGN.md; rules: docs/behaviour/object-lighting.md,
// rule numbers are that note's). Used by `ground_haze.rs`.
//
// Colour = base colour x texture x the light map (M1 7e-0): the shown map
// is one picture, one texel per map point, looked up per pixel from the
// world position with bilinear filtering (terrain-lighting.md rules 7,
// 10, 11; object-lighting.md rule 13), then the F7 mode.
//
// Haze per corner (rule 27): 0.01 nearer than the start, rising in a
// straight line to 0.99 at visibleDistance, 0.99 beyond; the card blends
// it across the triangle. Plain blend on screen colours (rule 23). The
// ground ends at visibleDistance (rule 28): the corners' distances are
// blended across the triangle too and every point past visibleDistance is
// left out, so a triangle that crosses it is cut there. This is the
// original's cut (rule 28, traced 2026-10-17): along each edge at
// t = (visibleDistance - d1) / (d2 - d1), everything else blended with t;
// inside the triangle the cut is the straight line between those points.

import package::pt_reconstruction::{reconstruct, reconstruction_tag};

import bevy_pbr::render::{
    mesh_functions,
    forward_io::{Vertex, decompress_vertex},
    view_transformations::position_world_to_clip,
    mesh_view_bindings::view,
};

struct Settings {
    // Linear colour (white for textures), alpha = opacity.
    base_colour: vec4<f32>,
    // 1 if `colour_texture` holds the texture, 0 for a plain colour.
    textured: u32,
    // Game units per Bevy unit.
    game_units: f32,
    surface_view: u32,
    // F7: 0 = x1, 1 = x2 (doubled, capped), 2 = off (full brightness).
    light_mode: u32,
    // 1 / the map's point spacing (world units), its side in points.
    light_inv_spacing: f32,
    light_side: f32,
};

// Shared world haze buffer (`object_light.rs::HazeBuffer`).
struct HazeParams {
    // x = object/building haze_start, y = haze_end, z = ground_start, w = visible_distance.
    distances: vec4<f32>,
    // rgb = haze screen colour (0..1, rule 23), w > 0.5 = haze_on (F8).
    colour_on: vec4<f32>,
    // x = brightness factor (0.3..1.7, default 1.0; object-lighting.md rule 17), y = per-pixel fog slope (0 for Original).
    // z = scenery slope, w = scenery drawing limit.
    brightness: vec4<f32>,
    sky: vec4<f32>,
    // x = curve power (1.0 linear), y = height fog strength (0.0 off), z/w unused.
    atmosphere: vec4<f32>,
};

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> settings: Settings;
@group(constants::MATERIAL_BIND_GROUP) @binding(6) var sun_image: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(7) var sun_geometry: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var colour_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var colour_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var light_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var light_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(5) var<storage, read> haze_params: HazeParams;

struct GroundVertex {
    @builtin(position) position: vec4<f32>,
    @location(4) eye_relative: vec3f,
    @location(0) uv: vec2<f32>,
    @location(1) world: vec3<f32>,
    // This corner's haze (rule 27) and distance in game units (rule 28).
    @location(2) haze: f32,
    @location(3) distance: f32,
};

@vertex
fn vertex(vertex_in: Vertex) -> GroundVertex {
    let v = decompress_vertex(vertex_in, vertex_in.instance_index);
    let world_from_local = mesh_functions::get_world_from_local(vertex_in.instance_index);
    let world_position = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(v.position, 1.0));
    var distance = 0.0;
    var haze = 0.01;
    if haze_params.brightness.y == 0.0 {
        distance = length(world_position.xyz - view.world_position) * settings.game_units;
        let haze_start = haze_params.distances.z;
        let visible_distance = haze_params.distances.w;
        // Rule 27: 0.01 + (d - start) / (1.02 x (visible - start)), capped 0.99.
        if distance >= haze_start {
            let span = 1.02 * max(visible_distance - haze_start, 0.001);
            haze = min(0.01 + (distance - haze_start) / span, 0.99);
        }
    }
    var out: GroundVertex;
    out.position = position_world_to_clip(world_position.xyz);
    out.uv = v.uv;
    // Bevy (x, y, z) = game (x, z, -y) / 100.
    out.world = world_position.xyz;
    out.eye_relative = world_position.xyz - view.world_position;
    out.haze = haze;
    out.distance = distance;
    return out;
}

// The sRGB curve: a screen colour (0..1) to Bevy's linear colour.
fn screen_to_linear(c: vec3<f32>) -> vec3<f32> {
    let low = c / 12.92;
    let high = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(high, low, c <= vec3<f32>(0.04045));
}

// And back: Bevy's linear colour to a screen colour (0..1).
fn linear_to_screen(c: vec3<f32>) -> vec3<f32> {
    let low = c * 12.92;
    let high = 1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(high, low, c <= vec3<f32>(0.0031308));
}

// Rule 23: the card blends the final colour towards the haze colour by h,
// on screen colours (gamma 1.0). `lit` is linear, `haze` a screen colour.
fn haze_blend(lit: vec3<f32>, haze: vec3<f32>, h: f32) -> vec3<f32> {
    return screen_to_linear(mix(linear_to_screen(lit), haze, h));
}

// Rule 17 & 32: scale screen colour by brightness, preserving hue past 1.0.
fn apply_brightness(c: vec3<f32>, factor: f32) -> vec3<f32> {
    if abs(factor - 1.0) < 1e-4 {
        return c;
    }
    var s = linear_to_screen(max(c, vec3<f32>(0.0))) * factor;
    let peak = max(s.r, max(s.g, s.b));
    if peak > 1.0 {
        s = s / peak;
    }
    return screen_to_linear(s);
}

// The light map at a world point (game x, y): channel / 15 per colour,
// bilinear between the map's points (texel (i, j) = point (i, j)).
fn ground_light(xy: vec2<f32>) -> vec3<f32> {
    let uv = (xy * settings.light_inv_spacing + vec2<f32>(0.5)) / settings.light_side;
    let raw = textureSample(light_texture, light_sampler, uv).rgb;
    if settings.light_mode == 1u {
        return min(raw * 2.0, vec3<f32>(1.0));
    } else if settings.light_mode == 2u {
        return vec3<f32>(1.0);
    }
    return raw;
}

// The same sun space as shadow_map.rs: layers 0..3 hold caster depths per
// depth-peeled building band, layers 3..6 hold building occluder depths.
// Four depth comparisons soften the silhouette.
@group(constants::MATERIAL_BIND_GROUP) @binding(8) var sun_map: texture_depth_2d_array;
@group(constants::MATERIAL_BIND_GROUP) @binding(9) var<storage, read> sun_rows: array<vec4<f32>, 3>;

fn texel_shaded(coord: vec2<i32>, dims: vec2<i32>, qz: f32, receiver_eps: f32, bias: f32) -> f32 {
    let c = clamp(coord, vec2<i32>(0), dims - vec2<i32>(1));
    var caster_depth = 1.0;
    if qz <= textureLoad(sun_map, c, 3, 0) + receiver_eps {
        caster_depth = textureLoad(sun_map, c, 0, 0);
    } else if qz <= textureLoad(sun_map, c, 4, 0) + receiver_eps {
        caster_depth = textureLoad(sun_map, c, 1, 0);
    } else if qz <= textureLoad(sun_map, c, 5, 0) + receiver_eps {
        caster_depth = textureLoad(sun_map, c, 2, 0);
    } else {
        return 0.0;
    }
    return step(caster_depth + bias, qz);
}

fn sun_factor(world: vec3<f32>) -> f32 {
    if length(sun_rows[2].xyz) < 1.0e-12 {
        return 1.0;
    }
    let p = vec4<f32>(vec3<f32>(world.x, -world.z, world.y) * settings.game_units, 1.0);
    let q = vec3<f32>(dot(sun_rows[0], p), dot(sun_rows[1], p), dot(sun_rows[2], p));
    let edge = max(abs(q.x), abs(q.y));
    if q.z <= 0.0 || q.z >= 1.0 || edge >= 0.995 {
        return 1.0;
    }
    let dims = vec2<i32>(textureDimensions(sun_map));
    let uv = q.xy * vec2<f32>(0.5, -0.5) + vec2<f32>(0.5);
    let pixel = uv * vec2<f32>(dims) - vec2<f32>(0.5);
    let a = vec2<i32>(floor(pixel));
    let t = fract(pixel);
    let receiver_eps = 0.0015;
    let bias = 0.00005;
    let shaded = vec4<f32>(
        texel_shaded(a, dims, q.z, receiver_eps, bias),
        texel_shaded(a + vec2<i32>(1, 0), dims, q.z, receiver_eps, bias),
        texel_shaded(a + vec2<i32>(0, 1), dims, q.z, receiver_eps, bias),
        texel_shaded(a + vec2<i32>(1, 1), dims, q.z, receiver_eps, bias));
    let coverage = mix(mix(shaded.x, shaded.y, t.x), mix(shaded.z, shaded.w, t.x), t.y);
    // 0.27 in linear light is about 55% brightness on screen.
    return 1.0 - 0.73 * coverage * (1.0 - smoothstep(0.8, 0.995, edge));
}

@fragment
fn fragment(in: GroundVertex) -> @location(0) vec4<f32> {
    // STAND-IN (M1 4c): the multiply is meant on the colour as shown on
    // screen, so the light goes through the sRGB curve first.
    var colour = settings.base_colour;
    if settings.textured == 1u {
        colour = colour * textureSample(colour_texture, colour_sampler, in.uv);
    }
    // Read the surface before any map, haze or brightness adjustment.
    if settings.surface_view != 0u && settings.surface_view < 4u {
        // Screen Y increases downwards. Face the geometric normal towards
        // the eye for two-sided walls. Derivatives must precede discard.
        let face = cross(dpdy(in.world), dpdx(in.world));
        let unit = face * inverseSqrt(max(dot(face, face), 1e-30));
        let normal = select(-unit, unit, dot(unit, view.world_position - in.world) >= 0.0);
        if haze_params.colour_on.w > 0.5 && in.distance > haze_params.distances.w {
            discard;
        }
        if settings.surface_view == 2u {
            return vec4<f32>(normal * 0.5 + 0.5, colour.a);
        }
        if settings.surface_view == 3u {
            // Repeat every 10 metres to keep large coordinates readable.
            return vec4<f32>(fract(in.world * 0.1), colour.a);
        }
        return colour;
    }
    let xy = vec2<f32>(in.world.x, -in.world.z) * settings.game_units;
    var lit = colour.rgb * screen_to_linear(ground_light(xy)) * sun_factor(in.world);
    if settings.surface_view >= 4u && settings.light_mode != 2u {
        let sun = reconstruct(sun_image, sun_geometry, in.position, in.eye_relative, view.viewport);
        var factor = sun.rgb;
        if settings.light_mode == 1u {
            factor = screen_to_linear(min(linear_to_screen(factor) * 2.0, vec3f(1.0)));
        }
        let enhanced = colour.rgb * factor;
        if settings.surface_view == 5u {
            let tag = reconstruction_tag(sun_image, in.position, in.eye_relative, view.viewport, sun, 1u, lit, enhanced);
            if haze_params.colour_on.w > 0.5 && in.distance > haze_params.distances.w { discard; }
            return vec4f(screen_to_linear(tag), colour.a);
        }
        if sun.quality != 0u {
            lit = enhanced;
        }
    }
    colour = vec4<f32>(lit, colour.a);
    if haze_params.colour_on.w > 0.5 {
        var h = in.haze;
        var fog_colour = haze_params.colour_on.rgb;
        var d = in.distance;
        if haze_params.brightness.y > 0.0 {
            d = length(in.world - view.world_position) * settings.game_units;
            let t = clamp((d - haze_params.distances.x) * haze_params.brightness.z, 0.0, 1.0);
            let curve = max(haze_params.atmosphere.x, 0.01);
            let base_h = smoothstep(0.0, 1.0, select(0.0, pow(t, curve), t > 0.0));
            let dy = (in.world.y - view.world_position.y) * settings.game_units;
            let hf = haze_params.atmosphere.y;
            let mist_start = haze_params.distances.x * 0.35;
            let mist_end = max(haze_params.distances.x * 1.05, mist_start + 1.0);
            let mist_dist = smoothstep(mist_start, mist_end, d);
            let ground_mask = 1.0 - smoothstep(-1800.0, -100.0, dy);
            let roof_mask = smoothstep(-400.0, 1400.0, dy);
            let mid_bell = base_h * (1.0 - base_h) * 4.0;
            let h_cleared = clamp(base_h - roof_mask * (hf * 0.65) * mid_bell, 0.0, 1.0);
            let early_mist = mist_dist * ground_mask * min(hf * 0.55, 0.50);
            h = clamp(h_cleared + early_mist * (1.0 - h_cleared), 0.0, 1.0);
            fog_colour = mix(fog_colour, haze_params.sky.rgb, smoothstep(0.85, 1.0, h));
        }
        if d > select(haze_params.distances.w, haze_params.brightness.w, haze_params.brightness.y > 0.0) {
            discard; // rule 28
        }
        colour = vec4<f32>(haze_blend(colour.rgb, fog_colour, h), colour.a);
    }
    return vec4<f32>(apply_brightness(colour.rgb, haze_params.brightness.x), colour.a);
}
