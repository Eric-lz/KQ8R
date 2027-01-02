//! Live sunlight and diffuse bounce, diagnostics and the earlier terrain bake.
//! The normal ground renderer owns both the result and the comparison map.
use crate::{light_view, load, BounceMaterial, Log, Shared};
use bevy::prelude::*;
use kq8_data::{lightmap::LightMap, lights::Lights};
use kq8_pt_lab::scene::Vertex;
use std::time::Instant;

mod fog;
mod fog_map;

fn paint(look: &load::Look) -> Option<[f32; 4]> {
    let rgb = match look {
        load::Look::Color(c) => c.map(f32::from),
        load::Look::Texture { rgba, .. } => {
            let mut sum = [0.; 3];
            let mut count = 0;
            for p in rgba.chunks_exact(4).step_by((rgba.len() / 4096).max(1)) {
                // Cutout surfaces would cast rectangular shadows.
                if p[3] < 250 {
                    return None;
                }
                for k in 0..3 {
                    sum[k] += p[k] as f32;
                }
                count += 1;
            }
            sum.map(|s| s / count.max(1) as f32)
        }
        load::Look::Missing(_) => return None,
    };
    let [r, g, b] = rgb.map(|x| (x / 255.).powf(2.2));
    Some([r, g, b, 0.])
}

fn add(vertices: &mut Vec<Vertex>, triangle: [[f32; 3]; 3], rgb: [f32; 4]) {
    let [a, b, c] = triangle.map(Vec3::from);
    if (b - a).cross(c - a).length_squared() > 0.001 {
        vertices.extend(triangle.map(|[x, y, z]| [[x, y, z, 0.], rgb]));
    }
}

fn packed(light: [f32; 4]) -> u16 {
    // The existing ground shader reads four-bit screen-space channels.
    let [r, g, b, _] = light.map(|c| (15. * c.clamp(0., 1.).powf(1. / 2.2)).round() as u16);
    (g << 12) | (r << 8) | (g << 4) | b
}

fn reflective_water(flags: u32) -> bool {
    use kq8_data::envinfo::{FIRE, ICE, LIQUID, SWAMP, WATER};
    // The kettle swaps swamp for clean water in place. Both are wet before
    // and after a reload, so neither fog nor reflections need a scene rebuild.
    matches!(flags & (LIQUID | ICE | FIRE), WATER | SWAMP)
}

fn terrain_vertices(ground: &load::Ground, water: bool) -> Vec<Vertex> {
    let (width, _) = ground.terrain.squares();
    let mut vertices = Vec::new();
    for group in &ground.groups {
        let rgb = paint(&group.look).unwrap_or([0.17, 0.18, 0.12, 0.]);
        for t in &group.triangles {
            // A texture group can span both banks and water. Classify each square.
            let (x, y) = t.square;
            let mut paint = rgb;
            if water && ground.terrain.square_flags.get(y * width + x).is_some_and(|&f| reflective_water(f)) {
                paint[3] = -1.;
            }
            add(&mut vertices, t.positions, paint);
        }
    }
    vertices
}

fn triangles(ground: &load::Ground, objects: &load::Objects, water: bool) -> (Vec<Vertex>, usize) {
    let mut vertices = terrain_vertices(ground, water);
    let terrain = vertices.len() / 3;
    for (placement, index, unused) in &objects.placed {
        let (_, shape) = &objects.shapes[*index];
        if *unused || !placement.drawn() || placement.opacity() < 1. || shape.surfaces.is_empty() {
            continue;
        }
        let transform = placement.transform();
        for group in &shape.groups {
            let Some(mut rgb) = paint(&group.look) else {
                continue;
            };
            // Positive tags are reserved for the pub measurement draw.
            rgb[3] = if placement.name.eq_ignore_ascii_case("Pub") {
                1.
            } else {
                0.
            };
            for t in &group.triangles {
                add(&mut vertices, t.positions.map(|p| transform.apply(p)), rgb);
            }
        }
    }
    (vertices, terrain)
}

/// Own the GPU buffers until this world is torn down.
#[derive(Resource)]
pub struct DisplayScene {
    profile: fog::Profile,
    sunlight: Option<SunFrame>,
    fog_buildings: Vec<Vertex>,
    fog_pass: Option<Arc<fog::Fog>>,
}

fn display_coordinates(vertices: &mut [Vertex]) {
    for [position, _] in vertices {
        let [x, y, z, _] = *position;
        position[..3].copy_from_slice(&crate::to_bevy([x, y, z], [0.; 3]));
    }
}

pub fn check_display(
    world: &mut World,
    name: &str,
    ground: &load::Ground,
    objects: &load::Objects,
    direct_sun: bool,
    bounce: bool,
) {
    use bevy::render::renderer::{RenderDevice, RenderQueue};
    let log = world.resource::<Shared>().log.clone();
    let report = |message: String| log.lock().unwrap().summary(format!("PT: {message}"));
    let Some(profile) = fog::Profile::for_world(name) else {
        report(format!("display rays skipped in {name}"));
        return;
    };
    let (Some(device), Some(queue)) = (
        world.get_resource::<RenderDevice>(),
        world.get_resource::<RenderQueue>(),
    ) else {
        report("display device unavailable, keeping normal lighting".into());
        return;
    };
    let device = device.wgpu_device();
    if !kq8_pt_lab::probe::supported(device) {
        report("display ray queries unavailable, keeping normal lighting".into());
        return;
    }
    let started = Instant::now();
    let water = bounce;
    let (mut vertices, ground_count) = triangles(ground, objects, water);
    let wet = vertices[..3 * ground_count].chunks_exact(3).filter(|t| t[0][1][3] < 0.).count();
    report(format!("water geometry tagged={water} tagged_triangles={wet}/{ground_count}"));
    display_coordinates(&mut vertices);
    let buildings = vertices.len() / 3 - ground_count;
    match kq8_pt_lab::probe::build(device, queue, &vertices, ground_count) {
        Ok((scene, [g, b])) => {
            let sunlight = if direct_sun {
                let bounded = world.get_resource::<crate::Settings>().is_some_and(|s| s.frame_limit.is_some());
                match Sunlight::new(device, scene, vertices.len() as u32, bounce, bounded) {
                    Ok(pass) => setup_sun(world, pass, bounce, objects),
                    Err(e) => {
                        report(format!("sunlight unavailable: {e}, keeping original maps"));
                        None
                    }
                }
            } else {
                None
            };
            if sunlight.is_some() && profile == fog::Profile::CastleD {
                // The stock sun cannot reach these halls and the fixtures have
                // no point lights. Retain most of the original wall light map.
                world.resource_mut::<crate::object_light::ObjectLight>().baked_wall_weight = 0.75;
            }
            let fog_buildings = if sunlight.is_some() { vertices.split_off(3 * ground_count) } else { Vec::new() };
            world.insert_resource(DisplayScene { profile, sunlight, fog_buildings, fog_pass: None });
            report(format!("display rays bake=off terrain={ground_count} buildings={buildings} hits at 10cm +/-2mm ground={g}/64 buildings={b}/64 setup={}ms", started.elapsed().as_millis()));
        }
        Err(e) => report(format!(
            "display ray check failed: {e}, keeping normal lighting"
        )),
    }
}

pub fn bake(
    name: &str,
    api: &str,
    ground: &load::Ground,
    objects: &load::Objects,
    lights: &Lights,
    log: &mut Log,
) -> Option<LightMap> {
    if !name.eq_ignore_ascii_case("Daventry") {
        log.summary(format!(
            "PT: {name} uses original maps (Daventry prototype only)"
        ));
        return None;
    }
    let started = Instant::now();
    let sun = lights
        .suns
        .first()
        .and_then(|s| (-Vec3::from(s.aim)).try_normalize())?;
    let (mut vertices, terrain) = triangles(ground, objects, false);
    // The older terrain bake has no live material selector.
    for [_, paint] in &mut vertices {
        for channel in &mut paint[..3] {
            *channel = channel.clamp(0.04, 0.85);
        }
    }
    let walls = vertices.len() / 3 - terrain;
    if terrain == 0 || walls == 0 {
        log.summary("PT: missing terrain or buildings, keeping original map");
        return None;
    }
    let extent = (ground.light.side - 1) as f32 * ground.light.spacing;
    let side = 2049;
    let spacing = extent / (side - 1) as f32;
    log.summary(format!(
        "PT: {name} {api} terrain={terrain} wall triangles={walls} sun={sun:?} spacing={spacing}"
    ));
    let samples = |i: usize| {
        let x = ((i % side) as f32 * spacing).min(extent - 1.);
        let y = ((i / side) as f32 * spacing).min(extent - 1.);
        let (z, [nx, ny, nz]) = ground
            .terrain
            .height_at(x, y)
            .map_or((0., [0., 0., 1.]), |h| (h.height, h.normal));
        [[x, y, z, 0.], [nx, ny, nz, 0.]]
    };
    // Some backends report device startup failures through a panic.
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        kq8_pt_lab::bake(&vertices, sun.to_array(), api, side * side, samples)
    }));
    let (gpu, pixels) = match result {
        Ok(Ok(ok)) => ok,
        Ok(Err(e)) => {
            log.summary(format!("PT: fallback to original map: {e}"));
            return None;
        }
        Err(_) => {
            log.summary("PT: GPU initialization or tracing failed, using original map");
            return None;
        }
    };
    let mut map = LightMap::with_size(side, spacing);
    let mut indirect = 0usize;
    let mut range = (15, 0);
    for (i, p) in pixels.into_iter().enumerate() {
        let value = packed(p);
        let red = (value >> 8) & 15;
        range = (range.0.min(red), range.1.max(red));
        indirect += usize::from(p[3] > 0.);
        map.set(i % side, i / side, value);
    }
    log.summary(format!("PT: {gpu} baked {side}x{side} red={range:?} indirect hits={indirect} took {} ms, ] compares",started.elapsed().as_millis()));
    Some(map)
}

use crate::{FillMode, PtLights};
use bevy::render::{
    render_asset::RenderAssets,
    renderer::{RenderDevice, RenderQueue},
    texture::GpuImage,
    view::ExtractedView,
    Extract, ExtractSchedule, Render, RenderApp, RenderSystems,
};
use kq8_pt_lab::sunlight::{ModelRow, SunParams, Sunlight, HEIGHT, HISTORY, MAX_LIGHTS, WIDTH};
use std::sync::Arc;

#[derive(Resource, Clone)]
struct SunFrame {
    pass: Arc<Sunlight>,
    volume: Option<(Arc<fog::Fog>, Handle<Image>)>,
    fog_settings: fog::Settings,
    fog_seconds: f32,
    wake: fog::wake::Wake,
    // None keeps the two-way --pt-sun comparison.
    bounce: Option<bool>,
    filtered: bool,
    water: bool,
    depth: u32,
    material: BounceMaterial,
    pub_center: Option<Vec3>,
    timing: Arc<std::sync::Mutex<PassTime>>,
    target: Handle<Image>,
    geometry: Handle<Image>,
    light: [[f32; 4]; 3],
    door: Vec<[f32; 3]>,
    connor: Vec<[f32; 3]>,
    characters: Vec<[f32; 3]>,
    props: Arc<Vec<[f32; 3]>>,
    scripted: Vec<[f32; 3]>,
    fixture: Option<Vec<(i32, std::ops::Range<usize>)>>,
    receivers: Vec<ModelRow>,
    model_light: Handle<Image>,
    diagnostic: bool,
    points: Vec<SurfacePoint>,
    light_range: f32,
    fill: [f32; 2],
    lights_enabled: bool,
    shared: Shared,
}

fn direction_to_sun([x, y, z]: [f32; 3]) -> Option<Vec3> {
    // Reverse the direction of travel and rotate from game Z-up to Bevy Y-up.
    Vec3::new(-x, -z, y).try_normalize()
}

