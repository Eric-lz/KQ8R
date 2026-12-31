// Building walls lit by their `.dil` light maps (M1 step 5c,
// docs/DESIGN.md; rules: docs/behaviour/object-lighting.md, rule numbers
// are that note's). Used by `building_light.rs`.
//
// Colour = wall texture x light map colour (channel / 15, blended
// bilinearly between light texels by the sampler), no doubling, no sun or
// ambient (rules 13, 14, 16).
//
// Haze per wall surface (M1 step 6f, rule 29): one value for the whole
// surface, from the distance of its nearest corner to the camera, with
// the objects' numbers (rule 19): 0.01 nearer than the start, (d - start)
// / (end - start) after. Then times the surface's factor (M1 7d, rule 16:
// 0.04 per point light that lights it). At 0.99 or more the surface is left
// out, unless the building has b_hazeSolid (then it is drawn at 0.99).
// Blended on screen colours (rule 23).

import package::pt_reconstruction::{reconstruct, reconstruction_tag};

import bevy_pbr::render::{
    mesh_functions,
    view_transformations::position_world_to_clip,
    mesh_view_bindings::view,
};

struct Settings {
    // Linear colour (white for textures), alpha = opacity.
    base_colour: vec4<f32>,
    // 0 = x1, 1 = x2 (doubled, capped), 2 = off (full brightness).
    mode: u32,
    // 1 if `colour_texture` holds the texture, 0 for a plain colour.
    textured: u32,
    // The building's b_hazeSolid (rule 29).
    haze_solid: u32,
    // Game units per Bevy unit.
    game_units: f32,
    surface_view: u32,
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
@group(constants::MATERIAL_BIND_GROUP) @binding(10) var sun_image: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(11) var sun_geometry: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var colour_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var colour_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var light_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var light_sampler: sampler;
// Every surface's corners, Bevy model space (`WallCorners`).
@group(constants::MATERIAL_BIND_GROUP) @binding(5) var<storage, read> corners: array<vec4<f32>>;
// Each surface's haze factor (rule 16), by surface index.
@group(constants::MATERIAL_BIND_GROUP) @binding(6) var<storage, read> factors: array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(7) var<storage, read> haze_params: HazeParams;

// The mesh data the wall shader reads (`BuildingMaterial::specialize`).
struct WallIn {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) uv_b: vec2<f32>,
    // This corner's surface: its first corner and corner count in
    // `corners`, and its index (for `factors`).
    @location(8) surface: vec3<u32>,
};

struct WallVertex {
    @location(3) world: vec3<f32>,
    @builtin(position) position: vec4<f32>,
    @location(4) eye_relative: vec3f,
    @location(5) world_normal: vec3<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) light_uv: vec2<f32>,
    // The surface's haze (rule 29); above 1 = left out.
    @location(2) @interpolate(flat) haze: f32,
};

@vertex
fn vertex(vertex_in: WallIn) -> WallVertex {
    let world_from_local = mesh_functions::get_world_from_local(vertex_in.instance_index);
    let world_position = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(vertex_in.position, 1.0));
    let world_normal = (world_from_local * vec4<f32>(vertex_in.normal, 0.0)).xyz;
    var haze = 0.01;
    if haze_params.brightness.y == 0.0 {
        // Rule 29: the surface's nearest corner to the camera.
        var nearest = 1.0e30;
        for (var i: u32 = 0u; i < vertex_in.surface.y; i++) {
            let corner = mesh_functions::mesh_position_local_to_world(world_from_local, corners[vertex_in.surface.x + i]);
            nearest = min(nearest, length(corner.xyz - view.world_position));
        }
        let distance = nearest * settings.game_units;
        let haze_start = haze_params.distances.x;
        let haze_end = haze_params.distances.y;
        if distance >= haze_start {
            haze = (distance - haze_start) / max(haze_end - haze_start, 0.001);
        }
        // Rule 29: past 1 the haze is 0.99. Rule 16: then x 0.04 per point
        // light, before the 0.99 test.
        if haze > 1.0 {
            haze = 0.99;
        }
        haze = haze * factors[vertex_in.surface.z];
        if haze >= 0.99 {
            // Left out, unless b_hazeSolid: then drawn at 0.99.
            haze = select(2.0, 0.99, settings.haze_solid == 1u);
        }
    }
    var out: WallVertex;
    out.world_normal = world_normal;
    out.position = position_world_to_clip(world_position.xyz);
    out.uv = vertex_in.uv;
    out.light_uv = vertex_in.uv_b;
    out.world = world_position.xyz;
    out.eye_relative = world_position.xyz - view.world_position;
    out.haze = haze;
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

