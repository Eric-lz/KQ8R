// Models lit by the world's ambient light and suns (M1 step 5b,
// docs/DESIGN.md; rules: docs/behaviour/object-lighting.md, rule numbers
// are that note's). Used by `object_light.rs`.
//
// Per corner (vertex shader): light = ambient + each sun's colour x
// max(0, -aim . normal), each channel capped to 0..1 (rules 4, 5); the
// normal is turned into world space with the object's own transform
// (rule 5), the aim is as stored, not unit length. The light is blended
// across the triangle (rule 7, smooth). Flat triangles carry their first
// corner's normal at all three corners and use one grey (rule 7). The
// texture is multiplied by the light, no doubling (rule 9).
//
// Point lights (M1 7c, rule 24; and the lights models carry, rule 26b):
// every light of the scene's list (`scene_lights.rs`) adds colour x
// falloff x facing per corner, before the cap. Per model part (its ball:
// centre and radius on each vertex): nothing from a light whose distance
// to the ball's centre minus the radius is more than End; facing from the
// light to the ball's centre; falloff from the corner's own distance, 1 up
// to Begin, then straight down to 0 at End (End is an end distance on
// models). Sun-type model lights add like suns (rule 5).
//
// Haze (M1 step 6, rules 19-23): one amount per object from the camera's
// distance to the object's position (the drawn part's origin; particles:
// their emitter's location, rule 30), then the
// material's halving, "left out at full haze" unless solid, the object's
// multiplier, and a blend towards the haze colour (solid) or a fade
// (see-through).

import bevy_pbr::render::{
    mesh_functions,
    view_transformations::position_world_to_clip,
    mesh_view_bindings::view,
};

struct Settings {
    // Linear colour (white for textures), alpha = opacity.
    base_colour: vec4<f32>,
    // Sum of the ambient lights (rule 3); w unused.
    ambient: vec4<f32>,
    // Suns: colour (w unused) and aim in world space (w unused).
    sun_colour: array<vec4<f32>, 4>,
    sun_aim: array<vec4<f32>, 4>,
    sun_count: u32,
    // 0 = none (full brightness), 1 = flat, 2 = smooth (rule 7).
    lighting: u32,
    // 0 = x1, 1 = x2 (doubled, capped), 2 = off (full brightness).
    mode: u32,
    // 1 if `colour_texture` holds the texture, 0 for a plain colour.
    textured: u32,
    // Material flag 0x10000 (rule 20), the object's b_hazeSolid (rule 21).
    haze_halved: u32,
    haze_solid: u32,
    // The object's hazeMultiplier (rule 22).
    haze_multiplier: f32,
    // Game units per Bevy unit.
    game_units: f32,
    // Particles (rule 30): w = 1: the haze is measured from xyz (their
    // emitter's location, Bevy world space), not from the part's position.
    haze_from: vec4<f32>,
    // 1 = texture pixels with alpha below one half are holes (Invisible).
    cutout: u32,
    scenery: u32,
    model_row: u32,
    metal: vec2f,
    plate_tuning: vec4f,
};

// Shared world haze buffer (`object_light.rs::HazeBuffer`), updated in O(1)
// across all materials on F8, setHaze, KQHazer ramps, and Graphics brightness.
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

// One light of the scene (`scene_lights.rs`): position (world space; w = 1
// point, 0 sun-type: xyz is then the aim), colour, Begin and End (game
// units).
struct SceneLight {
    position: vec4<f32>,
    colour: vec4<f32>,
    range: vec4<f32>,
};

struct SceneLights {
    // x = how many lights are in use.
    header: vec4<f32>,
    lights: array<SceneLight>,
};

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> settings: Settings;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var colour_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var colour_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var<storage, read> scene: SceneLights;