fn setup_sun(
    world: &mut World,
    pass: Sunlight,
    bounce: bool,
    objects: &load::Objects,
) -> Option<SunFrame> {
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages};
    let light = world.resource::<crate::object_light::ObjectLight>();
    let sun = light.lights.suns.first()?;
    let direction = direction_to_sun(sun.aim)?;
    // Ambient is a screen multiplier. Give the weak model sun a separate
    // experimental strength for outdoor receivers in linear colour.
    let ambient = Vec3::from(light.lights.ambient).powf(2.2);
    let direct = Vec3::from(sun.colour) * 4.;
    let trace_image = |format, usage| {
        let mut image = Image::new_uninit(
            Extent3d {
                width: WIDTH,
                height: HEIGHT,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            format,
            bevy::asset::RenderAssetUsages::default(),
        );
        image.texture_descriptor.usage =
            TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT | usage;
        image
    };
    let mut images = world.resource_mut::<Assets<Image>>();
    let mut usage = TextureUsages::COPY_SRC;
    if pass.supports_filter() { usage |= TextureUsages::STORAGE_BINDING; }
    let target = images.add(trace_image(TextureFormat::Rgba16Float, usage));
    let geometry = images.add(trace_image(TextureFormat::Rgba32Float, TextureUsages::empty()));
    let mut row = trace_image(TextureFormat::Rgba32Float, TextureUsages::COPY_SRC | TextureUsages::COPY_DST);
    row.texture_descriptor.size.width = kq8_pt_lab::sunlight::MODEL_WIDTH;
    row.texture_descriptor.size.height = kq8_pt_lab::sunlight::MODEL_ROWS;
    let model_light = images.add(row);
    let initial_mode = world
        .get_resource::<crate::menu_view::MenuView>()
        .filter(|m| m.game_mode.is_enhanced())
        .map(|m| m.kq8r_settings.rt_mode)
        .or_else(|| world.get_resource::<BounceControl>().map(|c| c.mode))
        .unwrap_or(kq8_core::kq8r_settings::RayTracingMode::Bounce);
    let mut light = world.resource_mut::<crate::object_light::ObjectLight>();
    light.model_light = Some(model_light.clone());
    light.fog_volume = None;
    light.sun_image = Some(target.clone());
    light.sun_geometry = Some(geometry.clone());
    light.surface_view = Some(if initial_mode == kq8_core::kq8r_settings::RayTracingMode::Off {
        0
    } else {
        4
    });
    let shared = world.resource::<Shared>().clone();
    shared.log.lock().unwrap().summary(format!("PT: sunlight {WIDTH}x{HEIGHT} direction={direction:?} ambient={ambient:?} direct={direct:?}"));
    if bounce {
        world.spawn((
            crate::world_build::WorldEntity,
            BounceLabel,
            Text::new(""),
            TextFont {
                font_size: FontSize::Px(15.),
                ..default()
            },
            TextColor(Color::WHITE),
            BackgroundColor(Color::srgba(0.02, 0.02, 0.02, 0.8)),
            GlobalZIndex(120),
            Node {
                position_type: PositionType::Absolute,
                right: Val::Px(10.),
                top: Val::Px(8.),
                padding: UiRect::axes(Val::Px(8.), Val::Px(4.)),
                ..default()
            },
        ));
    }
    let pub_center = objects
        .placed
        .iter()
        .find(|(p, _, _)| p.name.eq_ignore_ascii_case("Pub"))
        .map(|(p, _, _)| Vec3::from(crate::to_bevy(p.position, [0.; 3])));
    let initial_bounce = bounce
        && initial_mode == kq8_core::kq8r_settings::RayTracingMode::Bounce;
    Some(SunFrame {
        filtered: pass.supports_filter(),
        water: false,
        pass: Arc::new(pass),
        volume: None,
        fog_settings: default(),
        fog_seconds: 0.0,
        wake: default(),
        bounce: bounce.then_some(initial_bounce),
        depth: 1,
        material: BounceMaterial::Original,
        pub_center,
        timing: default(),
        door: Vec::new(),
        connor: Vec::new(),
        characters: Vec::new(),
        props: default(),
        scripted: Vec::new(),
        fixture: std::env::var_os("KQ8_PT_PROFILE").is_some_and(|p| p == "chandelier").then(Vec::new),
        receivers: Vec::new(),
        model_light,
        diagnostic: false,
        points: Vec::new(),
        light_range: 1.,
        fill: [0.; 2],
        lights_enabled: false,
        target,
        geometry,
        light: [direction, ambient, direct].map(|v| v.extend(0.).to_array()),
        shared,
    })
}

#[derive(Default, Clone, Copy)]
enum PassTime {
    #[default]
    Sampling,
    Measured(f64),
    Unavailable,
}

#[derive(Component)]
struct BounceLabel;

// Launch-local, so loading a save does not change the selected experiment.
#[derive(Resource)]
pub(crate) struct BounceControl {
    mode: kq8_core::kq8r_settings::RayTracingMode,
    depth: u32,
    material: BounceMaterial,
    hidden: bool,
    filtered: bool,
    water: bool,
    metal: bool,
    plate: bool,
    lights: PtLights,
    lights_enabled: bool,
}

impl BounceMaterial {
    fn next(self) -> Self {
        match self {
            Self::Original => Self::Corrected,
            Self::Corrected => Self::Neutral,
            Self::Neutral => Self::Original,
        }
    }
}

impl FillMode {
    fn next(self) -> Self {
        match self {
            Self::Off => Self::Flat,
            Self::Flat => Self::Occluded,
            Self::Occluded => Self::Off,
        }
    }

    // Only the additional shadow light can be occluded.
    fn params(self, level: f32) -> [f32; 2] {
        match self {
            Self::Off => [0., 0.],
            Self::Flat => [level, 0.],
            Self::Occluded => [level, 0.7],
        }
    }
}

fn next_fill(level: f32) -> f32 {
    [0.005, 0.01, 0.02, 0.04]
        .into_iter()
        .find(|&v| v > level)
        .unwrap_or(0.005)
}

fn step_depth(depth: u32, reverse: bool) -> u32 {
    let values = crate::BOUNCE_COUNTS;
    let i = values.iter().position(|&n| n == depth).unwrap_or(1);
    values[(i + if reverse { values.len() - 1 } else { 1 }) % values.len()]
}

fn bounce_label(
    display: Option<Res<DisplayScene>>,
    control: Res<BounceControl>,
    ground: Option<Res<light_view::GroundLight>>,
    scene: Option<Res<crate::object_light::ObjectLight>>,
    mut label: Query<(&mut Text, &mut Visibility), With<BounceLabel>>,
    time: Res<Time<Real>>,
    mut fps: Local<(f32, u32, u32)>,
) {
    let Ok((mut text, mut visibility)) = label.single_mut() else {
        return;
    };
    let Some(frame) = display.as_ref().and_then(|d| d.sunlight.as_ref()) else {
        return;
    };
    let hide = control.hidden
        || (control.mode == kq8_core::kq8r_settings::RayTracingMode::Off
            && scene.as_ref().is_some_and(|l| l.surface_view == Some(0)));
    visibility.set_if_neq(if hide {
        Visibility::Hidden
    } else {
        Visibility::Inherited
    });
    if hide {
        return;
    }
    fps.0 += time.delta_secs();
    fps.1 += 1;
    if fps.0 >= 0.5 {
        fps.2 = (fps.1 as f32 / fps.0).round() as u32;
        fps.0 = 0.;
        fps.1 = 0;
    }
    let mode = if scene.as_ref().is_some_and(|l| l.surface_view == Some(0)) {
        "Original maps".to_string()
    } else if frame.bounce == Some(true) {
        let unit = if control.depth == 1 {
            "bounce"
        } else {
            "bounces"
        };
        let cost = match *frame.timing.lock().unwrap() {
            PassTime::Sampling => "sampling...".to_string(),
            PassTime::Measured(ms) => format!("{ms:.2} ms"),
            PassTime::Unavailable => "n/a".to_string(),
        };
        let lights = if control.lights_enabled && ground.is_some_and(|g| g.dynamic) {
            "on"
        } else {
            "off"
        };
        let fill = match control.lights.fill_mode {
            FillMode::Off => "Off".to_string(),
            FillMode::Flat => format!("Flat {}", control.lights.fill),
            FillMode::Occluded => format!("AO {}", control.lights.fill),
        };
        let rays = if control.filtered && frame.pass.supports_filter() { "4 rays + 5x5" } else { "8 rays" };
        let gear = if !control.metal { "   Matte gear" } else if control.plate { "" } else { "   Basic plate" };
        let comparison = if control.water { "   Water reflections" } else { "" };
        format!(
            "{} {unit}   {rays}{comparison}{gear}   {:?}   Lights {lights}   Fill {fill}   GPU {cost}",
            control.depth, control.material
        )
    } else {
        "Direct sun".to_string()
    };
    let line = format!("{mode}   {} FPS", fps.2);
    if text.0 != line {
        text.0 = line;
    }
}

mod door_grid;
pub(crate) mod gear_pbr;
pub(crate) mod plate;

