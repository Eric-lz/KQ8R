//! Check real intersections on the caller's display device.
use crate::{
    gpu,
    scene::{Scene, Vertex},
    Result,
};
use futures_lite::future::block_on;
use wgpu::{util::DeviceExt, BufferUsages as Usage, Device, Queue};

pub fn supported(device: &Device) -> bool {
    device
        .features()
        .contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY)
        && device.limits().max_tlas_instance_count >= 6
}

pub fn build(
    device: &Device,
    queue: &Queue,
    vertices: &[Vertex],
    ground: usize,
) -> Result<(Scene, [usize; 2])> {
    let total = vertices.len() / 3;
    let limits = device.limits();
    if ground == 0
        || ground >= total
        || !vertices.len().is_multiple_of(3)
        || total > limits.max_blas_primitive_count as usize
        || total > (u32::MAX / 64) as usize
        || std::mem::size_of_val(vertices) as u64 > limits.max_storage_buffer_binding_size
        || !supported(device)
    {
        return Err("unsupported ray scene size or device".into());
    }
    let pipeline = gpu::compile(device, include_str!("probe.wesl"))?;
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let scene = Scene::from_triangles(device, queue, vertices);
    let counts = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("probe counts"),
        contents: bytemuck::cast_slice(&[ground as u32, (total - ground) as u32, 0, 0]),
        usage: Usage::UNIFORM,
    });
    const SIZE: u64 = 128 * 4;
    let output = gpu::buffer(device, SIZE, Usage::STORAGE | Usage::COPY_SRC);
    let staging = gpu::buffer(device, SIZE, Usage::MAP_READ | Usage::COPY_DST);
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("display ray check"),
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
                resource: output.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: counts.as_entire_binding(),
            },
        ],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(2, 1, 1);
    }
    encoder.copy_buffer_to_buffer(&output, 0, &staging, 0, SIZE);
    let commands = encoder.finish();
    if let Some(e) = block_on(scope.pop()) {
        return Err(e.into());
    }
    queue.submit([commands]);
    let distances = gpu::read::<f32>(device, staging)?;
    let hits = [0, 64].map(|start| {
        distances[start..start + 64]
            .iter()
            .filter(|&&d| (d - 0.1).abs() <= 0.002)
            .count()
    });
    if hits.iter().any(|&count| count < 60) {
        return Err(
            format!("fewer than 60 of 64 matching distances in a probe group: {hits:?}").into(),
        );
    }
    Ok((scene, hits))
}
