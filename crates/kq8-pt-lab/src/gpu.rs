use crate::{scene::Scene, Result};
use futures_lite::future::block_on;
use std::time::Duration;
use wgpu::{BufferUsages as Usage, Device, Queue};

pub const WIDTH: u32 = 960;
pub const HEIGHT: u32 = 720;
pub type Pixel = [f32; 4];
const BYTES: u64 = WIDTH as u64 * HEIGHT as u64 * 16;

pub fn pipeline(device: &Device) -> Result<wgpu::ComputePipeline> {
    compile(device, include_str!("bounce.wesl"))
}

pub(crate) fn compile(device: &Device, source: &str) -> Result<wgpu::ComputePipeline> {
    compile_entry(device, source, "main")
}

pub(crate) fn compile_entry(device: &Device, source: &str, entry: &str) -> Result<wgpu::ComputePipeline> {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("one diffuse bounce"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("light the room"),
        layout: None,
        module: &shader,
        entry_point: Some(entry),
        compilation_options: Default::default(),
        cache: None,
    });
    if let Some(error) = block_on(scope.pop()) {
        return Err(error.into());
    }
    Ok(pipeline)
}

pub(crate) fn buffer(device: &Device, size: u64, usage: Usage) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size,
        usage,
        mapped_at_creation: false,
    })
}

pub(crate) fn read<T: bytemuck::Pod>(device: &Device, staging: wgpu::Buffer) -> Result<Vec<T>> {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    staging.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(Duration::from_secs(30)),
    })?;
    rx.recv_timeout(Duration::from_secs(1))??;
    let view = staging.slice(..).get_mapped_range()?;
    Ok(bytemuck::cast_slice(&view).to_vec())
}

pub struct Renderer<'a> {
    device: &'a Device,
    queue: &'a Queue,
    pipeline: &'a wgpu::ComputePipeline,
    group: wgpu::BindGroup,
    params: wgpu::Buffer,
    image: wgpu::Buffer,
}

impl<'a> Renderer<'a> {
    pub fn new(
        device: &'a Device,
        queue: &'a Queue,
        pipeline: &'a wgpu::ComputePipeline,
        scene: &Scene,
    ) -> Self {
        let image = buffer(device, BYTES, Usage::STORAGE | Usage::COPY_SRC);
        let params = buffer(device, 16, Usage::UNIFORM | Usage::COPY_DST);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("room resources"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: scene.tree.as_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: scene.vertices.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: image.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: params.as_entire_binding(),
                },
            ],
        });
        Self {
            device,
            queue,
            pipeline,
            group,
            params,
            image,
        }
    }

    fn dispatch(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        size: [u32; 2],
        timestamps: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("trace"),
            timestamp_writes: timestamps,
        });
        pass.set_pipeline(self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.dispatch_workgroups(size[0].div_ceil(8), size[1].div_ceil(8), 1);
    }

    fn samples(&self, size: [u32; 2], count: u32) {
        self.queue.write_buffer(
            &self.params,
            0,
            bytemuck::cast_slice(&[size[0], size[1], count, 1947]),
        );
    }

    pub fn render(&self, count: u32) -> Result<Vec<Pixel>> {
        self.samples([WIDTH, HEIGHT], count);
        let staging = buffer(self.device, BYTES, Usage::MAP_READ | Usage::COPY_DST);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.dispatch(&mut encoder, [WIDTH, HEIGHT], None);
        encoder.copy_buffer_to_buffer(&self.image, 0, &staging, 0, BYTES);
        self.queue.submit([encoder.finish()]);
        read(self.device, staging)
    }

    // Compare warmed-up passes only. No copies, device startup, display or game logic.
    pub fn benchmark(&self) -> Result<String> {
        if !self
            .device
            .features()
            .contains(wgpu::Features::TIMESTAMP_QUERY)
        {
            return Ok("GPU timestamps unavailable".into());
        }
        let mut reports = Vec::new();
        for dimensions in [[WIDTH / 2, HEIGHT / 2], [WIDTH, HEIGHT]] {
            for samples in [1, 4] {
                reports.push(self.measure(dimensions, samples)?);
            }
        }
        Ok(reports.join(", "))
    }

    fn measure(&self, dimensions: [u32; 2], samples: u32) -> Result<String> {
        const COUNT: u32 = 32;
        self.samples(dimensions, samples);
        let queries = self.device.create_query_set(&wgpu::QuerySetDescriptor {
            label: None,
            ty: wgpu::QueryType::Timestamp,
            count: COUNT * 2,
        });
        let size = COUNT as u64 * 16;
        let resolve = buffer(self.device, size, Usage::QUERY_RESOLVE | Usage::COPY_SRC);
        let staging = buffer(self.device, size, Usage::MAP_READ | Usage::COPY_DST);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.dispatch(&mut encoder, dimensions, None);
        for i in 0..COUNT {
            self.dispatch(
                &mut encoder,
                dimensions,
                Some(wgpu::ComputePassTimestampWrites {
                    query_set: &queries,
                    beginning_of_pass_write_index: Some(2 * i),
                    end_of_pass_write_index: Some(2 * i + 1),
                }),
            );
        }
        encoder.resolve_query_set(&queries, 0..2 * COUNT, &resolve, 0);
        encoder.copy_buffer_to_buffer(&resolve, 0, &staging, 0, size);
        self.queue.submit([encoder.finish()]);
        let times = read::<[u64; 2]>(self.device, staging)?;
        let mut ms: Vec<_> = times
            .iter()
            .map(|t| {
                t[1].saturating_sub(t[0]) as f64 * self.queue.get_timestamp_period() as f64 / 1e6
            })
            .collect();
        ms.sort_by(f64::total_cmp);
        if ms[0] == 0.0 {
            return Ok("GPU timestamps invalid".into());
        }
        Ok(format!(
            "{}x{} spp={samples} GPU ms (n={COUNT}) median={:.3} p95={:.3}",
            dimensions[0],
            dimensions[1],
            (ms[ms.len() / 2 - 1] + ms[ms.len() / 2]) / 2.,
            ms[(ms.len() * 95).div_ceil(100) - 1]
        ))
    }
}