pub fn add_sun(
    app: &mut App,
    depth: Option<u32>,
    material: BounceMaterial,
    lights: PtLights,
    settings: &kq8_core::kq8r_settings::Kq8rSettings,
    profile: bool,
) {
    app.insert_resource(fog::Launch(fog::Settings::from(settings), profile))
        .add_systems(PostUpdate, fog::sync.after(sync_menu_settings).before(crate::object_light::sync_fog_settings))
        .add_systems(PostUpdate, fog::wake::update.after(fog::sync));
    if let Some(depth) = depth {
        plate::add(app);
        app.insert_resource(BounceControl {
            mode: settings.rt_mode,
            depth,
            material,
            hidden: !settings.rt_stats_overlay,
            filtered: settings.rt_indirect_filter,
            water: settings.rt_water_reflections,
            metal: settings.rt_metal_highlights,
            plate: settings.rt_plate_scales,
            lights,
            lights_enabled: settings.rt_local_lights,
        })
        .add_systems(
            Update,
            bounce_label
                .after(toggle)
                .run_if(crate::world_build::running),
        )
        .add_systems(PostUpdate, sync_menu_settings.before(crate::object_light::sync_fog_settings));
    }
    app.add_systems(PostUpdate, pack_props.after(bevy::camera::visibility::VisibilitySystems::CheckVisibility));
    app.sub_app_mut(RenderApp)
        .add_systems(ExtractSchedule, extract_sun)
        .add_systems(Render, draw_sun.in_set(RenderSystems::PrepareBindGroups));
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct RtMenuSnapshot {
    mode: kq8_core::kq8r_settings::RayTracingMode,
    bounces: u32,
    material: kq8_core::kq8r_settings::RayTracingMaterial,
    filtered: bool,
    local_lights: bool,
    light_reach: kq8_core::kq8r_settings::RayTracingLightReach,
    light_power: kq8_core::kq8r_settings::RayTracingLightPower,
    fill: kq8_core::kq8r_settings::RayTracingFill,
    fill_level: kq8_core::kq8r_settings::RayTracingFillLevel,
    water: bool,
    metal: bool,
    plate: bool,
    overlay: bool,
}

impl RtMenuSnapshot {
    fn from_settings(s: &kq8_core::kq8r_settings::Kq8rSettings) -> Self {
        Self {
            mode: s.rt_mode,
            bounces: s.rt_bounces,
            material: s.rt_material,
            filtered: s.rt_indirect_filter,
            local_lights: s.rt_local_lights,
            light_reach: s.rt_light_reach,
            light_power: s.rt_light_power,
            fill: s.rt_shadow_fill,
            fill_level: s.rt_shadow_fill_level,
            water: s.rt_water_reflections,
            metal: s.rt_metal_highlights,
            plate: s.rt_plate_scales,
            overlay: s.rt_stats_overlay,
        }
    }
}

fn write_control_to_settings(
    control: &BounceControl,
    surface_view: Option<u32>,
    sun_bounce: Option<bool>,
    settings: &mut kq8_core::kq8r_settings::Kq8rSettings,
) {
    use kq8_core::kq8r_settings::{
        RayTracingFill, RayTracingFillLevel, RayTracingLightPower, RayTracingLightReach,
        RayTracingMaterial, RayTracingMode,
    };
    settings.rt_mode = match surface_view {
        Some(0) => RayTracingMode::Off,
        Some(_) if sun_bounce == Some(true) => RayTracingMode::Bounce,
        Some(_) => RayTracingMode::DirectSun,
        None => control.mode,
    };
    settings.rt_bounces = control.depth;
    settings.rt_material = match control.material {
        BounceMaterial::Original => RayTracingMaterial::Original,
        BounceMaterial::Corrected => RayTracingMaterial::Corrected,
        BounceMaterial::Neutral => RayTracingMaterial::Neutral,
    };
    settings.rt_indirect_filter = control.filtered;
    settings.rt_local_lights = control.lights_enabled;
    settings.rt_light_reach = RayTracingLightReach::from_f32(control.lights.range);
    settings.rt_light_power = RayTracingLightPower::from_f32(control.lights.power);
    settings.rt_shadow_fill = match control.lights.fill_mode {
        FillMode::Off => RayTracingFill::Off,
        FillMode::Flat => RayTracingFill::Flat,
        FillMode::Occluded => RayTracingFill::Ao,
    };
    settings.rt_shadow_fill_level = RayTracingFillLevel::from_f32(control.lights.fill);
    settings.rt_water_reflections = control.water;
    settings.rt_metal_highlights = control.metal;
    settings.rt_plate_scales = control.plate;
    settings.rt_stats_overlay = !control.hidden;
}

fn sync_menu_settings(
    menu: Option<Res<crate::menu_view::MenuView>>,
    mut control: ResMut<BounceControl>,
    mut display: Option<ResMut<DisplayScene>>,
    mut scene: Option<ResMut<crate::object_light::ObjectLight>>,
    mut materials: ResMut<Assets<crate::ground_haze::GroundMaterial>>,
    mut walls: ResMut<Assets<crate::building_light::BuildingMaterial>>,
    shared: Res<Shared>,
    mut last: Local<Option<RtMenuSnapshot>>,
) {
    let Some(menu) = menu else { return };
    if !menu.game_mode.is_enhanced() {
        return;
    }
    let now = RtMenuSnapshot::from_settings(&menu.kq8r_settings);
    if *last == Some(now) {
        return;
    }
    let changed = last.is_some();
    *last = Some(now);
    if !changed {
        return;
    }
    control.mode = now.mode;
    control.depth = now.bounces;
    control.material = match now.material {
        kq8_core::kq8r_settings::RayTracingMaterial::Original => BounceMaterial::Original,
        kq8_core::kq8r_settings::RayTracingMaterial::Corrected => BounceMaterial::Corrected,
        kq8_core::kq8r_settings::RayTracingMaterial::Neutral => BounceMaterial::Neutral,
    };
    control.filtered = now.filtered;
    control.lights_enabled = now.local_lights;
    control.lights.range = now.light_reach.value();
    control.lights.power = now.light_power.value();
    control.lights.fill_mode = match now.fill {
        kq8_core::kq8r_settings::RayTracingFill::Off => FillMode::Off,
        kq8_core::kq8r_settings::RayTracingFill::Flat => FillMode::Flat,
        kq8_core::kq8r_settings::RayTracingFill::Ao => FillMode::Occluded,
    };
    control.lights.fill = now.fill_level.value();
    control.water = now.water;
    control.metal = now.metal;
    control.plate = now.plate;
    control.hidden = !now.overlay;
    let target_view = match now.mode {
        kq8_core::kq8r_settings::RayTracingMode::Off => 0,
        kq8_core::kq8r_settings::RayTracingMode::DirectSun
        | kq8_core::kq8r_settings::RayTracingMode::Bounce => 4,
    };
    if let Some(frame) = display.as_mut().and_then(|d| d.sunlight.as_mut()) {
        frame.bounce = Some(now.mode == kq8_core::kq8r_settings::RayTracingMode::Bounce);
        frame.timing = default();
    }
    if let Some(scene) = scene.as_mut() {
        if scene.surface_view.is_some() {
            set_surface_view(scene, &mut materials, &mut walls, target_view);
        }
    }
    shared.log.lock().unwrap().summary(format!(
        "PT: menu sync mode={} bounces={} material={} filter={} lights={} reach={} power={} fill={} {} water={} metal={} plate={} overlay={}",
        now.mode.label(),
        now.bounces,
        now.material.label(),
        now.filtered,
        now.local_lights,
        now.light_reach.label(),
        now.light_power.label(),
        now.fill.label(),
        now.fill_level.label(),
        now.water,
        now.metal,
        now.plate,
        now.overlay,
    ));
}

#[derive(Clone, Debug)]
struct SurfacePoint {
    owner: String,
    position: [f32; 4],
    colour: [f32; 4],
    falloff: [f32; 4],
}

// The pub's three fixed nodes share an animation that periodically dims
// all of them together. Give each position its own stable random curve.
// Sampling virtual time keeps this independent of FPS and render passes.
fn pub_flame(position: [f32; 3], seconds: f64) -> f32 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let key = position.map(|v| v.round() as i32);
    let sample = |tick: i64| {
        let mut h = DefaultHasher::new();
        (key, tick).hash(&mut h);
        (h.finish() >> 40) as f64 / 16777216.
    };
    let time = seconds * (3. + 2. * sample(-2)) + sample(-1);
    let tick = time.floor() as i64;
    let t = time.fract();
    let x = t * t * (3. - 2. * t);
    let level = sample(tick) * (1. - x) + sample(tick + 1) * x;
    (0.7 * (0.92 + 0.16 * level)) as f32
}

// GroundLights already follows animation, visibility, deletion and the
// per-owner dynamic lighting flag. Keep separate nodes on the same owner.
fn surface_points(
    lights: &[crate::scene_lights::GroundLight],
    options: &PtLights,
    seconds: f64,
) -> Vec<SurfacePoint> {
    if options.power == 0. {
        return Vec::new();
    }
    lights
        .iter()
        .filter_map(|(owner, position, colour, begin, end)| {
            if options
                .only
                .as_ref()
                .is_some_and(|name| !owner.eq_ignore_ascii_case(name))
                || *end <= 0.
                || colour.iter().all(|c| *c <= 0.)
            {
                return None;
            }
            let pos = Vec3::from(crate::to_bevy(*position, [0.; 3]));
            // Retain the cottage flame treatment for the matching lanterns.
            // Other point lights keep the animation's RGB ratios.
            let tint = if owner
                .split('.')
                .next()
                .is_some_and(|s| s.eq_ignore_ascii_case("lamp01"))
            {
                Vec3::new(4., 1.25, 0.45)
            } else {
                Vec3::splat(2.)
            };
            let pub_node = owner.eq_ignore_ascii_case("chandlir");
            let mut rgb = Vec3::from(*colour) * tint;
            if pub_node {
                // Preserve the current flame hue. A black frame stays off.
                rgb *= pub_flame(*position, seconds) / rgb.max_element().max(0.001);
            }
            let radius = begin.max(0.) / crate::UNITS_PER_METRE;
            let fade = end / crate::UNITS_PER_METRE;
            let base = radius + fade;
            let usual = base.max((base * options.range).min(65.));
            // Extend the outer cutoff independently of the bright core.
            // Range 1 still gives the original linear fade.
            let reach = if pub_node {
                base.max((base * (1. + (options.range - 1.) * (11. / 7.))).min(96.))
            } else {
                usual
            };
            Some(SurfacePoint {
                owner: owner.clone(),
                position: pos.extend(radius).to_array(),
                colour: (rgb * options.power).extend(fade).to_array(),
                falloff: [
                    reach,
                    fade.max(0.25 * (usual - radius)),
                    pub_node as u8 as f32,
                    0.,
                ],
            })
        })
        .take(MAX_LIGHTS)
        .collect()
}

// Test the actual opaque faces. Bounds alone would also catch open
// holders. Sample the sphere uniformly and stop at the first escape.
// Two-sided intersections tolerate mixed winding and extra decorative faces.
fn encloses_light(vertices: &[[f32; 3]], point: Vec3) -> bool {
    const N: usize = 128;
    static DIRECTIONS: std::sync::LazyLock<[Vec3; N]> = std::sync::LazyLock::new(|| {
        std::array::from_fn(|i| {
            let z = 2. * (i as f32 + 0.5) / N as f32 - 1.;
            let (s, c) = (i as f32 * 2.3999632).sin_cos();
            let r = (1. - z * z).sqrt();
            Vec3::new(r * c, r * s, z)
        })
    });
    DIRECTIONS.iter().all(|&dir| {
        vertices.chunks_exact(3).any(|tri| {
            let [a, b, c] = [0, 1, 2].map(|i| Vec3::from(tri[i]));
            let ab = b - a;
            let ac = c - a;
            let h = dir.cross(ac);
            let det = ab.dot(h);
            if det.abs() < 1e-7 {
                return false;
            }
            let u = (point - a).dot(h) / det;
            let q = (point - a).cross(ab);
            let v = dir.dot(q) / det;
            u >= 0. && v >= 0. && u + v <= 1. && ac.dot(q) / det > 0.005
        })
    })
}

fn encloses_source(vertices: &[[f32; 3]], owner: &str, points: &[SurfacePoint]) -> bool {
    points.iter().any(|p| {
        p.owner.eq_ignore_ascii_case(owner)
            && encloses_light(vertices, Vec4::from(p.position).truncate())
    })
}

use kq8_pt_lab::sunlight::{MODEL_ROWS, MODEL_WIDTH, STATIC_START};

/// Rest-pose vertices shared across copies. Replaced on every world build.
#[derive(Resource, Default)]
pub struct PropMeshes {
    parts: std::collections::HashMap<AssetId<Mesh>, Vec<(Vec3, Vec3)>>,
    triangles: std::collections::HashMap<AssetId<Mesh>, Vec<[f32; 3]>>,
    sources: Vec<SurfacePoint>,
    placements: Vec<(AssetId<Mesh>, GlobalTransform)>,
    shadows: Arc<Vec<[f32; 3]>>,
    rows: Vec<ModelRow>,
    visible: usize,
    overflow: usize,
    names: Vec<String>,
}

// The lower tiers of a pine have corners at ground level and under
// the next tier. Sample the exposed face between those shadowed edges.
// Two midpoint splits give quarter-height spacing without changing UVs.
fn pine_faces(input: &[kq8_data::shape::Triangle]) -> Vec<kq8_data::shape::Triangle> {
    use kq8_data::shape::Triangle;
    fn split(t: Triangle) -> [Triangle; 4] {
        let corners = [0, 1, 2].map(|i| {
            (Vec3::from(t.positions[i]), Vec2::from(t.uvs[i]), Vec3::from(t.normals[i]))
        });
        let [a, b, c] = corners;
        let [ab, bc, ca] = [0, 1, 2].map(|i| {
            let (p, uv, n) = corners[i];
            let (q, st, m) = corners[(i + 1) % 3];
            ((p + q) * 0.5, (uv + st) * 0.5, (n + m) * 0.5)
        });
        [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]].map(|v| Triangle {
            positions: v.map(|x| x.0.to_array()),
            uvs: v.map(|x| x.1.to_array()),
            normals: v.map(|x| x.2.to_array()),
            ..t
        })
    }
    input.iter().copied().flat_map(split).flat_map(split).collect()
}

impl PropMeshes {
    fn update_shadows(&mut self, placements: Vec<(AssetId<Mesh>, GlobalTransform)>) {
        if self.placements == placements { return; }
        let mut vertices = Vec::new();
        for (mesh, transform) in &placements {
            for tri in self.triangles[mesh].chunks_exact(3) {
                let [a, b, c] = [0, 1, 2].map(|i| transform.transform_point(Vec3::from(tri[i])));
                if (b - a).cross(c - a).length_squared() > 0. {
                    vertices.extend([a, b, c].map(|p| p.to_array()));
                }
            }
        }
        self.placements = placements;
        self.shadows = Arc::new(vertices);
    }

