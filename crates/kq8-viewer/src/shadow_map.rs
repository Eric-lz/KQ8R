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
            depth_or_array_layers: 1,
        },
        wgpu::TextureDimension::D2,
        wgpu::TextureFormat::Depth32Float,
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
    (mut stats, gpu, tags, joins): (
        Local<Stats>,
        Option<Res<crate::anim_gpu::AnimGpu>>,
        Query<&bevy::mesh::MeshTag>,
        Res<crate::smooth_view::ShadowJoins>,
    ),
) {
    let start = std::time::Instant::now();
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
    frame.vertices = Arc::new(triangles);
    stats.frames += 1;
    stats.ms += start.elapsed().as_secs_f64() * 1000.;
    if stats.allow != Some(world.allow) || stats.frames.is_multiple_of(60) {
        stats.allow = Some(world.allow);
        let side = frame.side;
        let line = format!(
            "Enhanced {side}x{side} span {SPAN} frame {} allowShadows {} smooth={} animated triangles {animated}, object triangles {}, average CPU preparation {:.3} ms",
            stats.frames, world.allow as u8, crate::smooth_view::on(), frame.vertices.len() - animated, stats.ms / stats.frames as f64,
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
struct Stats {
    frames: u64,
    ms: f64,
    allow: Option<bool>,
    log: Option<crate::log::Log>,
}

struct Pass {
    pipeline: wgpu::RenderPipeline,
    vertices: wgpu::Buffer,
    rows: wgpu::Buffer,
}

fn vertex_buffer(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Sun vertices"),
        size,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl Pass {
    fn new(device: &wgpu::Device) -> Self {
        let source = r#"
@vertex fn main(@location(0) p:vec3f, @location(1) x:vec4f, @location(2) y:vec4f, @location(3) z:vec4f) -> @builtin(position) vec4f {
    let v = vec4f(p,1.);
    return vec4f(dot(x,v),dot(y,v),dot(z,v),1.);
}"#;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Sun depth"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let vertices = wgpu::vertex_attr_array![0 => Float32x3];
        let rows = wgpu::vertex_attr_array![1 => Float32x4, 2 => Float32x4, 3 => Float32x4];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Sun depth"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("main"),
                compilation_options: default(),
                buffers: &[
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
                ],
            },
            primitive: default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: default(),
                bias: default(),
            }),
            multisample: default(),
            fragment: None,
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            vertices: vertex_buffer(device, 4096),
            rows: vertex_buffer(device, 48),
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
    submit(pass, device, &queue, &image.texture_view, &frame);
}

fn submit(
    pass: &mut Pass,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    view: &wgpu::TextureView,
    frame: &Frame,
) {
    let data = bytemuck::cast_slice(frame.vertices.as_slice());
    if pass.vertices.size() < data.len() as u64 {
        pass.vertices = vertex_buffer(device, data.len().next_power_of_two() as u64);
    }
    queue.write_buffer(&pass.vertices, 0, data);
    queue.write_buffer(&pass.rows, 0, bytemuck::bytes_of(&frame.rows));
    let mut encoder = device.create_command_encoder(&default());
    {
        let mut render = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Enhanced shadows"),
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
        render.set_pipeline(&pass.pipeline);
        render.set_vertex_buffer(0, pass.vertices.slice(..));
        render.set_vertex_buffer(1, pass.rows.slice(..));
        render.draw(0..frame.vertices.len() as u32 * 3, 0..1);
    }
    queue.submit([encoder.finish()]);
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

    #[test]
    #[ignore = "needs a graphics adapter"]
    fn gpu_overlap_keeps_only_nearest_depth() {
        let instance = wgpu::Instance::default();
        let adapter = bevy::tasks::block_on(instance.request_adapter(&default())).unwrap();
        let (device, queue) = bevy::tasks::block_on(adapter.request_device(&default())).unwrap();
        let size = wgpu::Extent3d {
            width: 64,
            height: 64,
            depth_or_array_layers: 1,
        };
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            size,
            label: None,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            view_formats: &[],
        });
        let triangle = |z| [[-8000., -8000., z], [8000., -8000., z], [0., 8000., z]];
        let frame = Frame {
            rows: projection(Vec3::ZERO, -Vec3::Z, 64),
            vertices: Arc::new(vec![triangle(6000.), triangle(0.), triangle(6000.)]),
            ..default()
        };
        submit(
            &mut Pass::new(&device),
            &device,
            &queue,
            &depth.create_view(&default()),
            &frame,
        );
        let read = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 64 * 256,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&default());
        encoder.copy_texture_to_buffer(
            depth.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &read,
                layout: wgpu::TexelCopyBufferLayout {
                    bytes_per_row: Some(256),
                    ..default()
                },
            },
            size,
        );
        queue.submit([encoder.finish()]);
        read.slice(..)
            .map_async(wgpu::MapMode::Read, |r| r.unwrap());
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let bytes = read.slice(..).get_mapped_range().unwrap();
        let pixels: &[f32] = bytemuck::cast_slice(&bytes);
        assert_eq!(pixels[0], 1.);
        assert!((pixels[32 * 64 + 32] - 0.4).abs() < 0.00001);
    }
}