// Animations on the graphics card (Animation memory step 4, `anim_gpu.rs`):
// each point as in the model file (x, y, z 0..254 in its low three bytes),
// each node-frame's normals (16-bit, two per u32), and per node-frame its
// matrix rows (w: where its points and normals start, and the same part in
// the next frame, smooth animation S-2), its move and its part's ball, in
// game space.
struct NodeFrame {
    row0: vec4<f32>,
    row1: vec4<f32>,
    row2: vec4<f32>,
    offset: vec4<f32>,
    ball: vec4<f32>,
};
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var<storage, read> anim_points: array<u32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(5) var<storage, read> anim_normals: array<vec2<u32>>;
@group(constants::MATERIAL_BIND_GROUP) @binding(6) var<storage, read> anim_nodes: array<NodeFrame>;
// Smooth joins (J-2, ours): per record the old part's node-frame (x, its
// bits) and how far from it to the new pose the drawing has gone (y, 0-1).
@group(constants::MATERIAL_BIND_GROUP) @binding(7) var<storage, read> anim_joins: array<vec4<f32>>;
@group(constants::MATERIAL_BIND_GROUP) @binding(8) var<storage, read> haze_params: HazeParams;

@group(constants::MATERIAL_BIND_GROUP) @binding(9) var model_light: texture_2d<f32>;

@if(PLATE)
@group(constants::MATERIAL_BIND_GROUP) @binding(10) var plate_map: texture_2d<f32>;

struct ObjectIn {
    @builtin(instance_index) instance_index: u32,
    @if(!ANIMATED)
    @location(0) position: vec3<f32>,
    @if(!ANIMATED)
    @location(1) normal: vec3<f32>,
    @if(PACKED_PROP)
    @location(10) receiver: u32,
    @location(2) uv: vec2<f32>,
    // The model part's ball: centre (model space), w = radius (game units).
    @if(!ANIMATED)
    @location(8) part_ball: vec4<f32>,
    // Animated: the corner's point and its normal's point.
    @if(ANIMATED)
    @location(9) corner: vec2<u32>,
};

// A corner in the model's own space (Bevy's): place, normal, part ball.
struct Corner {
    position: vec3<f32>,
    normal: vec3<f32>,
    part_ball: vec4<f32>,
};

// Game (x, y, z) -> Bevy (x, z, -y), as `main.rs` `to_bevy`.
fn game_to_bevy(g: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(g.x, g.z, -g.y);
}

@if(!ANIMATED)
fn model_corner(v: ObjectIn, instance_index: u32) -> Corner {
    return Corner(v.position, v.normal, v.part_ball);
}

// Step 4: the node-frame the entity's tag names places the point read
// from the file's numbers; the normal and ball as `model_mesh` would have
// written them. The entity stands at its part's ball centre (so Bevy
// sorts see-through parts by their own centres, as it did the old
// frames' meshes), so the point is taken relative to it.
// A corner's point and normal as node-frame `node` places them (game
// space).
@if(ANIMATED)
fn node_corner(node: NodeFrame, corner: vec2<u32>) -> array<vec3<f32>, 2> {
    let raw = anim_points[bitcast<u32>(node.row0.w) + corner.x];
    let r = vec3<f32>(f32(raw & 255u), f32((raw >> 8u) & 255u), f32((raw >> 16u) & 255u));
    let g = r.x * node.row0.xyz + r.y * node.row1.xyz + r.z * node.row2.xyz + node.offset.xyz;
    let packed = anim_normals[bitcast<u32>(node.row1.w) + corner.y];
    let n = vec3<f32>(unpack2x16snorm(packed.x), unpack2x16snorm(packed.y).x);
    return array<vec3<f32>, 2>(g, n);
}

// The tag: the node-frame in its low 18 bits; smooth animation (S-3,
// ours) puts in bits 18-23 how far (0-63) toward the same part in the next
// frame the corner is drawn: point and normal mixed. Smooth joins (J-2,
// ours): bits 24-31 name a join record; the pose so far is then drawn
// mixed from the old part's pose (a change of movement).
@if(ANIMATED)
fn model_corner(v: ObjectIn, instance_index: u32) -> Corner {
    let tag = mesh_functions::get_tag(instance_index);
    let node = anim_nodes[tag & 0x3FFFFu];
    let here = node_corner(node, v.corner);
    var g = here[0];
    var n = here[1];
    let amount = f32((tag >> 18u) & 63u) / 63.0;
    if amount > 0.0 {
        let there = node_corner(anim_nodes[bitcast<u32>(node.row2.w)], v.corner);
        g = mix(g, there[0], amount);
        n = mix(n, there[1], amount);
    }
    let join = tag >> 24u;
    if join > 0u {
        let record = anim_joins[join];
        let old = node_corner(anim_nodes[bitcast<u32>(record.x)], v.corner);
        g = mix(old[0], g, record.y);
        n = mix(old[1], n, record.y);
    }
    if amount > 0.0 || join > 0u {
        n = select(here[1], normalize(n), dot(n, n) > 1e-8);
    }
    let units = settings.game_units;
    return Corner(game_to_bevy(g - node.ball.xyz) / units, game_to_bevy(n), vec4<f32>(0.0, 0.0, 0.0, node.ball.w));
}