    pub fn register(&mut self, handle: &Handle<Mesh>, mesh: &mut Mesh, pine: Option<&[kq8_data::shape::Triangle]>) {
        // Only the display mesh needs extra samples. Keep the original
        // triangle count for shadow rays and the other geometry users.
        let original = mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap().as_float3().unwrap();
        self.triangles.insert(handle.id(), original.to_vec());
        if let Some(faces) = pine {
            *mesh = crate::model_mesh(&pine_faces(faces), crate::Lighting::Smooth, [0.; 3]);
        }
        let positions = mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap().as_float3().unwrap();
        let normals = mesh.attribute(Mesh::ATTRIBUTE_NORMAL).unwrap().as_float3().unwrap();
        // Merge coincident corners only when their shading agrees.
        let mut indices = std::collections::HashMap::new();
        let mut points = Vec::new();
        let mut corners = Vec::with_capacity(positions.len());
        for (&p, &n) in positions.iter().zip(normals) {
            let key = (p.map(f32::to_bits), n.map(f32::to_bits));
            corners.push(*indices.entry(key).or_insert_with(|| {
                points.push((Vec3::from(p), Vec3::from(n)));
                points.len() as u32 - 1
            }));
        }
        mesh.insert_attribute(crate::object_light::ATTRIBUTE_RECEIVER, corners);
        self.parts.insert(handle.id(), points);
    }
}

fn pack_props(
    mut commands: Commands,
    props: Option<ResMut<PropMeshes>>,
    display: Option<Res<DisplayScene>>,
    control: Option<Res<BounceControl>>,
    ground: Option<Res<light_view::GroundLight>>,
    lights: Option<Res<crate::scene_lights::GroundLights>>,
    time: Res<Time<Virtual>>,
    light: Option<Res<crate::object_light::ObjectLight>>,
    materials: Res<Assets<crate::object_light::ObjectMaterial>>,
    parts: Query<(Entity, &Mesh3d, &MeshMaterial3d<crate::object_light::ObjectMaterial>,
        &GlobalTransform, &InheritedVisibility, &ViewVisibility, Option<&bevy::mesh::MeshTag>, Option<&crate::terrain_view::ObjectName>)>,
) {
    let Some(mut props) = props else { return };
    let PropMeshes { parts: meshes, triangles, sources, rows, visible, overflow, names, .. } = &mut *props;
    rows.clear();
    names.clear();
    *visible = 0;
    *overflow = 0;
    let Some(light) = light.filter(|l| matches!(l.surface_view, Some(4 | 5))) else { return };
    sources.clear();
    if let (Some(frame), Some(control), Some(lights)) = (
        display.as_ref().and_then(|d| d.sunlight.as_ref()), control, lights,
    ) {
        if frame.bounce == Some(true) && control.lights_enabled && ground.is_some_and(|g| g.dynamic) {
            *sources = surface_points(&lights.0, &control.lights, time.elapsed_secs_f64());
        }
    }
    // A static fixture can span several materials. Test their combined
    // opaque geometry before adding its placements to the shadow cache.
    let mut fixtures = std::collections::BTreeMap::<&str, Vec<_>>::new();
    let mut next = STATIC_START * MODEL_WIDTH;
    let mut placements = Vec::new();
    for (entity, mesh, material, transform, inherited, shown, tag, name) in &parts {
        let Some(points) = meshes.get(&mesh.id()) else { continue };
        // A prop behind the camera can shade a surface in front of it.
        if inherited.get() && materials.get(&material.0).is_some_and(|m| m.casts_prop_shadow()) {
            let placement = (mesh.id(), *transform);
            if let Some(owner) = name.filter(|n| sources.iter().any(|p| p.owner.eq_ignore_ascii_case(&n.0))) {
                fixtures.entry(&owner.0).or_default().push(placement);
            } else {
                placements.push(placement);
            }
        }
        if !shown.get() { continue; }
        let mut base = 0;
        if materials.get(&material.0).is_some_and(|m| m.settings.base_colour.w >= 1. && m.settings.lighting != 0 && m.settings.haze_from.w == 0.) {
            if next as usize + points.len() <= (MODEL_ROWS * MODEL_WIDTH) as usize {
                base = next;
                *visible += 1;
                if light.surface_view == Some(5) {
                    names.push(format!("{}@{base}+{}", name.map_or("item", |n| n.0.as_str()), points.len()));
                }
                let normal_matrix = transform.affine().matrix3.inverse().transpose();
                for (seed, &(p, n)) in points.iter().enumerate() {
                    if next % MODEL_WIDTH == 0 {
                        rows.push(ModelRow { index: next / MODEL_WIDTH, samples: Vec::new() });
                    }
                    let normal = (normal_matrix * n).try_normalize().unwrap_or(Vec3::Y);
                    rows.last_mut().unwrap().samples.push([
                        transform.transform_point(p).extend(next as f32).to_array(),
                        normal.extend(seed as f32).to_array(),
                    ]);
                    next += 1;
                }
            } else {
                *overflow += 1;
            }
        }
        if tag.unwrap_or(&bevy::mesh::MeshTag::new(0)) != &bevy::mesh::MeshTag::new(base) {
            commands.entity(entity).insert(bevy::mesh::MeshTag::new(base));
        }
    }
    for (owner, parts) in fixtures {
        let vertices: Vec<_> = parts.iter().flat_map(|(mesh, transform)| {
            triangles[mesh].iter().map(|&p| transform.transform_point(Vec3::from(p)).to_array())
        }).collect();
        if !encloses_source(&vertices, owner, sources) {
            placements.extend(parts);
        }
    }
    props.update_shadows(placements);
}

#[derive(Default)]
struct PoseStats {
    characters: Vec<(Entity, usize)>,
    character_time: std::time::Duration,
    count: u64,
    elapsed: std::time::Duration,
    triangles: usize,
    target: Option<AssetId<Image>>,
}

fn extract_sun(
    mut commands: Commands,
    scene: Extract<Option<Res<DisplayScene>>>,
    doors: Extract<Option<Res<crate::door_view::DoorSim>>>,
    animations: Extract<Option<Res<crate::anim_view::AnimSim>>>,
    gpu: Extract<Option<Res<crate::anim_gpu::AnimGpu>>>,
    buffers: Extract<Option<Res<crate::anim_gpu::AnimBuffers>>>,
    visibility: Extract<(Query<(&GlobalTransform, &InheritedVisibility)>, Query<&ViewVisibility>)>,
    mut last: Local<Vec<[f32; 3]>>,
    connor: Extract<Option<Res<crate::connor_view::ConnorSim>>>,
    shadows: Extract<Option<Res<crate::shadow_view::ShadowWorld>>>,
    mut stats: Local<PoseStats>,
    control: Extract<Option<Res<BounceControl>>>,
    ground: Extract<Option<Res<light_view::GroundLight>>>,
    input: Extract<(Option<Res<crate::object_light::ObjectLight>>, Option<Res<PropMeshes>>, Res<Assets<crate::object_light::ObjectMaterial>>)>,
) {
    let (lights, props, materials) = &*input;
    let (bodies, views) = &*visibility;
    if lights.as_ref().is_some_and(|l| matches!(l.surface_view, Some(4 | 5))) {
        if let Some(frame) = scene.as_ref().and_then(|s| s.sunlight.as_ref()) {
            let mut current = frame.clone();
            current.diagnostic = lights.as_ref().is_some_and(|l| l.surface_view == Some(5));
            if !lights.as_ref().is_some_and(|l| {
                l.surface_view == Some(4) && l.haze_on && l.haze_buffer.per_pixel()
                    && l.haze_buffer.fog_options().height_fog
            }) {
                current.volume = None;
            } else if let Some(sim) = doors.as_ref() {
                // Simulation time stops with the game and follows restored updates.
                current.fog_seconds = sim.active.world.now() as f32;
            }
            if let Some(control) = control.as_ref() {
                current.water = control.water;
                current.filtered = control.filtered && current.pass.supports_filter();
                current.depth = control.depth;
                current.material = control.material;
                current.light_range = control.lights.range;
                if frame.bounce == Some(true) {
                    current.fill = control.lights.fill_mode.params(control.lights.fill);
                }
                current.lights_enabled = frame.bounce == Some(true)
                    && control.lights_enabled
                    && ground.as_ref().is_some_and(|g| g.dynamic);
                if current.lights_enabled {
                    if let Some(props) = props {
                        current.points.clone_from(&props.sources);
                    }
                }
            }
            if let (Some((entity, slots)), Some(gpu), Some(buffers)) = (
                doors.as_ref().and_then(|d| d.shadow_door("Pubdoor")),
                gpu.as_ref(), buffers.as_ref(),
            ) {
                if let Ok((body, visible)) = bodies.get(entity) {
                    if visible.get() {
                        slots.append_shadow_vertices(gpu, buffers, body, &mut current.door, None);
                    }
                }
            }
            if *last != current.door {
                let bounds = current.door.iter().map(|&p| Vec3::from(p))
                    .fold(None, |b: Option<(Vec3, Vec3)>, p| Some(b.map_or((p,p), |(lo, hi)| (lo.min(p), hi.max(p)))));
                frame.shared.log.lock().unwrap().summary(format!(
                    "PT: Pubdoor triangles={} bounds={bounds:?}", current.door.len() / 3
                ));
                last.clone_from(&current.door);
            }
            // The shown root already includes the interpolated body placement
            // and lean. Inherited visibility also accounts for a hidden parent.
            current.receivers.push(ModelRow::default()); // Connor always owns row zero.
            let mask = shadows.as_ref().map_or(15, |w| if w.allow { w.mask } else { 0 });
            let started = Instant::now();
            if let (Some(c), Some(gpu), Some(buffers)) =
                (connor.as_ref(), gpu.as_ref(), buffers.as_ref())
            {
                let translucent = doors.as_ref().and_then(|d| d.active.world.connor_translucency)
                    .is_some_and(|t| t < 256.);
                if !c.first_person && !translucent {
                    if let Some((root, slots)) = c.shown.zip(c.slots.as_ref()) {
                        if let Ok((body, visible)) = bodies.get(root) {
                            if visible.get() {
                                // A world can turn off cast shadows without turning off lighting.
                                slots.append_shadow_vertices(gpu, buffers, body, &mut current.connor, Some(&mut current.receivers[0].samples));
                                // Negative seeds ask for the extra highlight in Connor's row.
                                // Restore the original seed before tracing diffuse light.
                                if frame.bounce == Some(true) && control.as_ref().is_some_and(|c| c.metal)
                                    && (slots.shows_metal(gpu, materials) || slots.shows_pbr_gear(gpu, materials))
                                {
                                    let plate = control.as_ref().is_some_and(|c| c.plate)
                                        && !c.looks.is_invisible()
                                        && slots.shows_pbr_gear(gpu, materials);
                                    let tag = if plate { 1.5 } else { 1. };
                                    for sample in &mut current.receivers[0].samples {
                                        sample[1][3] = -tag - sample[1][3];
                                    }
                                }
                                if !crate::shadow_view::connor_casts_shadow(mask, c.first_person, translucent) {
                                    current.connor.clear();
                                }
                            }
                        }
                    }
                }
            }
            let triangles = current.connor.len() / 3;
            if stats.target != Some(frame.target.id()) || (stats.triangles == 0) != (triangles == 0) {
                *stats = PoseStats { target: Some(frame.target.id()), ..default() };
            }
            stats.count += 1;
            stats.elapsed += started.elapsed();
            if stats.count == 1 || stats.count == 62 || stats.count % 300 == 0 || stats.triangles != triangles {
                let bounds = current.connor.iter().map(|&p| Vec3::from(p))
                    .fold(None, |b: Option<(Vec3, Vec3)>, p| Some(b.map_or((p,p), |(lo, hi)| (lo.min(p), hi.max(p)))));
                frame.shared.log.lock().unwrap().summary(format!(
                    "PT: Connor triangles={triangles} bounds={bounds:?} frames={} pose_cpu_us_mean={:.1}",
                    stats.count, stats.elapsed.as_secs_f64() * 1e6 / stats.count as f64
                ));
            }
            stats.triangles = triangles;

            let started = Instant::now();
            let mut members = Vec::new();
            let mut names = Vec::new();
            if let (Some(sim), Some(doors), Some(gpu), Some(buffers)) =
                (animations.as_ref(), doors.as_ref(), gpu.as_ref(), buffers.as_ref())
            {
                for (name, slots, cast, row) in sim.traced_models(doors, mask) {
                    let Ok((body, visible)) = bodies.get(slots.root()) else { continue };
                    if !visible.get() { continue; }
                    // Off-camera casters can still shade visible surfaces.
                    let row = row.filter(|_| slots.in_view(views));
                    use crate::anim_view::ModelCaster;
                    let mut model = row.map(|index| ModelRow { index, samples: Vec::new() });
                    let samples = model.as_mut().map(|r| &mut r.samples);
                    match cast {
                        ModelCaster::Prop => {
                            let capture = current.fixture.as_mut().filter(|_| name.eq_ignore_ascii_case("chandlir"));
                            let start = current.scripted.len();
                            slots.append_pose(gpu, buffers, body, &mut current.scripted, samples, Some(materials), capture);
                            // Keep receiver samples, drop only this housing's shadow faces.
                            if encloses_source(&current.scripted[start..], name, &current.points) {
                                if matches!(stats.count, 1 | 62) {
                                    frame.shared.log.lock().unwrap().summary(format!(
                                        "PT: enclosed fixture={name} skipped_triangles={}",
                                        (current.scripted.len() - start) / 3
                                    ));
                                }
                                current.scripted.truncate(start);
                            }
                        }
                        ModelCaster::None if row.is_none() => continue,
                        ModelCaster::Character | ModelCaster::None => {
                            let before = current.characters.len();
                            slots.append_shadow_vertices(gpu, buffers, body, &mut current.characters, samples);
                            if matches!(cast, ModelCaster::None) { current.characters.truncate(before); }
                            let count = (current.characters.len() - before) / 3;
                            members.push((slots.root(), count));
                            names.push((name, count, row));
                        }
                    }
                    if let Some(model) = model { current.receivers.push(model); }
                }
            }
            if let (Some(doors), Some(gpu), Some(buffers)) = (doors.as_ref(), gpu.as_ref(), buffers.as_ref()) {
                let pub_root = doors.shadow_door("Pubdoor").map(|(_, slots)| slots.root());
                let mut scratch = Vec::new();
                for (index, slots, door) in doors.traced_props() {
                    let Ok((body, visible)) = bodies.get(slots.root()) else { continue };
                    if !visible.get() { continue; }
                    let in_view = slots.in_view(views);
                    let target = if Some(slots.root()) == pub_root {
                        // Already handled by the independent pub door group.
                        if !in_view { continue; }
                        &mut scratch
                    } else {
                        &mut current.scripted
                    };
                    let mut model = ModelRow { index, samples: Vec::new() };
                    let start = target.len();
                    slots.append_pose(gpu, buffers, body, target, in_view.then_some(&mut model.samples), Some(materials), None);
                    if let Some(name) = door.filter(|_| in_view) {
                        let grids = door_grid::append(&mut model.samples, &target[start..]);
                        if grids > 0 && matches!(stats.count, 1 | 62) {
                            frame.shared.log.lock().unwrap().summary(format!(
                                "PT: door={name} row={index} panels={grids} samples={}", model.samples.len()
                            ));
                        }
                    }
                    if !model.samples.is_empty() { current.receivers.push(model); }
                }
            }
            if let Some(props) = props {
                current.props = props.shadows.clone();
                if matches!(stats.count, 1 | 62) || stats.count % 300 == 0 {
                    frame.shared.log.lock().unwrap().summary(format!(
                        "PT: prop shadows parts={} triangles={} scripted_triangles={}",
                        props.placements.len(), current.props.len() / 3, current.scripted.len() / 3
                    ));
                }
                current.receivers.extend_from_slice(&props.rows);
                if current.diagnostic || matches!(stats.count, 1 | 62) || stats.count % 300 == 0 {
                    frame.shared.log.lock().unwrap().summary(format!(
                        "PT: static parts={} samples={} overflow={} instances={:?}", props.visible,
                        props.rows.iter().map(|r| r.samples.len()).sum::<usize>(), props.overflow, props.names
                    ));
                }
            }
            stats.character_time += started.elapsed();
            if stats.characters != members || matches!(stats.count, 1 | 62) || stats.count % 300 == 0 {
                frame.shared.log.lock().unwrap().summary(format!(
                    "PT: characters triangles={} members={names:?} mask={mask} frames={} pose_cpu_us_mean={:.1}",
                    current.characters.len() / 3, stats.count,
                    stats.character_time.as_secs_f64() * 1e6 / stats.count as f64
                ));
                stats.characters = members;
            }
            commands.insert_resource(current);
            return;
        }
    }
    stats.target = None;
    commands.remove_resource::<SunFrame>();
}

