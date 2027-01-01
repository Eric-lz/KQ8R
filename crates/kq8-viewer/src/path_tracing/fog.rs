//! Camera-aligned illuminated fog in Daventry. Each texel stores accumulated
//! linear light in RGB and the fraction of surface light still visible in A.
use super::{fog_map::FogMap, MAX_LIGHTS};
use bevy::{asset::RenderAssetUsages, image::ImageSampler, prelude::*};
use wgpu::util::DeviceExt;

const SIZE: wgpu::Extent3d = wgpu::Extent3d {
    width: 240,
    height: 135,
    depth_or_array_layers: 96,
};
const RANGE: f32 = 18_000.0 / crate::UNITS_PER_METRE; // game units to Bevy units

// Eight camera and sun rows, one count row and the surface pass's
// three rows per active emitter. Keep in sync with Camera in fog.wesl.
const ROWS: usize = 9 + 3 * MAX_LIGHTS;

pub(super) struct Fog {
    pipeline: wgpu::ComputePipeline,
    scene: wgpu::BindGroup,
    camera: wgpu::Buffer,
    terrain: wgpu::Buffer,
    map_info: [f32; 3],
}

impl Fog {
    pub(super) fn image() -> Image {
        let mut image = Image::new_uninit(
            SIZE,
            wgpu::TextureDimension::D3,
            wgpu::TextureFormat::Rgba16Float,
            RenderAssetUsages::default(),
        );
        image.texture_descriptor.usage = wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC;
        image.sampler = ImageSampler::linear();
        image
    }

    pub(super) fn new(device: &wgpu::Device, map: &FogMap, tree: &wgpu::Tlas) -> Self {
        let terrain = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Daventry fog terrain and cover"),
            contents: bytemuck::cast_slice(&map.cells),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let map_info = [map.width as f32, map.height as f32, map.spacing.recip()];
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Daventry fog"),
            source: wgpu::ShaderSource::Wgsl(include_str!("fog.wesl").into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("integrate fog along camera rays"),
            layout: None,
            module: &shader,
            entry_point: Some("main"),
            compilation_options: default(),
            cache: None,
        });
        let scene = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shared sunlight casters"),
            layout: &pipeline.get_bind_group_layout(1),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: tree.as_binding(),
            }],
        });
        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fog camera"),
            size: size_of::<[[f32; 4]; ROWS]>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            pipeline,
            scene,
            camera,
            terrain,
            map_info,
        }
    }

    pub(super) fn draw(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        view: &wgpu::TextureView,
        world_from_clip: Mat4,
        eye: Vec3,
        seconds: f32,
        sun: [[f32; 4]; 2],
        lights: &[[f32; 4]],
    ) -> usize {
        let mut camera = [[0.0; 4]; ROWS];
        camera[..4].copy_from_slice(&world_from_clip.to_cols_array_2d());
        camera[4] = eye.extend(RANGE).to_array();
        camera[5][..3].copy_from_slice(&self.map_info);
        camera[5][3] = seconds;
        camera[6..8].copy_from_slice(&sun);
        // Reject lights whose sphere cannot reach even the farthest fog
        // slice. A light behind the eye can still illuminate visible mist.
        let mut end = 9;
        for light in lights.chunks_exact(3).take(MAX_LIGHTS) {
            let [x, y, z, _] = light[0];
            let reach = light[2][0];
            if eye.distance_squared(Vec3::new(x, y, z)) < (RANGE + reach).powi(2) {
                camera[end..end + 3].copy_from_slice(light);
                end += 3;
            }
        }
        let nearby = (end - 9) / 3;
        camera[8][0] = nearby as f32;
        queue.write_buffer(&self.camera, 0, bytemuck::cast_slice(&camera[..end]));

        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fog camera and volume"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.camera.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.terrain.as_entire_binding(),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&default());
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("Daventry fog"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.set_bind_group(1, &self.scene, &[]);
            pass.dispatch_workgroups(SIZE.width.div_ceil(8), SIZE.height.div_ceil(8), 1);
        }
        queue.submit([encoder.finish()]);
        nearby
    }
}

#[cfg(test)]
mod tests;