struct LitVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    // The shown brightness per channel, 0..1 (screen colour, see below).
    @location(1) light: vec3<f32>,
    // The object's haze before the material's halving (rule 19).
    @location(2) @interpolate(flat) haze: f32,
    @location(3) highlight: vec3f,
    @location(4) world_position: vec3<f32>,
    @if(PLATE)
    @location(5) plate_normal: vec3f,
    @if(PLATE)
    @location(6) plate_eye: vec3f,
    @if(PLATE)
    @location(7) plate_sun: vec2f,
    @if(PLATE)
    @location(8) lamp_sheen: vec3f,
};

// Rule 24: how much of a point light reaches a corner at distance d
// (game units): 1 up to Begin, then straight down to 0 at End.
fn model_falloff(d: f32, begin: f32, end: f32) -> f32 {
    if d <= begin {
        return 1.0;
    }
    if d >= end {
        return 0.0;
    }
    return 1.0 - (d - begin) / max(end - begin, 0.001);
}

// Rules 4, 5, 24: ambient + suns + the scene's lights, capped to 0..1 per
// channel. `at`: the corner (world space); `centre`, `radius`: its part's
// ball (world space, game units).
fn corner_light(normal: vec3<f32>, at: vec3<f32>, centre: vec3<f32>, radius: f32) -> vec3<f32> {
    var light = settings.ambient.xyz;
    for (var i: u32 = 0u; i < settings.sun_count; i++) {
        let facing = -dot(settings.sun_aim[i].xyz, normal);
        light += settings.sun_colour[i].xyz * max(facing, 0.0);
    }
    let count = u32(scene.header.x);
    for (var i: u32 = 0u; i < count; i++) {
        let l = scene.lights[i];
        if l.position.w < 0.5 {
            // A sun-type light a model carries (rule 26b): as a sun.
            light += l.colour.xyz * max(-dot(l.position.xyz, normal), 0.0);
            continue;
        }
        let to_centre = centre - l.position.xyz;
        let centre_distance = length(to_centre) * settings.game_units;
        if centre_distance - radius > l.range.y {
            continue; // the whole part is out of range
        }
        var facing = 0.0;
        if centre_distance > 0.001 {
            facing = max(-dot(normalize(to_centre), normal), 0.0);
        }
        let d = length(at - l.position.xyz) * settings.game_units;
        light += l.colour.xyz * model_falloff(d, l.range.x, l.range.y) * facing;
    }
    return clamp(light, vec3<f32>(0.0), vec3<f32>(1.0));
}

// Each model searches its own row. Keys descend to empty texels.
// Missing points and the one-pixel fallback keep the usual model light.
@if(ANIMATED)
fn traced_corner(v: ObjectIn) -> vec4f {
    var hi = textureDimensions(model_light, 0).x;
    if hi <= 1u { return vec4f(0.0); }
    let tag = mesh_functions::get_tag(v.instance_index);
    let node = anim_nodes[tag & 0x3FFFFu];
    let key = f32(bitcast<u32>(node.row1.w) + v.corner.y + 1u);
    var lo = 0u;
    while lo < hi {
        let mid = (lo + hi) / 2u;
        let entry = textureLoad(model_light, vec2i(i32(mid), i32(settings.model_row)), 0);
        if abs(entry.w) == key { return entry; }
        if abs(entry.w) > key { lo = mid + 1u; } else { hi = mid; }
    }
    // Distinguish an unmatched key from a successful lookup in the
    // diagnostic. An empty row (first person) stays unmarked.
    if textureLoad(model_light, vec2i(0, i32(settings.model_row)), 0).w < 0.0 { return vec4f(-1.0); }
    return vec4f(0.0);
}

