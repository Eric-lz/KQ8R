//! One sun depth pass for Enhanced mode. All coordinates here are game units.
use crate::{anim_view, object_light::ObjectLight, shadow_view, world_build};
use bevy::{
    asset::RenderAssetUsages,
    camera::visibility::RenderLayers,
    prelude::*,
    render::{
        extract_resource::{ExtractResource, ExtractResourcePlugin},
        render_asset::RenderAssets,
        renderer::{RenderDevice, RenderQueue},
        storage::ShaderBuffer,
        texture::GpuImage,
        Render, RenderApp, RenderSystems,
    },
};
use kq8_core::{
    kq8r_settings::{GameMode, ShadowQuality},
    shadow,
};
use std::sync::Arc;

const SPAN: f32 = 30000.;
/// Three depth-peeled building/caster bands so shadows never leak through
/// solid roofs, walls, or upper floors while indoor casters still shadow the
/// floor beneath them:
///   layers 0..3 = nearest caster depth per band (c0, c1, c2)
///   layers 3..6 = nearest building occluder depth per band (b0, b1, b2)
pub const BANDS: u32 = 3;
pub const TOTAL_LAYERS: u32 = BANDS * 2;
/// Minimum depth gap when peeling building layer `b_{k}` behind `b_{k-1}`
/// (game units / (2 * SPAN)). 480 game units collapses thin roofs, walls, and
/// floor slabs into one layer while separating distinct stories.
const BLDG_PEEL_GAP: f32 = 480. / (2. * SPAN);
/// Minimum depth gap when peeling caster layer `c_{k}` behind `b_{k-1}`.
/// 30 game units keeps casters close to ceilings or bridges shadowing cleanly
/// while blocking casters on/above the occluder.
const CASTER_PEEL_GAP: f32 = 30. / (2. * SPAN);
const SHADOW_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth16Unorm;
type Triangle = [shadow::V3; 3];

fn map_side(quality: ShadowQuality) -> u32 {
    match quality {
        ShadowQuality::Off => 1, // disabled placeholder for the shared shaders
        ShadowQuality::Medium => 2048,
        ShadowQuality::High => 4096,
    }
}

#[derive(Resource, Clone, Debug, Default)]
pub struct Bindings {
    pub image: Handle<Image>,
    pub rows: Handle<ShaderBuffer>,
}

#[derive(Resource, ExtractResource, Clone, Default)]
#[extract_app(RenderApp)]
struct Frame {
    side: u32,
    image: Handle<Image>,
    vertices: Arc<Vec<Triangle>>,
    buildings: Arc<Vec<Triangle>>,
    buildings_version: u64,
    rows: [[f32; 4]; 3],
}

fn buffer(rows: [[f32; 4]; 3]) -> ShaderBuffer {
    ShaderBuffer::new(rows.to_vec(), RenderAssetUsages::default())
}

fn depth_image(side: u32) -> Image {
    let mut image = Image::new_uninit(
        wgpu::Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: TOTAL_LAYERS,
        },
        wgpu::TextureDimension::D2,
        SHADOW_FORMAT,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.usage =
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
    image
}

pub fn install(app: &mut App, mode: GameMode, quality: ShadowQuality) {
    let side = map_side(if mode.is_original() {
        ShadowQuality::Off
    } else {
        quality
    });
    let image = app
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(depth_image(side));
    let rows = app
        .world_mut()
        .resource_mut::<Assets<ShaderBuffer>>()
        .add(buffer(default()));
    let bindings = Bindings {
        image: image.clone(),
        rows,
    };
    app.world_mut().resource_mut::<ObjectLight>().shadows = bindings.clone();
    app.insert_resource(bindings);
    if mode.is_original() {
        app.add_systems(
            PostUpdate,
            (anim_view::shadow_draw, shadow_view::object_shadow_draw)
                .after(bevy::transform::TransformSystems::Propagate)
                .run_if(world_build::running),
        );
        return;
    }
    app.insert_resource(Frame {
        side,
        image,
        ..default()
    })
    .init_resource::<crate::smooth_view::ShadowJoins>()
    .add_plugins(ExtractResourcePlugin::<Frame>::default())
    .add_systems(
        PostUpdate,
        (
            switch_renderer,
            (
                collect.run_if(improved),
                (anim_view::shadow_draw, shadow_view::object_shadow_draw)
                    .run_if(bevy::ecs::schedule::common_conditions::not(improved)),
            ),
        )
            .chain()
            .after(bevy::transform::TransformSystems::Propagate)
            .run_if(world_build::running),
    );
    app.sub_app_mut(RenderApp)
        .add_systems(Render, draw.in_set(RenderSystems::PrepareBindGroups));
}