#[derive(Default)]
struct BounceHistory {
    clip: Mat4,
    eye: Vec3,
    mode: f32,
    lights: [f32; 4],
    // Four means the same phase is available for change detection.
    available: u8,
}

impl BounceHistory {
    fn prepare(&mut self, params: &mut SunParams, clip: Mat4, n: u64) {
        let eye = Vec4::from(params[4]).truncate();
        let mode = params[4][3];
        let moved = self.clip != clip;
        let reset = n == 1 || self.mode != mode || self.lights != params[8]
            || self.eye.distance_squared(eye) > 4.;
        let available = if reset { 0 } else if moved { 1 } else { self.available };
        if moved && !reset {
            // Double precision avoids cancellation far from the world origin.
            let transform = self.clip.as_dmat4() * clip.as_dmat4().inverse();
            params[HISTORY..HISTORY+4].copy_from_slice(&transform.as_mat4().to_cols_array_2d());
        }
        params[HISTORY+4] = [((n-1)%4) as f32, available as f32, moved as u8 as f32, 1.];
        *self = Self { clip, eye, mode, lights: params[8],
            available: if moved || reset { 1 } else { (available + 1).min(4) } };
    }
}

fn draw_sun(
    frame: Option<Res<SunFrame>>,
    views: Query<&ExtractedView, With<Camera3d>>,
    images: Res<RenderAssets<GpuImage>>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut previous_model: Local<Option<AssetId<Image>>>,
    mut last_volume: Local<Option<AssetId<Image>>>,
    mut history: Local<fog::History>,
    mut bounce_history: Local<BounceHistory>,
    mut progress: Local<(
        Option<AssetId<Image>>,
        Option<(u32, BounceMaterial, bool, [f32; 2], bool)>,
        u64,
        UVec4,
    )>,
) {
    let Some(frame) = frame else {
        progress.0 = None;
        *last_volume = None;
        *history = default();
        if let Some(row) = previous_model.take().and_then(|id| images.get(id)) {
            kq8_pt_lab::sunlight::clear_model_light(&queue, &row.texture);
        }
        return;
    };
    let Some(row) = images.get(&frame.model_light) else { return };
    *previous_model = Some(frame.model_light.id());
    let Ok(view) = views.single() else { return };
    let (Some(target), Some(geometry)) = (images.get(&frame.target), images.get(&frame.geometry))
    else {
        return;
    };
    let clip = view
        .clip_from_world
        .unwrap_or_else(|| view.clip_from_view * view.world_from_view.to_matrix().inverse());
    let mut params: SunParams = [[0.; 4]; HISTORY + 5];
    params[..4].copy_from_slice(&clip.to_cols_array_2d());
    // eye.w selects the measurement, reconstruction or material comparison draw.
    let mode = if frame.diagnostic { 2. } else if !frame.water { 3. } else { 1. };
    params[4] = view.world_from_view.translation().extend(mode).to_array();
    params[5..8].copy_from_slice(&frame.light);
    params[8] = [
        frame.points.len() as f32,
        frame.light_range,
        frame.fill[0],
        frame.fill[1],
    ];
    for (slot, point) in params[9..HISTORY].chunks_exact_mut(3).zip(&frame.points) {
        slot[0] = point.position;
        slot[1] = point.colour;
        slot[2] = point.falloff;
    }
    let bounce = frame.bounce == Some(true);
    params[5][3] = if !bounce { 0. } else if frame.filtered { 2. } else { 1. };
    let settings = bounce.then_some((
        frame.depth,
        frame.material,
        frame.lights_enabled,
        frame.fill,
        frame.filtered,
    ));
    params[6][3] = if bounce { frame.depth as f32 } else { 0. };
    params[7][3] = frame.material as u8 as f32;
    let near_pub = bounce
        && frame
            .pub_center
            .is_some_and(|pos| pos.distance(view.world_from_view.translation()) < 270.);
    if progress.0 != Some(frame.target.id()) || progress.1 != settings || progress.3 != view.viewport {
        *progress = (Some(frame.target.id()), settings, 0, view.viewport);
        frame.shared.log.lock().unwrap().summary(format!(
            "PT: viewport origin={:?} display={}x{} trace={WIDTH}x{HEIGHT} indirect_filter={}",
            view.viewport.xy(), view.viewport.z, view.viewport.w, bounce && frame.filtered
        ));
    }
    progress.2 += 1;
    let n = progress.2;
    if n == 1 || n == 62 || (n < 180 && n % 15 == 0) {
        frame.shared.log.lock().unwrap().summary(format!(
            "PT: local frame={n} enabled={} count={} range={} sources={:?}",
            frame.lights_enabled,
            frame.points.len(),
            frame.light_range,
            frame
                .points
                .iter()
                .map(|p| (&p.owner, p.position, p.colour))
                .collect::<Vec<_>>()
        ));
    }
    if bounce && frame.pass.supports_filter() {
        bounce_history.prepare(&mut params, clip, n);
        if matches!(n, 1 | 4 | 62) {
            frame.shared.log.lock().unwrap().summary(format!(
                "PT: indirect history frame={n} prior={} moving={}",params[HISTORY+4][1].min(3.),params[HISTORY+4][2]
            ));
        }
    }
    let started = Instant::now();
    match frame.pass.draw(
        device.wgpu_device(),
        &queue,
        &target.texture,
        &geometry.texture_view,
        &params,
        n,
        near_pub,
        [&frame.door, &frame.connor, &frame.characters, &frame.props, &frame.scripted],
        &row.texture,
        &frame.receivers,
        frame.fixture.as_deref(),
    ) {
        Ok(Some((report, median))) => {
            let draw_ms = started.elapsed().as_secs_f64() * 1000.;
            *frame.timing.lock().unwrap() =
                median.map_or(PassTime::Unavailable, PassTime::Measured);
            frame.shared.log.lock().unwrap().summary(format!(
                "PT: sun frame={n} bounce={bounce} depth={} material={:?} points={} fill={:?} {report} draw_wall_ms={draw_ms:.3}",
                params[6][3],
                frame.material,
                frame.points.len(), frame.fill
            ));
        }
        Ok(None) if n == 62 => frame.shared.log.lock().unwrap().summary(format!(
            "PT: sun frame=62 points={} comparisons=off GPU_ms pending draw_wall_ms={:.3}",
            frame.points.len(), started.elapsed().as_secs_f64() * 1000.
        )),
        Ok(None) if n == 1 || n % 300 == 0 => frame.shared.log.lock().unwrap().summary(format!(
            "PT: sun frame={n} bounce={bounce} eye={:?}",
            params[4]
        )),
        Err(e) => {
            *frame.timing.lock().unwrap() = PassTime::Unavailable;
            frame
                .shared
                .log
                .lock()
                .unwrap()
                .summary(format!("PT: sun measurement failed: {e}"));
        }
        _ => {}
    }
    // The sun pass updates moving shadow geometry first. Queue ordering
    // makes this frame's doors, characters and props visible to fog rays.
    let volume = frame.volume.as_ref().and_then(|(pass, handle)| {
        let grid = images.get(handle)?;
        if *last_volume != Some(handle.id()) { *history = default(); }
        let (nearby, report) = pass.draw(
            frame.fog_settings, &frame.wake, &mut history, frame.pass.shadow_revision(),
            device.wgpu_device(), &queue, &grid.texture_view,
            clip.inverse(), view.world_from_view.translation().into(), frame.fog_seconds,
            [frame.light[0], frame.light[2]],
            &params[9..9 + 3 * frame.points.len()],
        );
        if let Some(report) = report {
            frame.shared.log.lock().unwrap().summary(format!("PT: fog {report}"));
        }
        if n == 62 || *last_volume != Some(handle.id()) {
            frame.shared.log.lock().unwrap().summary(format!(
                "PT: fog local frame={n} enabled={} nearby={nearby}/{}",
                frame.lights_enabled && frame.fog_settings.local, frame.points.len()
            ));
        }
        Some((handle.id(), grid.texture_descriptor.size))
    });
    let active = volume.map(|(id, _)| id);
    if active != *last_volume {
        let state = volume.map_or_else(|| "off".to_owned(), |(_, size)| {
            format!("active grid={}x{}x{} terrain wind_s={:.2}",
                size.width, size.height, size.depth_or_array_layers, frame.fog_seconds)
        });
        frame.shared.log.lock().unwrap().summary(format!("PT: fog {state}"));
        *last_volume = active;
    }
}

