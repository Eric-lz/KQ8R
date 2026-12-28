//! Optional GPU helpers. Only the terrain bake needs a temporary device.
pub mod gpu;
pub mod probe;
pub mod sunlight;
pub mod scene;
use futures_lite::future::block_on;
use wgpu::{Backends, BufferUsages as Usage, Features};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub type Sample = [[f32; 4]; 2]; // world position and upward normal
const BATCH: usize = 65536;

/// Each input row is a point on a receiving surface. Return direct + sky + bounce
/// in linear RGB. The alpha channel records indirect luminance for instrumentation.
pub fn bake(
    vertices: &[scene::Vertex],
    sun: [f32; 3],
    api: &str,
    count: usize,
    sample: impl Fn(usize) -> Sample,
) -> Result<(String, Vec<gpu::Pixel>)> {
    let backends = match api {
        "vulkan" => Backends::VULKAN,
        "dx12" => Backends::DX12,
        _ => Backends::VULKAN | Backends::DX12,
    };
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let rays = Features::EXPERIMENTAL_RAY_QUERY;
    let adapter = block_on(instance.enumerate_adapters(backends))
        .into_iter()
        .filter(|a| {
            a.features().contains(rays) && a.get_info().device_type != wgpu::DeviceType::Cpu
        })
        .min_by_key(|a| a.get_info().device_type != wgpu::DeviceType::DiscreteGpu)
        .ok_or("no GPU with ray queries")?;
    let info = adapter.get_info();
    let limits = wgpu::Limits::default().using_minimum_supported_acceleration_structure_values();
    if vertices.is_empty()
        || !vertices.len().is_multiple_of(3)
        || std::mem::size_of_val(vertices) as u64 > limits.max_storage_buffer_binding_size
        || vertices.len() / 3 > limits.max_blas_primitive_count as usize
    {
        return Err("invalid scene size for ray queries".into());
    }
    let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: rays,
        required_limits: limits,
        // SAFETY: opt into wgpu's experimental API risk only on explicit request.
        // Only the checked, non-indexed triangle buffer and our shader are used.
        experimental_features: unsafe { wgpu::ExperimentalFeatures::enabled() },
        ..Default::default()
    }))?;
    let pipeline = gpu::compile(&device, include_str!("sun.wesl"))?;
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let scene = scene::Scene::from_triangles(&device, &queue, vertices);
    let params = gpu::buffer(&device, 16, Usage::UNIFORM | Usage::COPY_DST);
    let input = gpu::buffer(&device, BATCH as u64 * 32, Usage::STORAGE | Usage::COPY_DST);
    let output = gpu::buffer(&device, BATCH as u64 * 16, Usage::STORAGE | Usage::COPY_SRC);
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("outdoor bake"),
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
                resource: input.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: output.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: params.as_entire_binding(),
            },
        ],
    });
    if let Some(err) = block_on(scope.pop()) {
        return Err(err.into());
    }
    let mut pixels = Vec::with_capacity(count);
    for start in (0..count).step_by(BATCH) {
        let end = (start + BATCH).min(count);
        let points: Vec<_> = (start..end).map(&sample).collect();
        let size = points.len() as u64 * 16;
        let staging = gpu::buffer(&device, size, Usage::MAP_READ | Usage::COPY_DST);
        queue.write_buffer(&input, 0, bytemuck::cast_slice(&points));
        queue.write_buffer(
            &params,
            0,
            bytemuck::cast_slice(&[sun[0], sun[1], sun[2], points.len() as f32]),
        );
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups((points.len() as u32).div_ceil(64), 1, 1);
        }
        encoder.copy_buffer_to_buffer(&output, 0, &staging, 0, size);
        queue.submit([encoder.finish()]);
        pixels.extend(gpu::read::<gpu::Pixel>(&device, staging)?);
    }
    if pixels.iter().flatten().any(|x| !x.is_finite()) || !pixels.iter().any(|p| p[3] > 0.) {
        return Err("invalid lighting or no indirect hits".into());
    }
    Ok((format!("{:?} {}", info.backend, info.name), pixels))
}
