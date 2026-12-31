//! Camera-aligned ambient fog in Daventry. Each texel stores accumulated
//! linear light in RGB and the fraction of surface light still visible in A.
use bevy::{asset::RenderAssetUsages, image::ImageSampler, prelude::*};

const SIZE: wgpu::Extent3d = wgpu::Extent3d {
    width: 240,
    height: 135,
    depth_or_array_layers: 96,
};
const RANGE: f32 = 18_000.0 / crate::UNITS_PER_METRE; // game units to Bevy units

pub(super) struct Fog {
    pipeline: wgpu::ComputePipeline,
    camera: wgpu::Buffer,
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

    pub(super) fn new(device: &wgpu::Device) -> Self {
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
        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fog camera"),
            size: size_of::<[[f32; 4]; 5]>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self { pipeline, camera }
    }

    pub(super) fn draw(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        view: &wgpu::TextureView,
        world_from_clip: Mat4,
        eye: Vec3,
    ) {
        let mut camera = [[0.0; 4]; 5];
        camera[..4].copy_from_slice(&world_from_clip.to_cols_array_2d());
        camera[4] = eye.extend(RANGE).to_array();
        queue.write_buffer(&self.camera, 0, bytemuck::cast_slice(&camera));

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
            pass.dispatch_workgroups(SIZE.width.div_ceil(8), SIZE.height.div_ceil(8), 1);
        }
        queue.submit([encoder.finish()]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::tasks::block_on;

    #[test]
    #[ignore = "requires a local GPU"]
    fn visibility() {
        let instance = wgpu::Instance::default();
        let adapter = block_on(instance.request_adapter(&default())).unwrap();
        let (device, queue) = block_on(adapter.request_device(&default())).unwrap();
        let image = Fog::image();
        let volume = device.create_texture(&image.texture_descriptor);
        use bevy::camera::CameraProjection;
        let clip = PerspectiveProjection {
            fov: 1.0,
            aspect_ratio: 16.0 / 9.0,
            ..default()
        }
        .get_clip_from_view();
        Fog::new(&device).draw(
            &device,
            &queue,
            &volume.create_view(&default()),
            clip.inverse(),
            Vec3::ZERO,
        );

        // Read 32 adjacent rays across the middle row, one aligned row per slice.
        let read = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 256 * u64::from(SIZE.depth_or_array_layers),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                origin: wgpu::Origin3d {
                    x: SIZE.width / 2 - 16,
                    y: SIZE.height / 2,
                    z: 0,
                },
                ..volume.as_image_copy()
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &read,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: Some(1),
                },
            },
            wgpu::Extent3d {
                width: 32,
                height: 1,
                depth_or_array_layers: SIZE.depth_or_array_layers,
            },
        );
        queue.submit([encoder.finish()]);
        read.slice(..)
            .map_async(wgpu::MapMode::Read, |r| r.unwrap());
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let bytes = read.slice(..).get_mapped_range().unwrap();
        let pixels: &[[u16; 4]] = bytemuck::cast_slice(&bytes);
        let mut far = [1.0_f32, 0.0_f32];
        for ray in 0..32 {
            let mut previous = 1.0;
            for (i, row) in pixels.chunks_exact(32).enumerate() {
                let [r, g, b, a] = row[ray];
                // Half floats from 0.5 to 1.0 have a uniform step of 1/2048.
                assert!((0x3800..=0x3c00).contains(&a));
                let visibility = 1.0 - f32::from(0x3c00 - a) / 2048.0;
                assert!(visibility <= previous);
                previous = visibility;
                match i {
                    0..=5 => assert_eq!(row[ray], [0, 0, 0, 0x3c00]),
                    47 => assert!((0.928..0.948).contains(&visibility)),
                    95 => {
                        assert!((0.824..0.868).contains(&visibility));
                        assert!(0 < r && r < g && g < b && b < 0x2400);
                        far = [far[0].min(visibility), far[1].max(visibility)];
                    }
                    _ => {}
                }
            }
        }
        assert!(far[1] > far[0], "expected density variation, got {far:?}");
        println!("Daventry fog visibility across 32 rays at 18,000 game units: {far:?}");
    }
}