// Keep only per-pixel RGB sums in memory between scripted switches. This
// measures local changes even when bright and dark areas cancel on average.
#[derive(Clone, Default)]
pub(crate) struct FrameComparison(Arc<std::sync::Mutex<Option<(UVec2, Vec<u16>)>>>);

fn screen_difference(before: &[u16], after: &[u16]) -> (usize, usize, f64) {
    let mut lighter = 0;
    let mut darker = 0;
    let mut total = 0u64;
    for (&a, &b) in before.iter().zip(after) {
        let change = i32::from(b) - i32::from(a);
        // Eight display levels in the mean of the three colour channels.
        lighter += usize::from(change >= 24);
        darker += usize::from(change <= -24);
        total += u64::from(change.unsigned_abs());
    }
    (
        lighter,
        darker,
        total as f64 / (before.len().max(1) * 3) as f64,
    )
}

fn measure_frame(commands: &mut Commands, name: &'static str, comparison: FrameComparison) {
    use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
    commands.spawn(Screenshot::primary_window()).observe(
        move |event: On<ScreenshotCaptured>, shared: Res<Shared>| {
            let image = &event.image;
            let Some(data) = image.data.as_deref() else {
                return;
            };
            let count = image.width() as usize * image.height() as usize;
            if count == 0 || data.len() != count * 4 {
                return;
            }
            // Sum RGB, independent of whether the window uses BGRA or RGBA.
            let levels: Vec<u16> = data.chunks_exact(4)
                .map(|p| u16::from(p[0]) + u16::from(p[1]) + u16::from(p[2]))
                .collect();
            let sum: u64 = levels.iter().copied().map(u64::from).sum();
            let size = UVec2::new(image.width(), image.height());
            if name == "sunlight" {
                *comparison.0.lock().unwrap() = Some((size,levels));
            } else if name == "bounce" {
                let previous = comparison.0.lock().unwrap().take();
                if let Some((_, before)) = previous.filter(|(s,_)| *s == size) {
                    let (lighter,darker,mean) = screen_difference(&before,&levels);
                    shared.log.lock().unwrap().summary(format!(
                        "PT: screen direct to bounce lighter_by_8={lighter} darker_by_8={darker} mean_abs_change={mean:.3}"
                    ));
                }
            }
            shared.log.lock().unwrap().summary(format!(
                "PT: final view={name} pixels={count} mean_rgb={:.3}",
                sum as f64 / (count * 3) as f64
            ));
        },
    );
}

fn capture_reconstruction(commands: &mut Commands, attempts_left: u8) {
    use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};

    commands.spawn(Screenshot::primary_window()).observe(
        move |event: On<ScreenshotCaptured>,
              shared: Res<Shared>,
              mut commands: Commands,
              mut scene: ResMut<crate::object_light::ObjectLight>,
              mut ground: ResMut<Assets<crate::ground_haze::GroundMaterial>>,
              mut walls: ResMut<Assets<crate::building_light::BuildingMaterial>>| {
            if scene.surface_view != Some(5) {
                return;
            }
            let captured = report_reconstruction(&event.image, &shared);
            if !captured && attempts_left > 1 {
                // The screenshot can return a frame queued before the
                // diagnostic materials reached the render world.
                capture_reconstruction(&mut commands, attempts_left - 1);
                return;
            }
            if !captured {
                shared.log.lock().unwrap().summary(
                    "PT: reconstruction capture failed to find diagnostic pixels",
                );
            }
            set_surface_view(&mut scene, &mut ground, &mut walls, 4);
        },
    );
}

fn report_reconstruction(image: &Image, shared: &Shared) -> bool {
    use bevy::render::render_resource::TextureFormat;
    let bgra = matches!(
        image.texture_descriptor.format,
        TextureFormat::Bgra8Unorm | TextureFormat::Bgra8UnormSrgb
    );
    let Some(data) = image.data.as_deref() else { return false };
    if data.len() != image.width() as usize * image.height() as usize * 4 {
        return false;
    }
    let mut counts = [[[0u32; 16]; 2]; 4];
    let mut connor = 0;
    let mut missing = 0;
    let mut door_hits = 0;
    let mut prop_hits = 0;
    let mut character_hits = 0;
    let mut character_misses = 0;
    for p in data.chunks_exact(4) {
        let (red, green, blue) = if bgra { (p[2], p[1], p[0]) } else { (p[0], p[1], p[2]) };
        if blue > 248 && red > 248 && green < 7 {
            connor += 1;
            continue;
        }
        if blue > 248 && green > 248 && red < 7 {
            missing += 1;
            continue;
        }
        if green > 248 && red < 7 && blue.abs_diff(137) <= 2 {
            door_hits += 1;
            continue;
        }
        if green > 248 && blue < 7 && red.abs_diff(137) <= 2 {
            prop_hits += 1;
            continue;
        }
        // The two character markers have a quarter-intensity linear
        // channel (137 in sRGB), separate from Connor's saturated colours.
        if red > 248 && green < 7 && blue.abs_diff(137) <= 2 {
            character_hits += 1;
            continue;
        }
        if blue > 248 && red < 7 && green.abs_diff(137) <= 2 {
            character_misses += 1;
            continue;
        }
        // Unorm conversion can round an encoded colour by one level.
        let brighter = green.abs_diff(241) <= 1;
        if !brighter && green.abs_diff(197) > 1 {
            continue;
        }
        let kind = (u16::from(red).saturating_sub(41) + 9) / 19;
        let decision = (u16::from(blue).saturating_sub(24) + 6) / 13;
        if kind < 4 && decision < 16
            && u16::from(red).abs_diff(41 + 19 * kind) <= 1
            && u16::from(blue).abs_diff(24 + 13 * decision) <= 1
        {
            counts[kind as usize][usize::from(brighter)][decision as usize] += 1;
        }
    }
    if counts.iter().flatten().flatten().all(|&n| n == 0) {
        return false;
    }
    let mut log = shared.log.lock().unwrap();
    log.summary(format!("PT: reconstruction static props lit pixels={prop_hits} scripted props lit pixels={door_hits}"));
    log.summary(format!("PT: reconstruction characters lit pixels={character_hits} unmatched={character_misses}"));
    log.summary(format!("PT: reconstruction Connor lit pixels={connor} unmatched={missing}"));
    for (group, [others, brighter]) in ["wall", "terrain", "wall_grazing", "terrain_grazing"]
        .into_iter()
        .zip(counts)
    {
        let counts: [u32; 16] = std::array::from_fn(|i| others[i] + brighter[i]);
        let brighter_same_plane = brighter[9..12].iter().sum::<u32>();
        let total = counts.iter().sum::<u32>();
        let old_rejected = counts[..4].iter().chain(&counts[8..12]).sum::<u32>();
        let old_rejected_same_plane = counts[8..12].iter().sum::<u32>();
        let [fallback, single, filtered, ring] =
            std::array::from_fn(|i| counts.iter().skip(i).step_by(4).sum::<u32>());
        log.summary(format!(
            "PT: reconstruction {}x{} {group} pixels={total} old_rejected={old_rejected} old_rejected_same_plane={old_rejected_same_plane} brighter_map_same_plane={brighter_same_plane} fallback={fallback} single={single} filtered={filtered} edge_search={ring}",
            image.width(), image.height()
        ));
    }
    true
}

fn set_surface_view(
    scene: &mut crate::object_light::ObjectLight,
    ground: &mut Assets<crate::ground_haze::GroundMaterial>,
    walls: &mut Assets<crate::building_light::BuildingMaterial>,
    view: u32,
) {
    scene.surface_view = Some(view);
    for (_, m) in ground.iter_mut() {
        m.settings.surface_view = view;
    }
    for (_, m) in walls.iter_mut() {
        m.settings.surface_view = view;
    }
}

fn next_view(view: u32) -> u32 {
    (view + 1) % 4
}