/// A cached classic mesh. Keep its own Visibility state when switching
/// renderers so stationary objects need no rebuild on switching back.
#[derive(Component)]
pub struct ProjectedShadow;

fn improved(menu: Option<Res<crate::menu_view::MenuView>>) -> bool {
    menu.is_none_or(|m| m.kq8r_settings.improved_shadows != ShadowQuality::Off)
}

fn switch_renderer(
    menu: Option<Res<crate::menu_view::MenuView>>,
    mut previous: Local<Option<ShadowQuality>>,
    mut images: ResMut<Assets<Image>>,
    mut light: ResMut<ObjectLight>,
    mut ground: ResMut<Assets<crate::ground_haze::GroundMaterial>>,
    mut buildings: ResMut<Assets<crate::building_light::BuildingMaterial>>,
    mut frame: ResMut<Frame>,
    mut bindings: ResMut<Bindings>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    projected: Query<Entity, With<ProjectedShadow>>,
    mut commands: Commands,
    shared: Res<crate::Shared>,
) {
    let quality = menu.as_ref().map_or(ShadowQuality::default(), |m| {
        m.kq8r_settings.improved_shadows
    });
    if *previous == Some(quality) {
        return;
    }
    *previous = Some(quality);
    let enabled = quality != ShadowQuality::Off;
    let side = map_side(quality);
    if frame.side != side {
        // The same handle goes to this frame, all live receivers, and
        // future materials (including those created after a world change).
        let image = images.add(depth_image(side));
        frame.side = side;
        frame.image = image.clone();
        bindings.image = image.clone();
        light.shadows.image = image.clone();
        for (_, material) in ground.iter_mut() {
            material.shadow_map = image.clone();
        }
        for (_, material) in buildings.iter_mut() {
            material.shadow_map = image.clone();
        }
    }
    if !enabled {
        frame.vertices = default();
        frame.rows = default();
        *buffers.get_mut(&bindings.rows).unwrap() = buffer(frame.rows);
    }
    for entity in &projected {
        if enabled {
            commands.entity(entity).insert(RenderLayers::none());
        } else {
            commands.entity(entity).remove::<RenderLayers>();
        }
    }
    let renderer = if enabled {
        "sun map"
    } else {
        "original projections"
    };
    shared.log.lock().unwrap().summary(format!(
        "Improved Shadows = {quality:?}, renderer = {renderer}, size = {side}x{side}, cached projections = {}",
        projected.iter().count()
    ));
}

// Two axes across the sun's view, one along the rays. Snap the first two
// to whole texels so walking does not move the grid across stationary models.
fn projection(center: Vec3, dir: Vec3, side: u32) -> [[f32; 4]; 3] {
    let right = dir
        .cross(if dir.z.abs() > 0.99 { Vec3::Y } else { Vec3::Z })
        .normalize();
    let axis = |v: Vec3| {
        let step = SPAN / side as f32;
        let offset = (v.dot(center) / step).round() * step;
        (v.extend(-offset) * (2. / SPAN)).to_array()
    };
    [
        axis(right),
        axis(dir.cross(right)),
        (dir.extend(SPAN - dir.dot(center)) / (2. * SPAN)).to_array(),
    ]
}