fn sun_factor(world: vec3<f32>, world_normal: vec3<f32>) -> f32 {
    let sun_len = length(sun_rows[2].xyz);
    if sun_len < 1.0e-12 {
        return 1.0;
    }
    let n_len = length(world_normal);
    if n_len < 1.0e-4 {
        return 1.0;
    }
    // Convert Bevy world normal (x, y, z) to game space (x, -z, y).
    let n_game = vec3<f32>(world_normal.x, -world_normal.z, world_normal.y) / n_len;
    let sun_dir = sun_rows[2].xyz / sun_len;
    // sun_dir points from sun toward receiver, so sunlit faces have -dot(n, sun_dir) > 0.
    let facing = -dot(n_game, sun_dir);
    if facing <= 0.0 {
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
    // Slope-scaled tolerances prevent layer flipping and striping on grazing walls.
    let texel_ndc = 0.5 / max(f32(dims.x), 1.0);
    let receiver_eps = 0.0005 + 1.5 * texel_ndc / max(facing, 0.15);
    let bias = 0.00005 + 0.0002 * (1.0 - facing);
    let shaded = vec4<f32>(
        texel_shaded(a, dims, q.z, receiver_eps, bias),
        texel_shaded(a + vec2<i32>(1, 0), dims, q.z, receiver_eps, bias),
        texel_shaded(a + vec2<i32>(0, 1), dims, q.z, receiver_eps, bias),
        texel_shaded(a + vec2<i32>(1, 1), dims, q.z, receiver_eps, bias));
    let coverage = mix(mix(shaded.x, shaded.y, t.x), mix(shaded.z, shaded.w, t.x), t.y);
    let slope_fade = smoothstep(0.0, 0.15, facing);
    // 0.27 in linear light is about 55% brightness on screen.
    return 1.0 - 0.73 * coverage * slope_fade * (1.0 - smoothstep(0.8, 0.995, edge));
}

@fragment
fn fragment(in: WallVertex) -> @location(0) vec4<f32> {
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
        if haze_params.colour_on.w > 0.5 && in.haze > 1.0 {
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
    // The light image holds channel x 17 as plain values: channel / 15.
    var light = textureSample(light_texture, light_sampler, in.light_uv).rgb;
    if settings.mode == 1u {
        light = min(light * 2.0, vec3<f32>(1.0));
    } else if settings.mode == 2u {
        light = vec3<f32>(1.0);
    }
    // STAND-IN (as the ground and the objects): the multiply is meant on
    // the colour as shown on screen.
    var lit = colour.rgb * screen_to_linear(light) * sun_factor(in.world, in.world_normal);
    if settings.surface_view >= 4u && settings.mode != 2u {
        let sun = reconstruct(sun_image, sun_geometry, in.position, in.eye_relative, view.viewport);
        var factor = sun.rgb;
        if settings.mode == 1u {
            factor = screen_to_linear(min(linear_to_screen(factor) * 2.0, vec3f(1.0)));
        }
        let enhanced = colour.rgb * factor;
        if settings.surface_view == 5u {
            let tag = reconstruction_tag(sun_image, in.position, in.eye_relative, view.viewport, sun, 0u, lit, enhanced);
            if haze_params.colour_on.w > 0.5 && in.haze > 1.0 { discard; }
            return vec4f(screen_to_linear(tag), colour.a);
        }
        if sun.quality != 0u {
            lit = enhanced;
        }
    }
    if haze_params.colour_on.w > 0.5 {
        // Enhanced uses the lit surface colour, without a separate fog
        // multiplier per wall that would reveal seams at point lights.
        var h = in.haze;
        var fog_colour = haze_params.colour_on.rgb;
        if haze_params.brightness.y > 0.0 {
            let d = length(in.world - view.world_position) * settings.game_units;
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
        } else if h > 1.0 {
            discard; // rule 29: left out
        }
        lit = haze_blend(lit, fog_colour, h);
    }
    return vec4<f32>(apply_brightness(lit, haze_params.brightness.x), colour.a);
}