// Mesh tags on static parts address a packed run of lighting samples.
// Zero is reserved for ordinary lighting. The offset belongs to the
// instance, so copies can share both material and mesh.
@if(PACKED_PROP)
fn prop_corner(v: ObjectIn) -> vec4f {
    let base = mesh_functions::get_tag(v.instance_index);
    if base == 0u { return vec4f(0.0); }
    let width = textureDimensions(model_light, 0).x;
    let i = base + v.receiver;
    let point = textureLoad(model_light, vec2i(i32(i % width), i32(i / width)), 0);
    if abs(point.w) == f32(i) { return point; }
    return vec4f(0.0);
}

// Remove the previous vertex sun highlight before evaluating the sun
// per pixel. Local lamps keep their shadowed broad highlight.
@if(PLATE)
fn plate_lamps(total: vec3f, visibility: f32, n: vec3f, to_eye: vec3f) -> vec3f {
    if visibility <= 0.0 || dot(to_eye,n) <= 0.0 { return total; }
    let sun = -normalize(settings.sun_aim[0].xyz);
    let h = sun + normalize(to_eye);
    let c = clamp(dot(n,h) * inverseSqrt(max(1e-8,dot(h,h))),0.,1.);
    let c2 = c*c;
    let c4 = c2*c2;
    let c8 = c4*c4;
    let incident = settings.sun_colour[0].rgb * (4.0 * max(dot(n,sun),0.) * visibility);
    return max(total - incident * (0.58*c2 + 1.02*c8*c8), vec3f(0.));
}

@vertex
fn vertex(v: ObjectIn) -> LitVertex {
    // Read the builtin at the entry point: on DX12 a struct passed to a
    // helper loses its first-instance correction (wgpu issue 4564).
    // This matches Bevy's decompress_vertex workaround.
    let corner = model_corner(v, v.instance_index);
    let world_from_local = mesh_functions::get_world_from_local(v.instance_index);
    let world_position = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(corner.position, 1.0));
    // Unit length; a zero normal (degenerate triangles) stays zero and
    // then gets the ambient light only.
    let normal = mesh_functions::mesh_normal_local_to_world(corner.normal, v.instance_index);
    // The part's ball in world space (rule 24).
    let centre = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(corner.part_ball.xyz, 1.0)).xyz;

    var light = vec3<f32>(1.0);
    var traced = vec4f(0.0);
    var highlight = vec3f(0.0);
    var plate_sun = vec2f(0.0);
    @if(ANIMATED)
    if settings.lighting != 0u && settings.mode != 2u {
        traced = traced_corner(v);
    }
    @if(PACKED_PROP)
    if settings.lighting != 0u && settings.mode != 2u {
        traced = prop_corner(v);
    }
    if settings.lighting != 0u && settings.mode != 2u {
        if traced.w != 0.0 {
            // Negative RGB stores a pair of half floats per channel in
            // Connor's row. Never decode the negative diagnostic sentinel.
            if traced.w > 0.0 && traced.x < 0.0 && settings.model_row == 0u {
                let r = unpack2x16float(bitcast<u32>(-traced.x));
                let g = unpack2x16float(bitcast<u32>(-traced.y));
                // Keep the packed word. After unpacking, traced.z is only
                // diffuse blue and carries no visibility or highlight bits.
                let blue_word = bitcast<u32>(-traced.z);
                let b = unpack2x16float(blue_word);
                traced = vec4f(r.x, g.x, b.x, traced.w);
                highlight = vec3f(r.y, g.y, b.y) - 1.0;
                if b.y < 1.0 {
                    let code = (blue_word >> 16u) - 4096u;
                    let blue = f32(code % 512u) / 255.5;
                    highlight.b = blue * blue;
                    plate_sun = vec2f(f32(code / 512u) / 17.0, 1.0);
                }
            }
            // Existing interpolation, haze and brightness use screen colour.
            light = linear_to_screen(max(traced.rgb, vec3f(0.0)));
        } else {
            light = corner_light(normal, world_position.xyz, centre, corner.part_ball.w);
        }
        if settings.lighting == 1u {
            light = vec3f(dot(light, vec3f(0.299, 0.587, 0.114)));
        }
    }
    if settings.mode == 1u {
        light = min(light * 2.0, vec3<f32>(1.0));
    } else if settings.mode == 2u {
        light = vec3<f32>(1.0);
    }

    var haze = 0.01;
    if haze_params.brightness.y == 0.0 || settings.haze_from.w > 0.5 {
        // Rule 19: distance from the camera to the object's position, in game
        // units; 0.01 closer than the start, capped at 1. Particles: from their
        // emitter's location (rule 30).
        let at = select(world_from_local[3].xyz, settings.haze_from.xyz, settings.haze_from.w > 0.5);
        let distance = length(at - view.world_position) * settings.game_units;
        let haze_start = haze_params.distances.x;
        let haze_end = haze_params.distances.y;
        if distance >= haze_start {
            haze = min((distance - haze_start) / max(haze_end - haze_start, 0.001), 1.0);
        }
    }

    var out: LitVertex;
    out.position = position_world_to_clip(world_position.xyz);
    out.uv = v.uv;
    out.light = light;
    // On a door panel interpolate the grid address instead of the four
    // corner colours. The negative column distinguishes it from normal light.
    @if(ANIMATED)
    if settings.model_row >= 256u && traced.x < 0. && traced.w > 0. {
        out.light = traced.xyz;
    }
    out.highlight = highlight;
    out.world_position = world_position.xyz;
    @if(PLATE)
    out.plate_normal = normal;
    @if(PLATE)
    out.plate_eye = view.world_position - world_position.xyz;
    @if(PLATE)
    out.plate_sun = plate_sun;
    @if(PLATE)
    out.lamp_sheen = plate_lamps(highlight, plate_sun.x, normal, view.world_position - world_position.xyz);
    // Negative haze is reserved for the numerical reconstruction check.
    out.haze = select(haze, select(-1.0, -2.0, traced.x < 0.0), traced.w < 0.0);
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