/// Match object_light.wesl model_corner. The tag holds the current node,
/// six bits of progress toward its successor and a one-based join index.
fn smooth_part(
    pack: &kq8_data::anim_pack::Pack,
    tag: u32,
    topology: u32,
    at: &GlobalTransform,
    joins: &[(u32, f32)],
    out: &mut Vec<Triangle>,
) {
    use kq8_data::anim_pack::{place, NodeFrame};
    let node = &pack.node_frames[(tag & 0x3_ffff) as usize];
    let amount = ((tag >> 18) & 63) as f32 / 63.0;
    let next = &pack.node_frames[node.next as usize];
    let join = (tag >> 24)
        .checked_sub(1)
        .and_then(|index| joins.get(index as usize))
        .filter(|(_, weight)| *weight < 1.)
        .and_then(|&(old, weight)| Some((pack.node_frames.get(old as usize)?, weight)));
    let mesh = &pack.topologies[topology as usize];
    let center = [node.ball[0], node.ball[1], node.ball[2]];
    let corners: Vec<_> = mesh
        .corners
        .iter()
        .map(|corner| {
            let point = |n: &NodeFrame| {
                Vec3::from(place(n, pack.points[(n.points + corner.point) as usize]))
            };
            let mut p = point(node);
            if amount > 0. {
                p = p.lerp(point(next), amount);
            }
            if let Some((old, weight)) = join {
                p = point(old).lerp(p, weight);
            }
            let world = at.transform_point(Vec3::from(crate::to_bevy(p.to_array(), center)));
            (Vec3::new(world.x, -world.z, world.y) * crate::UNITS_PER_METRE).to_array()
        })
        .collect();
    out.extend(mesh.indices.as_chunks::<3>().0.iter().map(|t| {
        [
            corners[t[0] as usize],
            corners[t[2] as usize],
            corners[t[1] as usize],
        ]
    }));
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn collect(
    mut frame: ResMut<Frame>,
    bindings: Res<Bindings>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    light: Res<ObjectLight>,
    world: Res<shadow_view::ShadowWorld>,
    body: Query<(&GlobalTransform, &Visibility), With<crate::connor_view::ConnorBody>>,
    connor: Option<Res<crate::connor_view::ConnorSim>>,
    sim: Option<Res<anim_view::AnimSim>>,
    doors: Option<Res<crate::door_view::DoorSim>>,
    roots: Query<(
        Entity,
        &crate::draw_distance::DistanceTest,
        Has<bevy::app::Propagate<RenderLayers>>,
    )>,
    children: Query<&Children>,
    parts: shadow_view::PartQuery,
    visibility: Query<&Visibility>,
    meshes: Res<Assets<Mesh>>,
    sources: Option<Res<shadow_view::FrameSources>>,
    (mut stats, gpu, tags, joins, buildings, mut bldg_cache): (
        Local<Stats>,
        Option<Res<crate::anim_gpu::AnimGpu>>,
        Query<&bevy::mesh::MeshTag>,
        Res<crate::smooth_view::ShadowJoins>,
        Option<Res<shadow_view::BuildingShadows>>,
        Local<BuildingCache>,
    ),
) {
    let start = std::time::Instant::now();
    if let Some(buildings) = buildings {
        if buildings.is_changed() || !bldg_cache.ready {
            let mut tris = Vec::new();
            for (_, b) in &buildings.0 {
                for s in &b.surfaces {
                    tris.extend_from_slice(&s.triangles);
                }
            }
            bldg_cache.vertices = Arc::new(tris);
            bldg_cache.version = bldg_cache.version.wrapping_add(1);
            bldg_cache.ready = true;
        }
    } else if bldg_cache.ready {
        bldg_cache.vertices = Arc::new(Vec::new());
        bldg_cache.version = bldg_cache.version.wrapping_add(1);
        bldg_cache.ready = false;
    }
    let dir = Vec3::from(shadow::direction(light.lights.suns.first().map(|s| s.aim)));
    let actor = body.iter().next();
    let center = actor.map_or(Vec3::ZERO, |(at, _)| {
        let p = at.translation();
        Vec3::new(p.x, -p.z, p.y) * crate::UNITS_PER_METRE
    });
    let empty = shadow_view::FrameSources::default();
    let sources = sources.as_deref().unwrap_or(&empty);
    let mut triangles = Vec::new();
    let mut animated = 0;
    if world.allow {
        let smooth = gpu.as_deref().filter(|_| crate::smooth_view::on());
        let add_part = |part, out: &mut Vec<Triangle>| {
            if let Some(gpu) = smooth {
                if let (Ok((at, _, Some(slot))), Ok(tag)) = (parts.get(part), tags.get(part)) {
                    smooth_part(&gpu.pack, tag.value, slot.topology, at, &joins.0, out);
                    return;
                }
            }
            shadow_view::mesh_triangles(part, &parts, &meshes, sources, out);
        };
        anim_view::shadow_frames(
            sim.as_deref(),
            doors.as_deref(),
            connor.as_deref(),
            actor.is_some_and(|(_, v)| *v != Visibility::Hidden),
            world.mask,
            &visibility,
            |root| {
                if let Ok(parts) = children.get(root) {
                    for part in parts.iter() {
                        add_part(part, &mut triangles);
                    }
                }
            },
        );
        animated = triangles.len();
        let mut shown = Vec::new();
        for (root, test, off) in &roots {
            if off
                || test.character
                || !kq8_data::characters::casts_shadow(world.mask, test.shadow_mask, true, 256.)
            {
                continue;
            }
            shown.clear();
            shadow_view::shown_meshes(root, &children, &visibility, &parts, &mut shown);
            for &part in &shown {
                add_part(part, &mut triangles);
            }
        }
    }
    let rows = if triangles.is_empty() {
        default()
    } else {
        projection(center, dir, frame.side)
    };
    if frame.rows != rows {
        *buffers.get_mut(&bindings.rows).unwrap() = buffer(rows);
        frame.rows = rows;
    }
    if frame.buildings_version != bldg_cache.version || frame.buildings.len() != bldg_cache.vertices.len() {
        frame.buildings = bldg_cache.vertices.clone();
        frame.buildings_version = bldg_cache.version;
    }
    frame.vertices = Arc::new(triangles);
    stats.frames += 1;
    stats.ms += start.elapsed().as_secs_f64() * 1000.;
    if stats.allow != Some(world.allow) || stats.frames.is_multiple_of(60) {
        stats.allow = Some(world.allow);
        let side = frame.side;
        let line = format!(
            "Enhanced {side}x{side}x{TOTAL_LAYERS} span {SPAN} frame {} allowShadows {} smooth={} animated triangles {animated}, object triangles {}, building occluder triangles {}, average CPU preparation {:.3} ms",
            stats.frames, world.allow as u8, crate::smooth_view::on(), frame.vertices.len() - animated, frame.buildings.len(), stats.ms / stats.frames as f64,
        );
        if stats.log.is_none() {
            stats.log = crate::log::Log::create("shadow-map").ok();
        }
        if let Some(log) = &mut stats.log {
            log.detail(line);
        }
    }
}
#[derive(Default)]
struct BuildingCache {
    version: u64,
    ready: bool,
    vertices: Arc<Vec<Triangle>>,
}

#[derive(Default)]
struct Stats {
    frames: u64,
    ms: f64,
    allow: Option<bool>,
    log: Option<crate::log::Log>,
}

struct TextureCache {
    image_id: Option<AssetId<Image>>,
    views: [wgpu::TextureView; TOTAL_LAYERS as usize],
    /// Bind groups reading layers 0..TOTAL_LAYERS (we use layers 3, 4 for peeling).
    read_groups: [wgpu::BindGroup; (BANDS - 1) as usize],
}

struct Pass {
    base_pipeline: wgpu::RenderPipeline,
    bldg_peel_pipeline: wgpu::RenderPipeline,
    caster_peel_pipeline: wgpu::RenderPipeline,
    peel_layout: wgpu::BindGroupLayout,
    vertices: wgpu::Buffer,
    buildings: wgpu::Buffer,
    rows: wgpu::Buffer,
    uploaded_buildings_version: u64,
    bldg_rendered_version: u64,
    bldg_rows: [[f32; 4]; 3],
    bldg_image_id: Option<AssetId<Image>>,
    bldg_had_geometry: bool,
    textures: Option<TextureCache>,
}

fn vertex_buffer(device: &wgpu::Device, label: &str, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl Pass {
    fn new(device: &wgpu::Device) -> Self {
        let source = format!(
            r#"
@group(0) @binding(0) var prev_depth: texture_depth_2d;

@vertex fn vs(@location(0) p:vec3f, @location(1) x:vec4f, @location(2) y:vec4f, @location(3) z:vec4f) -> @builtin(position) vec4f {{
    let v = vec4f(p,1.);
    return vec4f(dot(x,v),dot(y,v),dot(z,v),1.);
}}

@fragment fn fs_bldg(@builtin(position) pos:vec4f) {{
    let prev = textureLoad(prev_depth, vec2i(pos.xy), 0);
    if pos.z <= prev + {BLDG_PEEL_GAP:.8} {{
        discard;
    }}
}}

@fragment fn fs_caster(@builtin(position) pos:vec4f) {{
    let prev = textureLoad(prev_depth, vec2i(pos.xy), 0);
    if pos.z <= prev + {CASTER_PEEL_GAP:.8} {{
        discard;
    }}
}}"#
        );
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Sun depth"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let vertices = wgpu::vertex_attr_array![0 => Float32x3];
        let rows = wgpu::vertex_attr_array![1 => Float32x4, 2 => Float32x4, 3 => Float32x4];
        let vertex_buffers = [
            Some(wgpu::VertexBufferLayout {
                array_stride: 12,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &vertices,
            }),
            Some(wgpu::VertexBufferLayout {
                array_stride: 48,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &rows,
            }),
        ];
        let depth_state = Some(wgpu::DepthStencilState {
            format: SHADOW_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: default(),
            bias: default(),
        });
        let base_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Sun depth base"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: default(),
                buffers: &vertex_buffers,
            },
            primitive: default(),
            depth_stencil: depth_state.clone(),
            multisample: default(),
            fragment: None,
            multiview_mask: None,
            cache: None,
        });
        let peel_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Sun depth peel layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let peel_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Sun depth peel pipeline layout"),
            bind_group_layouts: &[Some(&peel_layout)],
            immediate_size: 0,
        });
        let make_peel = |label, entry| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&peel_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs"),
                    compilation_options: default(),
                    buffers: &vertex_buffers,
                },
                primitive: default(),
                depth_stencil: depth_state.clone(),
                multisample: default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: default(),
                    targets: &[],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            base_pipeline,
            bldg_peel_pipeline: make_peel("Sun depth building peel", "fs_bldg"),
            caster_peel_pipeline: make_peel("Sun depth caster peel", "fs_caster"),
            peel_layout,
            vertices: vertex_buffer(device, "Sun caster vertices", 4096),
            buildings: vertex_buffer(device, "Sun building vertices", 4096),
            rows: vertex_buffer(device, "Sun projection rows", 48),
            uploaded_buildings_version: u64::MAX,
            bldg_rendered_version: u64::MAX,
            bldg_rows: [[f32::NAN; 4]; 3],
            bldg_image_id: None,
            bldg_had_geometry: false,
            textures: None,
        }
    }

    fn ensure_textures(
        &mut self,
        device: &wgpu::Device,
        texture: &wgpu::Texture,
        image_id: Option<AssetId<Image>>,
    ) {
        let reuse = image_id.is_some()
            && self
                .textures
                .as_ref()
                .is_some_and(|cache| cache.image_id == image_id);
        if !reuse {
            let views: [wgpu::TextureView; TOTAL_LAYERS as usize] = std::array::from_fn(|layer| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    label: Some("Sun depth layer"),
                    format: Some(SHADOW_FORMAT),
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    aspect: wgpu::TextureAspect::DepthOnly,
                    base_mip_level: 0,
                    mip_level_count: Some(1),
                    base_array_layer: layer as u32,
                    array_layer_count: Some(1),
                    ..default()
                })
            });
            let read_groups: [wgpu::BindGroup; (BANDS - 1) as usize] = std::array::from_fn(|k| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("Sun depth peel bind group"),
                    layout: &self.peel_layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&views[BANDS as usize + k]),
                    }],
                })
            });
            self.textures = Some(TextureCache {
                image_id,
                views,
                read_groups,
            });
        }
    }
}