fn next_sun_view(current: u32, bounce: &mut Option<bool>) -> u32 {
    match (*bounce, current) {
        (Some(true), 4) => {
            *bounce = Some(false);
            4
        }
        (_, 4) => 0,
        _ => {
            *bounce = bounce.map(|_| true);
            4
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn toggle(
    mut commands: Commands,
    mut sample: Local<Option<(u8, &'static str)>>,
    comparison: Local<FrameComparison>,
    keys: Res<ButtonInput<KeyCode>>,
    mut scheduled: ResMut<crate::gui_view::KeyAt>,
    sim: Option<Res<crate::connor_view::ConnorSim>>,
    mut menu: Option<ResMut<crate::menu_view::MenuView>>,
    mut light: ResMut<light_view::GroundLight>,
    mut scene: ResMut<crate::object_light::ObjectLight>,
    mut display: Option<ResMut<DisplayScene>>,
    mut control: Option<ResMut<BounceControl>>,
    mut walls: ResMut<Assets<crate::building_light::BuildingMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<crate::ground_haze::GroundMaterial>>,
    shared: Res<Shared>,
) {
    if let Some((delay, name)) = *sample {
        if delay == 0 {
            if name == "reconstruction" {
                capture_reconstruction(&mut commands, 3);
            } else {
                measure_frame(&mut commands, name, comparison.clone());
            }
            *sample = None;
        } else {
            *sample = Some((delay - 1, name));
        }
    }
    let test = sim.and_then(|s| {
        scheduled.0.iter().position(|(k, n)| {
            [
                "pt",
                "pt-depth",
                "pt-material",
                "pt-lights",
                "pt-ambient",
                "pt-fill",
                "pt-filter",
                "pt-water",
                "pt-metal",
                "pt-plate",
                "pt-reconstruct",
            ]
            .iter()
            .any(|name| k.eq_ignore_ascii_case(name))
                && s.updates >= *n
        })
    });
    let scripted = test.map(|index| scheduled.0.remove(index).0);
    if scripted
        .as_deref()
        .is_some_and(|name| name.eq_ignore_ascii_case("pt-reconstruct"))
    {
        if scene.surface_view == Some(4) {
            set_surface_view(&mut scene, &mut materials, &mut walls, 5);
            *sample = Some((24, "reconstruction"));
        }
        return;
    }
    let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
    let ctrl = keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::ControlRight);
    let plate_step = (ctrl && shift && keys.just_pressed(KeyCode::BracketLeft) && control.is_some())
        || scripted.as_deref().is_some_and(|s| s.eq_ignore_ascii_case("pt-plate"));
    let metal_step = (ctrl && shift && keys.just_pressed(KeyCode::BracketRight) && control.is_some())
        || scripted.as_deref().is_some_and(|s| s.eq_ignore_ascii_case("pt-metal"));
    let material_step = (!ctrl && shift && keys.just_pressed(KeyCode::BracketRight) && control.is_some())
        || scripted
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case("pt-material"));
    let light_step = (!shift && ctrl && keys.just_pressed(KeyCode::BracketRight) && control.is_some())
        || scripted
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case("pt-lights"));
    let fill_key = keys.just_pressed(KeyCode::Backslash) && control.is_some();
    let water_step = (fill_key && ctrl && shift)
        || scripted.as_deref().is_some_and(|s| s.eq_ignore_ascii_case("pt-water"));
    let filter_step = (fill_key && ctrl && !shift)
        || scripted.as_deref().is_some_and(|s| s.eq_ignore_ascii_case("pt-filter"));
    let fill_step = (fill_key && shift && !ctrl)
        || scripted
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case("pt-fill"));
    let ambient_step = (fill_key && !shift && !ctrl)
        || scripted
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case("pt-ambient"));
    let step = plate_step
        || metal_step
        || water_step
        || filter_step
        || ambient_step
        || fill_step
        || light_step
        || material_step
        || keys.just_pressed(KeyCode::BracketLeft)
        || scripted
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case("pt-depth"));
    if step {
        let (Some(control), Some(frame)) = (
            control.as_mut(),
            display.as_mut().and_then(|s| s.sunlight.as_mut()),
        ) else {
            return;
        };
        if !shift && ctrl && keys.just_pressed(KeyCode::BracketLeft) {
            control.hidden = !control.hidden;
            if let Some(m) = menu.as_mut().filter(|m| m.game_mode.is_enhanced()) {
                m.kq8r_settings.rt_stats_overlay = !control.hidden;
                m.mark_dirty();
            }
            return;
        }
        if plate_step {
            control.plate = !control.plate;
            control.metal = true;
        } else if metal_step {
            control.metal = !control.metal;
        } else if water_step {
            control.water = !control.water;
        } else if filter_step {
            if !frame.pass.supports_filter() { return; }
            control.filtered = !control.filtered;
        } else if ambient_step {
            control.lights.fill_mode = control.lights.fill_mode.next();
        } else if fill_step {
            control.lights.fill = next_fill(control.lights.fill);
            if control.lights.fill_mode == FillMode::Off {
                control.lights.fill_mode = FillMode::Occluded;
            }
        } else if light_step {
            control.lights_enabled = !control.lights_enabled;
        } else if material_step {
            control.material = control.material.next();
        } else {
            control.depth = step_depth(control.depth, shift);
        }
        frame.bounce = Some(true);
        control.mode = kq8_core::kq8r_settings::RayTracingMode::Bounce;
        frame.timing = default();
        shared.log.lock().unwrap().summary(format!(
            "PT: selected {} bounces material={:?} local={} fill={:?} {} indirect_filter={} water={} metal={} plate={}",
            control.depth,
            control.material,
            control.lights_enabled,
            control.lights.fill_mode,
            control.lights.fill, control.filtered && frame.pass.supports_filter(), control.water, control.metal, control.plate
        ));
        if scene.surface_view == Some(4) {
            if let Some(m) = menu.as_mut().filter(|m| m.game_mode.is_enhanced()) {
                write_control_to_settings(control, Some(4), frame.bounce, &mut m.kq8r_settings);
                m.mark_dirty();
            }
            return;
        }
    } else if !keys.just_pressed(KeyCode::BracketRight) && scripted.is_none() {
        return;
    }
    if let Some(current) = scene.surface_view {
        let sun = display.as_mut().and_then(|d| d.sunlight.as_mut());
        let (view, name) = if let Some(frame) = sun {
            let view = if step {
                4
            } else {
                next_sun_view(current, &mut frame.bounce)
            };
            frame.timing = default();
            let label = if view == 0 {
                "original"
            } else if frame.bounce == Some(true) {
                "bounce"
            } else {
                "sunlight"
            };
            (view, label)
        } else {
            let view = next_view(current);
            (
                view,
                ["original", "albedo", "normal", "position"][view as usize],
            )
        };
        set_surface_view(&mut scene, &mut materials, &mut walls, view);
        let sun_bounce = display.as_ref().and_then(|d| d.sunlight.as_ref()).and_then(|f| f.bounce);
        if let Some(ctrl_res) = control.as_mut() {
            ctrl_res.mode = match view {
                0 => kq8_core::kq8r_settings::RayTracingMode::Off,
                _ if sun_bounce == Some(true) => kq8_core::kq8r_settings::RayTracingMode::Bounce,
                _ => kq8_core::kq8r_settings::RayTracingMode::DirectSun,
            };
            if let Some(m) = menu.as_mut().filter(|m| m.game_mode.is_enhanced()) {
                write_control_to_settings(ctrl_res, Some(view), sun_bounce, &mut m.kq8r_settings);
                m.mark_dirty();
            }
        }
        if test.is_some() && scene.sun_image.is_some() {
            *sample = Some((5, name));
        }
        shared.log.lock().unwrap().summary(format!(
            "PT: surface={name} ground materials={} building materials={}",
            materials.len(),
            walls.len()
        ));
        return;
    }
    let Some(on) = light.swap_trace() else {
        return;
    };
    let handle = light.image(&mut images);
    if let Some(mut image) = images.get_mut(&handle) {
        *image = light_view::light_image(&light.map);
    }
    let (scale, side) = light.lookup();
    for (_, m) in materials.iter_mut() {
        m.settings.light_inv_spacing = scale;
        m.settings.light_side = side;
    }
    shared
        .log
        .lock()
        .unwrap()
        .summary(format!("PT: comparison traced={on} side={side}"));
}

#[cfg(test)]
mod pub_probe;