@if(PLATE)
fn plate_shading(input: LitVertex, base: vec3f, previous: vec3f) -> vec3f {
    let tuning = settings.plate_tuning;
    let map = textureSample(plate_map, colour_sampler, input.uv);
    let dx = -dpdx(input.plate_eye);
    let dy = -dpdy(input.plate_eye);
    let u = dpdx(input.uv);
    let v = dpdy(input.uv);
    if input.plate_sun.y < 0.99 || settings.base_colour.a < 1.0 || dot(input.plate_normal,input.plate_normal) < 1e-6 {
        return previous;
    }
    let light = screen_to_linear(input.light);
    let original = base * light;
    if map.b < 0.001 { return original; }

    // Recover texture directions from the actual animated triangle,
    // including mirrored islands. Fade detail when a pixel spans scales.
    let face = normalize(input.plate_normal);
    let tangent = cross(dy,face)*u.x + cross(face,dx)*v.x;
    let bitangent = cross(dy,face)*u.y + cross(face,dx)*v.y;
    let inv = inverseSqrt(max(1e-20,max(dot(tangent,tangent),dot(bitangent,bitangent))));
    let orientation = sign(dot(cross(dx,dy),face));
    let slope = (map.rg * 255.0 - 128.0) * (orientation / 128.0);
    let dims = vec2f(textureDimensions(plate_map, 0));
    let detail = 1.0 - smoothstep(1.5, 5.0, max(length(u * dims), length(v * dims)));
    let n = normalize(face + (tangent*slope.x + bitangent*slope.y) * (inv * detail * tuning.z));
    let eye = normalize(input.plate_eye);
    let sun = -normalize(settings.sun_aim[0].xyz);
    let half_dir = (sun + eye) * inverseSqrt(max(dot(sun + eye,sun + eye),1e-8));
    let nv = clamp(dot(n,eye),0.025,1.0);
    let nl = clamp(dot(n,sun),0.,1.);
    let nh = clamp(dot(n,half_dir),0.,1.);
    let vh = clamp(dot(eye,half_dir),0.,1.);
    let is_dielectric = smoothstep(0.74, 0.80, map.a);
    let roughness = clamp(max(0.20, map.a) * tuning.y + 0.12 * (1.0 - detail), 0.18, 0.95);
    let alpha = roughness*roughness;
    let a2 = alpha*alpha;
    // GGX distribution, correlated Smith visibility and Schlick Fresnel.
    // The diffuse light buffer already folds in the Lambertian 1/pi.
    let d = 1.0 + nh*nh*(a2-1.0);
    let distribution = a2 / (d*d);
    let g = nl*sqrt(nv*nv*(1.0-a2)+a2) + nv*sqrt(nl*nl*(1.0-a2)+a2);
    // Neutral steel stays at 0.57; saturated metals (gold, bronze, ice-steel)
    // derive perceptual F0 tint from sqrt(linear albedo) so gold reflects brightly
    // like a real conductor instead of darkening in linear space; dielectric leather uses 0.06.
    let base_peak = max(base.r, max(base.g, base.b));
    let base_low = min(base.r, min(base.g, base.b));
    let base_sat = clamp((base_peak - base_low) / max(base_peak, 0.001), 0.0, 1.0);
    let base_tint = sqrt(clamp(base / max(base_peak, 0.001), vec3f(0.0), vec3f(1.0)));
    let metal_f0 = mix(vec3f(0.57), clamp(base_tint * 0.90, vec3f(0.24), vec3f(0.96)), smoothstep(0.18, 0.55, base_sat));
    let f0 = mix(metal_f0, vec3f(0.06), is_dielectric);
    let fresnel = f0 + (1.0-f0)*pow(1.0-vh,5.0);
    let direct = settings.sun_colour[0].rgb * (4.0 * input.plate_sun.x);
    let spec = direct * fresnel * (nl * distribution * 0.5 / max(g,0.001));

    // A sky/ground approximation, weighted by available light.
    let reflected = reflect(-eye,n);
    let sky = smoothstep(-0.25,0.45,reflected.y);
    // Let the actual lighting supply the colour of the reflection.
    let environment = mix(0.145,0.86,sky);
    let grazing = pow(1.0-nv,5.0);
    let ambient = environment * light * mix(f0,vec3f(1.0),grazing);
    let sheen = spec + input.lamp_sheen * f0;
    // Keep the scale relief and painted seams. Compress bright glints
    // more than dim ones so the gear reads as believable metal/leather.
    let reflection = 0.8 * ambient + sheen / (1.15 + 1.5 * sheen);
    // Retain the artist's overlap shadows. Only exposed metal trades a
    // small part of the original shading for the moving reflection;
    // dielectric leather retains most of its painted base colour.
    let base_keep = mix(tuning.w, 0.92, is_dielectric);
    let refl_weight = mix(0.30 + 0.30*(1.0-map.a), 0.35, is_dielectric);
    let exposed = original * base_keep + reflection * tuning.x * refl_weight;
    return mix(original, exposed, map.b);
}