fn draw(
    frame: Option<Res<Frame>>,
    images: Res<RenderAssets<GpuImage>>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut state: Local<Option<Pass>>,
) {
    let Some(frame) = frame else { return };
    if frame.vertices.is_empty() || (!frame.is_changed() && state.is_some()) {
        return;
    }
    let Some(image) = images.get(&frame.image) else {
        return;
    };
    let device = device.wgpu_device();
    let pass = state.get_or_insert_with(|| Pass::new(device));
    submit(
        pass,
        device,
        &queue,
        &image.texture,
        Some(frame.image.id()),
        &frame,
    );
}

fn submit(
    pass: &mut Pass,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    image_id: Option<AssetId<Image>>,
    frame: &Frame,
) {
    let caster_data = bytemuck::cast_slice(frame.vertices.as_slice());
    if pass.vertices.size() < caster_data.len() as u64 {
        pass.vertices = vertex_buffer(
            device,
            "Sun caster vertices",
            caster_data.len().next_power_of_two() as u64,
        );
    }
    if !caster_data.is_empty() {
        queue.write_buffer(&pass.vertices, 0, caster_data);
    }
    let bldg_count = frame.buildings.len() as u32;
    let has_buildings = bldg_count > 0;
    if pass.uploaded_buildings_version != frame.buildings_version {
        let bldg_data = bytemuck::cast_slice(frame.buildings.as_slice());
        if pass.buildings.size() < bldg_data.len() as u64 {
            pass.buildings = vertex_buffer(
                device,
                "Sun building vertices",
                bldg_data.len().next_power_of_two() as u64,
            );
        }
        if !bldg_data.is_empty() {
            queue.write_buffer(&pass.buildings, 0, bldg_data);
        }
        pass.uploaded_buildings_version = frame.buildings_version;
    }
    queue.write_buffer(&pass.rows, 0, bytemuck::bytes_of(&frame.rows));

    let same_image = image_id.is_some() && pass.bldg_image_id == image_id;
    let need_bldg = !same_image
        || pass.bldg_rendered_version != frame.buildings_version
        || pass.bldg_rows != frame.rows
        || pass.bldg_had_geometry != has_buildings;
    pass.ensure_textures(device, texture, image_id);
    let textures = pass.textures.as_ref().unwrap();
    let rows_buf = &pass.rows;

    let mut encoder = device.create_command_encoder(&default());
    let run_depth_pass = |encoder: &mut wgpu::CommandEncoder,
                          label: &str,
                          view: &wgpu::TextureView,
                          pipeline: &wgpu::RenderPipeline,
                          bind_group: Option<&wgpu::BindGroup>,
                          vbuf: &wgpu::Buffer,
                          tri_count: u32| {
        let mut render = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(label),
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..default()
        });
        if tri_count > 0 {
            render.set_pipeline(pipeline);
            if let Some(bg) = bind_group {
                render.set_bind_group(0, bg, &[]);
            }
            render.set_vertex_buffer(0, vbuf.slice(..));
            render.set_vertex_buffer(1, rows_buf.slice(..));
            render.draw(0..tri_count * 3, 0..1);
        }
    };

    if need_bldg {
        // Building occluder layers b0, b1, b2 (layers 3, 4, 5).
        run_depth_pass(
            &mut encoder,
            "Enhanced shadows b0",
            &textures.views[BANDS as usize],
            &pass.base_pipeline,
            None,
            &pass.buildings,
            bldg_count,
        );
        for k in 1..BANDS as usize {
            run_depth_pass(
                &mut encoder,
                "Enhanced shadows b_k",
                &textures.views[BANDS as usize + k],
                &pass.bldg_peel_pipeline,
                Some(&textures.read_groups[k - 1]),
                &pass.buildings,
                bldg_count,
            );
        }
    }

    // Caster layers c0, c1, c2 (layers 0, 1, 2).
    let caster_count = frame.vertices.len() as u32;
    run_depth_pass(
        &mut encoder,
        "Enhanced shadows c0",
        &textures.views[0],
        &pass.base_pipeline,
        None,
        &pass.vertices,
        caster_count,
    );
    for k in 1..BANDS as usize {
        run_depth_pass(
            &mut encoder,
            "Enhanced shadows c_k",
            &textures.views[k],
            &pass.caster_peel_pipeline,
            Some(&textures.read_groups[k - 1]),
            &pass.vertices,
            if has_buildings { caster_count } else { 0 },
        );
    }
    queue.submit([encoder.finish()]);

    if need_bldg {
        pass.bldg_rendered_version = frame.buildings_version;
        pass.bldg_rows = frame.rows;
        pass.bldg_image_id = image_id;
        pass.bldg_had_geometry = has_buildings;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rays_share_pixels_on_slopes_and_depth_increases_away_from_sun() {
        let dir = Vec3::from(shadow::direction(Some([0., 1., -0.66])));
        let center = Vec3::new(125000., 80000., 500.);
        let rows = projection(center, dir, 2048).map(Vec4::from);
        let cast = |p: Vec3| Vec3::from(rows.map(|r| r.dot(p.extend(1.))));
        // A hillside 3,000 units below the caster, beyond the old vertical cut.
        let hill = center + dir * (3000. / -dir.z);
        assert!((cast(hill).truncate() - cast(center).truncate()).length() < 0.00001);
        assert!(cast(hill).z > cast(center).z);
        assert!(cast(center + Vec3::X * 11000.).x.abs() < 0.8);
        assert!(cast(center + Vec3::X * 16000.).x.abs() > 1.);
    }

    #[test]
    fn whole_texel_steps_and_vertical_sun() {
        let dir = -Vec3::Z;
        for (quality, side) in [(ShadowQuality::Medium, 2048), (ShadowQuality::High, 4096)] {
            assert_eq!(map_side(quality), side);
            let move_by = |n: f32| projection(Vec3::X * (n * SPAN / side as f32), dir, side);
            assert_eq!(move_by(0.), move_by(0.49));
            assert_eq!(move_by(0.51)[0][3].abs(), 2. / side as f32);
        }
    }

    #[cfg(test)]
    fn read_layers(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        depth: &wgpu::Texture,
    ) -> [[f32; 64 * 64]; TOTAL_LAYERS as usize] {
        let mut out = [[0.0f32; 64 * 64]; TOTAL_LAYERS as usize];
        let layer_size = 64 * 256u64;
        let read = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: layer_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let size = wgpu::Extent3d {
            width: 64,
            height: 64,
            depth_or_array_layers: 1,
        };
        for layer in 0..TOTAL_LAYERS {
            let mut encoder = device.create_command_encoder(&default());
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: depth,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: layer,
                    },
                    aspect: wgpu::TextureAspect::DepthOnly,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &read,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(256),
                        rows_per_image: Some(64),
                    },
                },
                size,
            );
            queue.submit([encoder.finish()]);
            read.slice(..)
                .map_async(wgpu::MapMode::Read, |r| r.unwrap());
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let bytes = read.slice(..).get_mapped_range().unwrap();
            for row in 0..64 {
                let row_u16: &[u16] =
                    bytemuck::cast_slice(&bytes[row * 256..row * 256 + 64 * 2]);
                for col in 0..64 {
                    out[layer as usize][row * 64 + col] = row_u16[col] as f32 / 65535.0;
                }
            }
            drop(bytes);
            read.unmap();
        }
        out
    }

    #[cfg(test)]
    fn test_device() -> (wgpu::Device, wgpu::Queue, wgpu::Texture) {
        let instance = wgpu::Instance::default();
        let adapter = bevy::tasks::block_on(instance.request_adapter(&default())).unwrap();
        let (device, queue) = bevy::tasks::block_on(adapter.request_device(&default())).unwrap();
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            size: wgpu::Extent3d {
                width: 64,
                height: 64,
                depth_or_array_layers: TOTAL_LAYERS,
            },
            label: None,
            format: SHADOW_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            view_formats: &[],
        });
        (device, queue, depth)
    }

    /// Mirrors `texel_shaded` in building_light.wesl / ground_haze.wesl.
    #[cfg(test)]
    fn cpu_texel_shaded(
        layers: &[[f32; 64 * 64]; TOTAL_LAYERS as usize],
        idx: usize,
        qz: f32,
        receiver_eps: f32,
        bias: f32,
    ) -> bool {
        let caster_depth = if qz <= layers[3][idx] + receiver_eps {
            layers[0][idx]
        } else if qz <= layers[4][idx] + receiver_eps {
            layers[1][idx]
        } else if qz <= layers[5][idx] + receiver_eps {
            layers[2][idx]
        } else {
            return false;
        };
        caster_depth + bias <= qz
    }

    #[test]
    #[ignore = "needs a graphics adapter"]
    fn gpu_overlap_keeps_only_nearest_depth() {
        let (device, queue, depth) = test_device();
        let triangle = |z| [[-8000., -8000., z], [8000., -8000., z], [0., 8000., z]];
        let frame = Frame {
            rows: projection(Vec3::ZERO, -Vec3::Z, 64),
            vertices: Arc::new(vec![triangle(6000.), triangle(0.), triangle(6000.)]),
            ..default()
        };
        submit(&mut Pass::new(&device), &device, &queue, &depth, None, &frame);
        let layers = read_layers(&device, &queue, &depth);
        assert_eq!(layers[0][0], 1.);
        assert!((layers[0][32 * 64 + 32] - 0.4).abs() < 0.0001);
        assert_eq!(layers[3][32 * 64 + 32], 1.);
    }

    #[test]
    #[ignore = "needs a graphics adapter"]
    fn gpu_roof_blocks_upper_caster_while_keeping_indoor_caster() {
        let (device, queue, depth) = test_device();
        let rows = projection(Vec3::ZERO, -Vec3::Z, 64);
        let z_of = |z_game: f32| (SPAN - z_game) / (2. * SPAN);
        let tri = |z| [[-8000., -8000., z], [8000., -8000., z], [0., 8000., z]];
        let mut pass = Pass::new(&device);
        let center = 32 * 64 + 32;

        // 2-story house with thin (200-unit) roof & upper floor slabs:
        // roof slab (3000 top / 2800 ceiling), upper floor (1000 / 800), ground floor (-1000).
        // Casters: tree above roof (5000), upstairs NPC (1800), downstairs Connor (-200).
        let buildings = Arc::new(vec![
            tri(3000.),
            tri(2800.),
            tri(1000.),
            tri(800.),
            tri(-1000.),
        ]);
        let frame = Frame {
            rows,
            buildings: buildings.clone(),
            buildings_version: 1,
            vertices: Arc::new(vec![tri(5000.), tri(1800.), tri(-200.)]),
            ..default()
        };
        submit(&mut pass, &device, &queue, &depth, None, &frame);
        let layers = read_layers(&device, &queue, &depth);
        let eps = 0.0012;
        let bias = 0.00005;

        // Thin 200-unit ceilings collapse into the slab layer instead of wasting a band.
        assert!((layers[3][center] - z_of(3000.)).abs() < 0.0001);
        assert!((layers[4][center] - z_of(1000.)).abs() < 0.0001);
        assert!((layers[5][center] - z_of(-1000.)).abs() < 0.0001);
        assert!((layers[0][center] - z_of(5000.)).abs() < 0.0001);
        assert!((layers[1][center] - z_of(1800.)).abs() < 0.0001);
        assert!((layers[2][center] - z_of(-200.)).abs() < 0.0001);

        assert!(cpu_texel_shaded(&layers, center, z_of(3000.), eps, bias), "tree shadows roof");
        assert!(cpu_texel_shaded(&layers, center, z_of(1000.), eps, bias), "upstairs NPC shadows upper floor");
        assert!(cpu_texel_shaded(&layers, center, z_of(-1000.), eps, bias), "Connor shadows ground floor");
        assert!(!cpu_texel_shaded(&layers, center, z_of(-2000.), eps, bias), "ground floor blocks terrain below");

        // Caster only ABOVE roof (no indoor caster): lower floors must stay unshaded!
        let roof_only = Frame {
            rows,
            buildings: buildings.clone(),
            buildings_version: 1,
            vertices: Arc::new(vec![tri(5000.)]),
            ..default()
        };
        submit(&mut pass, &device, &queue, &depth, None, &roof_only);
        let layers = read_layers(&device, &queue, &depth);
        assert!(cpu_texel_shaded(&layers, center, z_of(3000.), eps, bias), "tree still shadows roof");
        assert!(!cpu_texel_shaded(&layers, center, z_of(1000.), eps, bias), "roof blocks tree on upper floor");
        assert!(!cpu_texel_shaded(&layers, center, z_of(-1000.), eps, bias), "roof/floor block tree on ground floor");

        // Caster only BELOW roof (Connor indoors, no caster above roof): roof stays lit, indoor floor shaded!
        let indoor_only = Frame {
            rows,
            buildings,
            buildings_version: 1,
            vertices: Arc::new(vec![tri(1800.)]),
            ..default()
        };
        submit(&mut pass, &device, &queue, &depth, None, &indoor_only);
        let layers = read_layers(&device, &queue, &depth);
        assert!(!cpu_texel_shaded(&layers, center, z_of(3000.), eps, bias), "indoor Connor does not shadow roof above");
        assert!(cpu_texel_shaded(&layers, center, z_of(1000.), eps, bias), "indoor Connor shadows floor beneath him");
        assert!(!cpu_texel_shaded(&layers, center, z_of(-1000.), eps, bias), "upper floor blocks indoor Connor from leaking downstairs");
    }
}