#[cfg(test)]
mod castle_probe;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires stock Daventry data in KQ8_GAME_DIR"]
    fn daventry_water_material() {
        check_water_material("Daventry", 197);
    }

    #[test]
    #[ignore = "requires stock Swamp data in KQ8_GAME_DIR"]
    fn swamp_water_material() {
        check_water_material("Swamp", 676 + 153);
    }

    #[test]
    #[ignore = "requires stock IceWorld data in KQ8_GAME_DIR"]
    fn ice_world_water_material() {
        use kq8_data::envinfo::{FAST_POISON, POISON, WATER};
        let game = kq8_data::GameDir::open(std::env::var_os("KQ8_GAME_DIR").unwrap()).unwrap();
        let world = load::World::open(&game, "IceWorld").unwrap();
        let mut log = Log::create("water-material-IceWorld").unwrap();
        log.quiet = true;
        let ground = load::load_ground(&game, &world, &mut log).unwrap();
        let water = ground.terrain.square_flags.iter().copied().filter(|f| f & WATER != 0);
        assert_eq!(water.clone().count(), 272);
        for flags in water {
            assert_ne!(flags & (POISON | FAST_POISON), 0);
            assert!(!reflective_water(flags));
        }
        assert!(terrain_vertices(&ground, true).iter().all(|v| v[1][3] >= 0.));
    }

    fn check_water_material(name: &str, squares: usize) {
        let game = kq8_data::GameDir::open(std::env::var_os("KQ8_GAME_DIR").unwrap()).unwrap();
        let world = load::World::open(&game, name).unwrap();
        let mut log = Log::create(&format!("water-material-{name}")).unwrap();
        log.quiet = true;
        let ground = load::load_ground(&game, &world, &mut log).unwrap();
        // Locate a dry bank looking north over several water squares.
        let (width, _) = ground.terrain.squares();
        let size = ground.terrain.settings.square_size();
        let flags = &ground.terrain.square_flags;
        let (i, span) = (0..flags.len()).filter(|&i| !reflective_water(flags[i]))
            .map(|i| (i, flags[i..].iter().step_by(width).skip(1).take_while(|&&f| reflective_water(f)).count()))
            .max_by_key(|&(_, span)| span).unwrap();
        println!("{name} bank x={} y={} span={span}", (i % width) as f32 * size + size * 0.5, (i / width) as f32 * size + size * 0.9);
        let tagged = terrain_vertices(&ground, true);
        let matte = terrain_vertices(&ground, false);
        let wet = tagged.iter().filter(|v| v[1][3] < 0.).count();
        println!("{name} wet triangles={} total={}", wet / 3, tagged.len() / 3);
        assert_eq!(wet, squares * 6);
        assert_eq!(tagged.len(), matte.len());
        for (mut a, b) in tagged.into_iter().zip(matte) {
            a[1][3] = 0.;
            assert_eq!(a, b);
        }
    }

    #[test]
    fn fog_water_survives_the_swamp_cure() {
        use kq8_data::envinfo::{FAST_POISON, FIRE, ICE, POISON, SWAMP, WATER};
        for wet in [SWAMP, WATER] {
            assert!(reflective_water(wet));
        }
        for dry in [0, POISON, FAST_POISON, ICE | WATER, FIRE | SWAMP] {
            assert!(!reflective_water(dry));
        }
    }

    #[test]
    fn fixture_requires_a_closed_shell_and_its_own_active_light() {
        let [a, b, c, d] = [Vec3::X, Vec3::Y, Vec3::Z, -Vec3::ONE].map(|p| p.to_array());
        let shell = [a, b, c, a, d, b, b, d, c, c, d, a];
        assert!(encloses_light(&shell, Vec3::ZERO));
        assert!(!encloses_light(&shell[3..], Vec3::ZERO));
        assert!(!encloses_light(&shell, Vec3::splat(0.5)));
        let lights = [("Lamp.01".into(), [0.; 3], [1.; 3], 0., 100.)];
        let points = surface_points(&lights, &PtLights::default(), 0.);
        assert!(encloses_source(&shell, "lamp.01", &points));
        assert!(!encloses_source(&shell, "lamp.02", &points));
        assert!(!encloses_source(&shell, "lamp.01", &[]));
    }

    #[test]
    fn prop_shadow_tracks_instances_and_clears_after_removal() {
        let mut props = PropMeshes::default();
        let id = Handle::<Mesh>::default().id();
        props.triangles.insert(id, vec![[0.; 3], [1.,0.,0.], [0.,1.,0.], [0.; 3], [0.; 3], [0.; 3]]);
        let first = (id, GlobalTransform::IDENTITY);
        let second = (id, GlobalTransform::from_translation(Vec3::X));
        props.update_shadows(vec![first, second]);
        assert_eq!(props.shadows.len(), 6);
        assert_eq!(props.shadows[3], [1.,0.,0.]);
        let last = props.shadows.clone();
        props.update_shadows(vec![first, second]);
        assert!(Arc::ptr_eq(&last, &props.shadows));
        props.update_shadows(vec![second]);
        assert_eq!(props.shadows.as_slice(), &last[3..]);
        props.update_shadows(vec![]);
        assert!(props.shadows.is_empty());
    }

    #[test]
    fn prop_pine_samples_exposed_middle_without_extra_shadow_faces() {
        let face = kq8_data::shape::Triangle {
            positions: [[0., 0., 0.], [800., 0., 0.], [0., 400., 1200.]],
            uvs: [[0., 0.], [1., 0.], [0., 1.]],
            normals: [[0., -1., 0.]; 3],
            material: 0, node: 0, face: 0, part_ball: [0.; 4],
        };
        let mut mesh = crate::model_mesh(&[face], crate::Lighting::Smooth, [0.; 3]);
        let handle = Handle::default();
        let mut props = PropMeshes::default();
        props.register(&handle, &mut mesh, Some(&[face]));
        assert_eq!(props.triangles[&handle.id()].len(), 3);
        assert_eq!(props.parts[&handle.id()].len(), 15);
        let faces = pine_faces(&[face]);
        assert_eq!(faces.len(), 16);
        assert!(faces.iter().any(|t| t.positions.contains(&[200., 200., 600.])));
        for t in faces {
            let [a, b, c] = t.uvs.map(Vec2::from);
            assert_eq!((b - a).perp_dot(c - a), 1. / 16.);
            for ([x, y, z], [u, v]) in t.positions.into_iter().zip(t.uvs) {
                assert_eq!([x, y, z], [800. * u, 400. * v, 1200. * v]);
            }
        }
    }

    #[test]
    fn prop_corners_merge_only_when_position_and_normal_agree() {
        use bevy::mesh::{PrimitiveTopology, VertexAttributeValues};
        let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0f32; 3], [0.; 3], [0.; 3], [1.; 3]])
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[1f32,0.,0.], [1.,0.,0.], [0.,1.,0.], [0.,1.,0.]]);
        let mut props = PropMeshes::default();
        let handle = Handle::default();
        props.register(&handle, &mut mesh, None);
        assert_eq!(props.parts[&handle.id()].len(), 3);
        let Some(VertexAttributeValues::Uint32(ids)) = mesh.attribute(crate::object_light::ATTRIBUTE_RECEIVER) else { panic!() };
        assert_eq!(ids, &[0, 0, 1, 2]);
    }

    #[test]
    fn connor_shadow_requires_third_person_solid_and_enabled() {
        use crate::shadow_view::connor_casts_shadow;
        assert!(connor_casts_shadow(1, false, false));
        assert!(!connor_casts_shadow(14, false, false));
        assert!(!connor_casts_shadow(15, true, false));
        assert!(!connor_casts_shadow(15, false, true));
    }

    #[test]
    fn shadow_fill_controls_keep_flat_and_occluded_levels_comparable() {
        let opts = PtLights::default();
        assert_eq!(opts.fill_mode, FillMode::Occluded);
        assert_eq!(opts.fill_mode.next(), FillMode::Off);
        assert_eq!(FillMode::Off.params(0.02), [0., 0.]);
        assert_eq!(FillMode::Off.next().params(0.02), [0.02, 0.]);
        assert_eq!(FillMode::Flat.next().params(0.02), [0.02, 0.7]);
        assert_eq!(
            [0.005, 0.01, 0.02, 0.04, 0.015].map(next_fill),
            [0.01, 0.02, 0.04, 0.005, 0.02]
        );
    }

    #[test]
    fn material_cycle_returns_to_original() {
        use BounceMaterial::*;
        assert_eq!(BounceMaterial::default(), Original);
        assert_eq!(Original.next(), Corrected);
        assert_eq!(Corrected.next(), Neutral);
        assert_eq!(Neutral.next(), Original);
    }

    #[test]
    fn depth_cycle_wraps_and_reverses() {
        assert_eq!(
            crate::BOUNCE_COUNTS.map(|n| step_depth(n, false)),
            [1, 2, 3, 4, 8, 0]
        );
        assert_eq!(
            crate::BOUNCE_COUNTS.map(|n| step_depth(n, true)),
            [8, 0, 1, 2, 3, 4]
        );
    }

    #[test]
    fn surface_lights_track_animation_and_owner_filter() {
        let mut lights = vec![(
            "Lamp01.13".to_string(),
            [100., 200., 300.],
            [0.25, 0.2, 0.],
            1000.,
            1500.,
        )];
        let mut opts = PtLights::default();
        let p = surface_points(&lights, &opts, 0.);
        assert_eq!(p[0].position, [1., 3., -2., 10.]);
        assert_eq!(p[0].colour, [1., 0.25, 0., 15.]);
        lights[0].2[0] = 0.125;
        assert_eq!(surface_points(&lights, &opts, 0.)[0].colour[0], 0.5);
        assert!(surface_points(&[], &opts, 0.).is_empty());
        let node = ("other".to_string(), [0.; 3], [0.25; 3], 300., 500.);
        lights.extend(vec![node; 3]);
        assert_eq!(surface_points(&lights, &opts, 0.).len(), 4);
        opts.only = Some("OTHER".into());
        opts.power = 2.;
        let selected = surface_points(&lights, &opts, 0.);
        assert_eq!(selected.len(), 3);
        assert_eq!(selected[0].colour, [1., 1., 1., 5.]);
        opts.power = 0.;
        assert!(surface_points(&lights, &opts, 0.).is_empty());
    }

    #[test]
    fn pub_flames_vary_independently_without_a_shared_brightness_pulse() {
        let a = [196190., 266171., 12337.];
        let b = [197029., 266171., 12337.];
        let mut different = false;
        let mut prev = pub_flame(a, 0.);
        for i in 0..600 {
            let t = i as f64 / 60.;
            let level = pub_flame(a, t);
            assert!((0.644..=0.756).contains(&level));
            assert!((level - prev).abs() < 0.015);
            different |= (level - pub_flame(b, t)).abs() > 0.04;
            prev = level;
        }
        assert!(different);
        let mut lights = vec![("chandlir".into(), a, [0.2, 0.1, 0.], 300., 500.)];
        let mut opts = PtLights::default();
        let point = surface_points(&lights, &opts, 1.).remove(0);
        assert_eq!(point.falloff, [96., 15.25, 1., 0.]);
        assert_eq!(point.colour[0], 2. * point.colour[1]);
        lights[0].2 = [0.4, 0.2, 0.];
        assert_eq!(point.colour, surface_points(&lights, &opts, 1.)[0].colour);
        opts.range = 1.;
        assert_eq!(surface_points(&lights, &opts, 1.)[0].falloff[0], 8.);
        lights[0].0 = "chandlir.01".into();
        let other = surface_points(&lights, &PtLights::default(), 1.).remove(0);
        assert_eq!(other.falloff[0], 64.);
        assert_eq!(other.colour[0], 0.8);
    }

    #[test]
    fn surface_lights_bound_gpu_upload_and_skip_inactive_nodes() {
        assert_eq!(MAX_LIGHTS, crate::scene_lights::MAX_SCENE_LIGHTS);
        let node = ("point".to_string(), [0.; 3], [1.; 3], 0., 500.);
        let mut lights = vec![node; MAX_LIGHTS + 1];
        assert_eq!(
            surface_points(&lights, &PtLights::default(), 0.).len(),
            MAX_LIGHTS
        );
        lights[0].4 = 0.;
        lights[1].2 = [0.; 3];
        assert_eq!(
            surface_points(&lights, &PtLights::default(), 0.).len(),
            MAX_LIGHTS - 1
        );
    }

    #[test]
    fn opposite_screen_changes_do_not_cancel() {
        assert_eq!(
            screen_difference(&[30, 60, 90], &[54, 36, 90]),
            (1, 1, 16. / 3.)
        );
    }

    #[test]
    fn bounce_history_resets_and_drops_older_views_after_motion() {
        let mut state = BounceHistory::default();
        let mut params: SunParams = [[0.; 4]; HISTORY + 5];
        let clip = Mat4::from_cols(Vec4::X, Vec4::Y, -Vec4::W, Vec4::Z * 0.1);
        for n in 1..=5 {
            state.prepare(&mut params, clip, n);
            assert_eq!(params[HISTORY+4][1], (n-1).min(4) as f32);
        }
        let pan = clip * Mat4::from_translation(Vec3::X * 0.05);
        state.prepare(&mut params, pan, 6);
        assert_eq!(params[HISTORY+4], [1., 1., 1., 1.]);
        let transform = Mat4::from_cols_array_2d(params[HISTORY..HISTORY+4].try_into().unwrap());
        assert!((transform * pan).abs_diff_eq(clip, 1e-5));
        state.prepare(&mut params, pan, 7);
        assert_eq!(params[HISTORY+4][1], 1.);
        params[4][0] = 10.;
        state.prepare(&mut params, pan, 8);
        assert_eq!(params[HISTORY+4][1], 0.);
        params[8][0] = 1.;
        state.prepare(&mut params, pan, 9);
        assert_eq!(params[HISTORY+4][1], 0.);
        state.prepare(&mut params, pan, 1);
        assert_eq!(params[HISTORY+4][1], 0.);
    }

    #[test]
    fn bounce_cycle_preserves_direct_only_comparison() {
        let mut mode = Some(true);
        assert_eq!(next_sun_view(4, &mut mode), 4);
        assert_eq!(mode, Some(false));
        assert_eq!(next_sun_view(4, &mut mode), 0);
        assert_eq!(next_sun_view(0, &mut mode), 4);
        assert_eq!(mode, Some(true));
        let mut direct = None;
        assert_eq!(next_sun_view(4, &mut direct), 0);
        assert_eq!(next_sun_view(0, &mut direct), 4);
        assert_eq!(direct, None);
    }

    #[test]
    fn sunlight_points_up_and_back_toward_source() {
        let direction = direction_to_sun([0., 1., -0.66]).unwrap();
        assert!(direction.is_normalized());
        assert!(direction.y > 0.55 && direction.z > 0.83);
        assert_eq!(direction_to_sun([0.; 3]), None);
    }

    #[test]
    fn display_axes_match_shader_metres() {
        let mut vertices = [[[100., 200., 300., 0.], [0.5; 4]]];
        display_coordinates(&mut vertices);
        assert_eq!(vertices[0], [[1., 3., -2., 0.], [0.5; 4]]);
    }

    #[test]
    fn surface_cycle_includes_comparison() {
        assert_eq!([1, 2, 3, 0].map(next_view), [2, 3, 0, 1]);
    }

    #[test]
    fn comparison_keeps_dynamic_map_pair() {
        let map = |n| LightMap::with_size(n, 100.);
        let mut l = light_view::GroundLight::new(map(2), map(3), light_view::LightMode::X1, true);
        l.install_trace(map(4));
        l.toggle_dynamic();
        assert_eq!(l.map.side, 4);
        assert_eq!(l.swap_trace(), Some(false));
        assert_eq!(l.map.side, 3);
        l.toggle_dynamic();
        assert_eq!(l.map.side, 2);
        assert_eq!(l.swap_trace(), Some(true));
        assert_eq!(l.map.side, 4);
        assert_eq!(packed([1., 0., 0., 0.]), 0x0f00);
    }

    #[test]
    fn hotkey_sync_writes_all_thirteen_options_to_menu_settings() {
        use kq8_core::kq8r_settings::{
            Kq8rSettings, RayTracingFill, RayTracingFillLevel, RayTracingLightPower,
            RayTracingLightReach, RayTracingMaterial, RayTracingMode,
        };
        let control = BounceControl {
            mode: RayTracingMode::Bounce,
            depth: 3,
            material: BounceMaterial::Neutral,
            hidden: true,
            filtered: false,
            water: true,
            metal: true,
            plate: false,
            lights: PtLights {
                fill_mode: FillMode::Flat,
                fill: 0.04,
                range: 12.0,
                power: 2.0,
                only: None,
            },
            lights_enabled: false,
        };
        let mut settings = Kq8rSettings::default();
        write_control_to_settings(&control, Some(4), Some(true), &mut settings);
        assert_eq!(settings.rt_mode, RayTracingMode::Bounce);
        assert_eq!(settings.rt_bounces, 3);
        assert_eq!(settings.rt_material, RayTracingMaterial::Neutral);
        assert!(!settings.rt_indirect_filter);
        assert!(!settings.rt_local_lights);
        assert_eq!(settings.rt_light_reach, RayTracingLightReach::X12);
        assert_eq!(settings.rt_light_power, RayTracingLightPower::X2);
        assert_eq!(settings.rt_shadow_fill, RayTracingFill::Flat);
        assert_eq!(settings.rt_shadow_fill_level, RayTracingFillLevel::L004);
        assert!(settings.rt_water_reflections);
        assert!(settings.rt_metal_highlights);
        assert!(!settings.rt_plate_scales);
        assert!(!settings.rt_stats_overlay);

        write_control_to_settings(&control, Some(4), Some(false), &mut settings);
        assert_eq!(settings.rt_mode, RayTracingMode::DirectSun);
        write_control_to_settings(&control, Some(0), Some(false), &mut settings);
        assert_eq!(settings.rt_mode, RayTracingMode::Off);
    }
}