// The grid is a contiguous run of 17 x 17 samples in the door's row.
// Blend in screen colour, just like ordinary model corner lighting.
@if(ANIMATED)
fn door_light(address: vec3f) -> vec3f {
    let uv = clamp(address.yz, vec2f(0.), vec2f(1.)) * 16.;
    let cell = min(vec2i(uv), vec2i(15));
    let f = uv - vec2f(cell);
    let at = vec2i(i32(round(-address.x)) + cell.x + 17 * cell.y, i32(settings.model_row));
    let a = linear_to_screen(textureLoad(model_light, at, 0).rgb);
    let b = linear_to_screen(textureLoad(model_light, at + vec2i(1,0), 0).rgb);
    let c = linear_to_screen(textureLoad(model_light, at + vec2i(17,0), 0).rgb);
    let d = linear_to_screen(textureLoad(model_light, at + vec2i(18,0), 0).rgb);
    var light = mix(mix(a,b,f.x), mix(c,d,f.x), f.y);
    if settings.lighting == 1u {
        light = vec3f(dot(light, vec3f(0.299, 0.587, 0.114)));
    }
    if settings.mode == 1u { light = min(light * 2., vec3f(1.)); }
    return light;
}

@fragment
fn fragment(in: LitVertex) -> @location(0) vec4<f32> {
    var colour = settings.base_colour;
    if settings.textured == 1u {
        colour = colour * textureSample(colour_texture, colour_sampler, in.uv);
        if settings.cutout == 1u && colour.a < 0.5 {
            discard; // potions.md rule 29: the mesh's holes
        }
    }
    if in.haze < 0.0 {
        // Fully saturated markers survive display colour conversion.
        @if(PACKED_PROP)
        if in.haze < 0.0 { return vec4f(0.25,1.,0.,1.); }
        // Scripted objects, doors and chests (sunlight::DOOR_START).
        if settings.model_row >= 256u { return vec4f(0.,1.,0.25,1.); }
        if settings.model_row != 0u {
            return select(vec4f(1.,0.,0.25,1.), vec4f(0.,0.25,1.,1.), in.haze < -1.5);
        }
        return select(vec4f(1.,0.,1.,1.), vec4f(0.,1.,1.,1.), in.haze < -1.5);
    }
    // STAND-IN (as the ground, M1 4c): the multiply is meant on the colour
    // as shown on screen, so the light goes through the sRGB curve before
    // it multiplies Bevy's linear colour.
    var light = in.light;
    @if(ANIMATED)
    if light.x < 0. { light = door_light(light); }
    var lit = vec4<f32>(colour.rgb * screen_to_linear(light), colour.a);
    if any(settings.metal > vec2f(0.0)) && settings.cutout == 0u && settings.base_colour.a >= 1.0 {
        // Reject dark outlines and saturated leather on mixed texture sheets.
        let peak = max(colour.r, max(colour.g, colour.b));
        let low = min(colour.r, min(colour.g, colour.b));
        let steel = smoothstep(0.24, 0.65, low / max(peak, 0.001));
        let gold = smoothstep(0.32, 0.64, colour.g / max(peak, 0.001))
                 * smoothstep(0.1, 0.45, colour.r - colour.b);
        let tint = vec3f(settings.metal.x * steel) + vec3f(1.,0.68,0.28) * settings.metal.y * gold;
        lit = vec4f(lit.rgb + in.highlight * tint * smoothstep(0.006, 0.105, peak), lit.a);
    }
    @if(PLATE)
    lit = vec4f(plate_shading(in, colour.rgb, lit.rgb),lit.a);
    if haze_params.colour_on.w > 0.5 {
        var h = in.haze;
        var fog_colour = haze_params.colour_on.rgb;
        let per_pixel = haze_params.brightness.y > 0.0 && settings.haze_from.w <= 0.5;
        // Particles still fade together using their emitter position.
        if per_pixel {
            let d = length(in.world_position - view.world_position) * settings.game_units;
            let slope = select(haze_params.brightness.y, haze_params.brightness.z, settings.scenery == 1u);
            let t = clamp((d - haze_params.distances.x) * slope, 0.0, 1.0);
            let curve = max(haze_params.atmosphere.x, 0.01);
            let base_h = smoothstep(0.0, 1.0, select(0.0, pow(t, curve), t > 0.0));
            let dy = (in.world_position.y - view.world_position.y) * settings.game_units;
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
            if settings.scenery == 1u {
                fog_colour = mix(fog_colour, haze_params.sky.rgb, smoothstep(0.85, 1.0, h));
            }
        } else {
            if settings.haze_halved == 1u {
                h = h * 0.5; // rule 20
            }
            if h >= 1.0 && settings.haze_solid == 0u {
                discard; // rule 21
            }
            h = clamp(h * settings.haze_multiplier, 0.0, 1.0); // rule 22
        }
        if settings.base_colour.a < 1.0 {
            // See-through: no haze colour, a fade (rule 23).
            if per_pixel {
                lit.a = lit.a * (1.0 - h);
            } else if h >= 0.5 {
                lit.a = lit.a * max(1.2 - h, 0.0);
            }
        } else {
            // Rule 23: plain blend on screen colours (M1 6d).
            lit = vec4<f32>(haze_blend(lit.rgb, fog_colour, h), lit.a);
        }
    }
    return vec4<f32>(apply_brightness(lit.rgb, haze_params.brightness.x), lit.a);
}

