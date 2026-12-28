//! Daventry sunlight and diffuse bounce, diagnostics and the earlier terrain bake.
//! The normal ground renderer owns both the result and the comparison map.
use crate::{light_view, load, BounceMaterial, Log, Shared};
use bevy::prelude::*;
use kq8_data::{lightmap::LightMap, lights::Lights};
use kq8_pt_lab::scene::Vertex;
use std::time::Instant;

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

fn triangles(ground: &load::Ground, objects: &load::Objects) -> (Vec<Vertex>, usize) {
    let mut vertices = Vec::new();
    for group in &ground.groups {
        let rgb = paint(&group.look).unwrap_or([0.17, 0.18, 0.12, 0.]);
        for t in &group.triangles {
            add(&mut vertices, t.positions, rgb);
        }
    }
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
            // Only the measurement draw reads this spare channel.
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
    _scene: kq8_pt_lab::scene::Scene,
    sunlight: Option<SunFrame>,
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
    if !name.eq_ignore_ascii_case("Daventry") {
        report(format!("display rays skipped in {name}"));
        return;
    }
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
    let (mut vertices, ground_count) = triangles(ground, objects);
    display_coordinates(&mut vertices);
    let buildings = vertices.len() / 3 - ground_count;
    match kq8_pt_lab::probe::build(device, queue, &vertices, ground_count) {
        Ok((scene, [g, b])) => {
            let sunlight = if direct_sun {
                match kq8_pt_lab::sunlight::Sunlight::new(device, &scene, vertices.len() as u32) {
                    Ok(pass) => setup_sun(world, pass, bounce, objects),
                    Err(e) => {
                        report(format!("sunlight unavailable: {e}, keeping original maps"));
                        None
                    }
                }
            } else {
                None
            };
            world.insert_resource(DisplayScene {
                _scene: scene,
                sunlight,
            });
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
    let (mut vertices, terrain) = triangles(ground, objects);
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

use bevy::render::{
    render_asset::RenderAssets,
    renderer::{RenderDevice, RenderQueue},
    texture::GpuImage,
    view::ExtractedView,
    Extract, ExtractSchedule, Render, RenderApp, RenderSystems,
};
use kq8_pt_lab::sunlight::{Sunlight, HEIGHT, WIDTH};
use std::sync::Arc;

#[derive(Resource, Clone)]
struct SunFrame {
    pass: Arc<Sunlight>,
    // None keeps the two-way --pt-sun comparison.
    bounce: Option<bool>,
    depth: u32,
    material: BounceMaterial,
    pub_center: Option<Vec3>,
    timing: Arc<std::sync::Mutex<PassTime>>,
    target: Handle<Image>,
    light: [[f32; 4]; 3],
    lamp: [[f32; 4]; 2],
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
    let mut image = Image::new_uninit(
        Extent3d {
            width: WIDTH,
            height: HEIGHT,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        TextureFormat::Rgba16Float,
        bevy::asset::RenderAssetUsages::default(),
    );
    image.texture_descriptor.usage =
        TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC;
    let target = world.resource_mut::<Assets<Image>>().add(image);
    let mut light = world.resource_mut::<crate::object_light::ObjectLight>();
    light.sun_image = Some(target.clone());
    light.surface_view = Some(4);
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
    Some(SunFrame {
        pass: Arc::new(pass),
        bounce: bounce.then_some(true),
        depth: 1,
        material: BounceMaterial::Original,
        pub_center,
        timing: default(),
        lamp: [[0.; 4]; 2],
        target,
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
    depth: u32,
    material: BounceMaterial,
    hidden: bool,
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

fn step_depth(depth: u32, reverse: bool) -> u32 {
    let values = crate::BOUNCE_COUNTS;
    let i = values.iter().position(|&n| n == depth).unwrap_or(1);
    values[(i + if reverse { values.len() - 1 } else { 1 }) % values.len()]
}

fn bounce_label(
    display: Option<Res<DisplayScene>>,
    control: Res<BounceControl>,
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
    visibility.set_if_neq(if control.hidden {
        Visibility::Hidden
    } else {
        Visibility::Inherited
    });
    if control.hidden {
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
        format!(
            "{} {unit}   {:?}   Lighting GPU {cost}",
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

pub fn add_sun(app: &mut App, depth: Option<u32>, material: BounceMaterial) {
    if let Some(depth) = depth {
        app.insert_resource(BounceControl {
            depth,
            material,
            hidden: false,
        })
        .add_systems(
            Update,
            bounce_label
                .after(toggle)
                .run_if(crate::world_build::running),
        );
    }
    app.sub_app_mut(RenderApp)
        .add_systems(ExtractSchedule, extract_sun)
        .add_systems(Render, draw_sun.in_set(RenderSystems::PrepareBindGroups));
}

// Reuse the current animation frame, visibility and deletion decisions.
// GroundLights is shared with the wall and terrain lighting systems.
fn cottage_lamp(dynamic: bool, lights: &[crate::scene_lights::GroundLight]) -> [[f32; 4]; 2] {
    if dynamic {
        if let Some((_, position, colour, begin, end)) = lights
            .iter()
            .find(|l| l.0.eq_ignore_ascii_case("lamp01.13"))
        {
            let pos = Vec3::from(crate::to_bevy(*position, [0.; 3]));
            // Experimental flame tint and strength in linear light.
            let flame = Vec3::from(*colour) * Vec3::new(4., 1.25, 0.45);
            return [
                pos.extend(begin / crate::UNITS_PER_METRE).to_array(),
                flame.extend(end / crate::UNITS_PER_METRE).to_array(),
            ];
        }
    }
    [[0.; 4]; 2]
}

fn extract_sun(
    mut commands: Commands,
    scene: Extract<Option<Res<DisplayScene>>>,
    control: Extract<Option<Res<BounceControl>>>,
    sources: Extract<Option<Res<crate::scene_lights::GroundLights>>>,
    ground: Extract<Option<Res<light_view::GroundLight>>>,
    lights: Extract<Option<Res<crate::object_light::ObjectLight>>>,
) {
    if lights.as_ref().is_some_and(|l| l.surface_view == Some(4)) {
        if let Some(frame) = scene.as_ref().and_then(|s| s.sunlight.as_ref()) {
            let mut current = frame.clone();
            if let Some(control) = control.as_ref() {
                current.depth = control.depth;
                current.material = control.material;
            }
            if let Some(sources) = sources.as_ref() {
                current.lamp = cottage_lamp(
                    frame.bounce == Some(true) && ground.as_ref().is_some_and(|g| g.dynamic),
                    &sources.0,
                );
            }
            commands.insert_resource(current);
            return;
        }
    }
    commands.remove_resource::<SunFrame>();
}

fn draw_sun(
    frame: Option<Res<SunFrame>>,
    views: Query<&ExtractedView, With<Camera3d>>,
    images: Res<RenderAssets<GpuImage>>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut progress: Local<(Option<AssetId<Image>>, Option<(u32, BounceMaterial)>, u64)>,
) {
    let Some(frame) = frame else {
        progress.0 = None;
        return;
    };
    let Ok(view) = views.single() else { return };
    let Some(target) = images.get(&frame.target) else {
        return;
    };
    let clip = view
        .clip_from_world
        .unwrap_or_else(|| view.clip_from_view * view.world_from_view.to_matrix().inverse());
    let mut params = [[0.; 4]; 10];
    params[..4].copy_from_slice(&clip.to_cols_array_2d());
    params[4] = view.world_from_view.translation().extend(1.).to_array();
    params[5..8].copy_from_slice(&frame.light);
    params[8..].copy_from_slice(&frame.lamp);
    let bounce = frame.bounce == Some(true);
    params[5][3] = if bounce { 1. } else { 0. };
    let settings = bounce.then_some((frame.depth, frame.material));
    params[6][3] = if bounce { frame.depth as f32 } else { 0. };
    params[7][3] = frame.material as u8 as f32;
    let near_pub = bounce
        && frame
            .pub_center
            .is_some_and(|pos| pos.distance(view.world_from_view.translation()) < 270.);
    if progress.0 != Some(frame.target.id()) || progress.1 != settings {
        *progress = (Some(frame.target.id()), settings, 0);
    }
    progress.2 += 1;
    let n = progress.2;
    if n == 1 || n == 62 || (n < 180 && n % 15 == 0) {
        frame.shared.log.lock().unwrap().summary(format!(
            "PT: lamp01.13 frame={n} position_begin={:?} flame_fade={:?}",
            params[8], params[9]
        ));
    }
    match frame.pass.draw(
        device.wgpu_device(),
        &queue,
        &target.texture,
        &params,
        n,
        near_pub,
    ) {
        Ok(Some((report, median))) => {
            *frame.timing.lock().unwrap() =
                median.map_or(PassTime::Unavailable, PassTime::Measured);
            frame.shared.log.lock().unwrap().summary(format!(
                "PT: sun frame={n} bounce={bounce} depth={} material={:?} {report}",
                params[6][3], frame.material
            ));
        }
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

pub fn toggle(
    mut commands: Commands,
    mut sample: Local<Option<(u8, &'static str)>>,
    comparison: Local<FrameComparison>,
    keys: Res<ButtonInput<KeyCode>>,
    mut scheduled: ResMut<crate::gui_view::KeyAt>,
    sim: Option<Res<crate::connor_view::ConnorSim>>,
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
            measure_frame(&mut commands, name, comparison.clone());
            *sample = None;
        } else {
            *sample = Some((delay - 1, name));
        }
    }
    let test = sim.and_then(|s| {
        scheduled.0.iter().position(|(k, n)| {
            ["pt", "pt-depth", "pt-material"]
                .iter()
                .any(|name| k.eq_ignore_ascii_case(name))
                && s.updates >= *n
        })
    });
    let scripted = test.map(|index| scheduled.0.remove(index).0);
    let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
    let material_step = (shift && keys.just_pressed(KeyCode::BracketRight) && control.is_some())
        || scripted
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case("pt-material"));
    let step = material_step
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
        if keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::ControlRight) {
            control.hidden = !control.hidden;
            return;
        }
        if material_step {
            control.material = control.material.next();
        } else {
            control.depth = step_depth(control.depth, shift);
        }
        frame.bounce = Some(true);
        frame.timing = default();
        shared.log.lock().unwrap().summary(format!(
            "PT: selected {} bounces material={:?}",
            control.depth, control.material
        ));
        if scene.surface_view == Some(4) {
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
        scene.surface_view = Some(view);
        for (_, m) in materials.iter_mut() {
            m.settings.surface_view = view;
        }
        for (_, m) in walls.iter_mut() {
            m.settings.surface_view = view;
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
mod tests {
    use super::*;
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
    fn cottage_light_tracks_animation_and_switches_off() {
        let mut lights = vec![(
            "Lamp01.13".to_string(),
            [100., 200., 300.],
            [0.25, 0.2, 0.],
            1000.,
            1500.,
        )];
        let off = [[0.; 4]; 2];
        assert_eq!(
            cottage_lamp(true, &lights),
            [[1., 3., -2., 10.], [1., 0.25, 0., 15.]]
        );
        lights[0].2[0] = 0.125;
        assert_eq!(cottage_lamp(true, &lights)[1][0], 0.5);
        assert_eq!(cottage_lamp(false, &lights), off);
        assert_eq!(cottage_lamp(true, &[]), off);
        lights[0].0 = "lamp01.02".into();
        assert_eq!(cottage_lamp(true, &lights), off);
    }

    #[test]
    fn opposite_screen_changes_do_not_cancel() {
        assert_eq!(
            screen_difference(&[30, 60, 90], &[54, 36, 90]),
            (1, 1, 16. / 3.)
        );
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
}
