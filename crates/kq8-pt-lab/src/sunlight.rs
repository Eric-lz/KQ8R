//! Rasterize the static receivers and query the sun on the display device.
use crate::{gpu, scene::Scene, Result};
use futures_lite::future::block_on;
use wgpu::*;

// Matches Frame in sunlight.wesl. Eight camera/sun vectors, one
// light header and three vectors for each surface point light.
pub const MAX_LIGHTS: usize = 128;
pub type SunParams = [[f32; 4]; 9 + 3 * MAX_LIGHTS];
// Sorted rows for Connor, animated scenery and characters, then doors
// and chests. Static meshes use contiguous texels in the remaining rows.
// These dimensions also determine the pixel centres in model_point.
pub const MODEL_WIDTH: u32 = 2048;
pub const DOOR_START: u32 = 256;
pub const STATIC_START: u32 = 320;
pub const MODEL_ROWS: u32 = 512;

/// Switching back to the original maps must invalidate all previous poses.
pub fn clear_model_light(queue: &Queue, texture: &Texture) {
    let pitch = texture.width() * 16;
    queue.write_texture(
        texture.as_image_copy(),
        &vec![0; (pitch * texture.height()) as usize],
        TexelCopyBufferLayout {
            bytes_per_row: Some(pitch),
            ..Default::default()
        },
        texture.size(),
    );
}

#[derive(Clone, Default)]
pub struct ModelRow {
    pub index: u32,
    pub samples: Vec<crate::Sample>,
}

impl ModelRow {
    fn range(&self) -> std::ops::Range<u32> {
        if self.index >= MODEL_ROWS {
            return 0..0;
        }
        let start = self.index * MODEL_WIDTH;
        start..start + self.samples.len().min(MODEL_WIDTH as usize) as u32
    }
}

fn model_mean(row: &[[f32; 4]], source: &ModelRow) -> (usize, [f32; 3]) {
    let mut mean = [0.; 3];
    let mut valid = 0;
    for (p, sample) in row.iter().zip(&source.samples) {
        if p[3].abs() == sample[0][3] && p.iter().all(|v| v.is_finite()) {
            valid += 1;
            for i in 0..3 {
                mean[i] += p[i];
            }
        }
    }
    (valid, mean.map(|v| v / valid.max(1) as f32))
}

#[test]
fn model_samples_ignore_stale_indices_and_invalid_values() {
    let source = ModelRow {
        index: 1,
        samples: vec![[[1.; 4]; 2]; 3],
    };
    let values = [[1., 0.5, 0.25, -1.], [2.; 4], [f32::NAN, 0., 0., 1.]];
    assert_eq!(model_mean(&values, &source), (1, [1., 0.5, 0.25]));
}

#[test]
fn separate_rows_for_shared_animation_keys() {
    let sample = [[1.0; 4]; 2];
    let a = ModelRow {
        index: 1,
        samples: vec![sample; MODEL_WIDTH as usize + 1],
    };
    let b = ModelRow {
        index: 2,
        samples: vec![sample],
    };
    assert_eq!(a.range().end, b.range().start);
    assert_eq!(b.range().len(), 1);
    assert!(ModelRow {
        index: MODEL_ROWS,
        ..b
    }
    .range()
    .is_empty());
}
pub const WIDTH: u32 = 960;
pub const HEIGHT: u32 = 720;
const SIZE: Extent3d = Extent3d {
    width: WIDTH,
    height: HEIGHT,
    depth_or_array_layers: 1,
};

// Slot zero stays bound to static geometry. Keep a separate allocation
// for each moving group so walking doesn't rebuild the door.
struct Casters {
    tree: Tlas,
    moving: [MovingGroup; 5],
    updates: u64,
    submit_time: std::time::Duration,
}

// Keep all other groups, including the static world, in a measurement.
fn comparison_mask(group: usize) -> u8 {
    0b111111 & !(1 << (group + 1))
}

#[test]
fn comparison_removes_only_the_selected_moving_group() {
    assert_eq!([0, 1, 2, 3, 4].map(comparison_mask), [61, 59, 55, 47, 31]);
}

// Exercise the actual display shader without a window or game assets.
#[test]
#[ignore = "requires Vulkan ray queries"]
fn prop_shadows_without_window() -> Result<()> {
    let api = Backends::VULKAN;
    let instance = Instance::new(InstanceDescriptor {
        backends: api,
        ..InstanceDescriptor::new_without_display_handle()
    });
    let rays = Features::EXPERIMENTAL_RAY_QUERY;
    let adapter = block_on(instance.enumerate_adapters(api)).into_iter()
        .find(|a| a.features().contains(rays))
        .ok_or("no Vulkan ray queries")?;
    let (device, queue) = block_on(adapter.request_device(&DeviceDescriptor {
        required_features: rays,
        required_limits: Limits::default().using_minimum_supported_acceleration_structure_values(),
        // SAFETY: explicitly requested experimental ray queries on fixed triangles.
        experimental_features: unsafe { ExperimentalFeatures::enabled() },
        ..Default::default()
    }))?;
    let floor = [[-1.,-1.], [1.,-1.], [0.,1.]].map(|[x,y]| [[x,y,0.5,1.], [0.5;4]]);
    let pass = Sunlight::new(&device, Scene::from_triangles(&device, &queue, &floor), 3)?;
    let texture = |format| device.create_texture(&TextureDescriptor {
        label: None, size: SIZE, mip_level_count: 1, sample_count: 1,
        dimension: TextureDimension::D2, format, view_formats: &[],
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
    });
    let target = texture(TextureFormat::Rgba16Float);
    let geometry = texture(TextureFormat::Rgba32Float).create_view(&Default::default());
    let mut params = [[0.;4]; 9 + 3 * MAX_LIGHTS];
    for i in 0..4 { params[i][i] = 1.; }
    params[4] = [0.,0.,2.,1.];
    params[5] = [0.,0.,1.,0.];
    params[7] = [1.,1.,1.,0.];
    let sample = |props: &[[f32;3]], scripted: &[[f32;3]], mask: f32| -> Result<f32> {
        pass.casters.lock().unwrap().update(&device, &queue, [&[], &[], &[], props, scripted]);
        let mut frame = params;
        frame[4][3] = mask;
        let (buffer, _, _) = pass.submit(&device, &queue, &target, &geometry, &frame, 0, None);
        let pixels = gpu::read::<[u16;4]>(&device, buffer.unwrap())?;
        Ok(positive_half(pixels[((HEIGHT/2)*WIDTH + WIDTH/2) as usize][0]))
    };
    // This blocker sits beyond the clip volume and only participates in rays.
    let blocker = [[-0.5,-0.5,1.5], [0.5,-0.5,1.5], [0.,0.5,1.5]];
    let moved = blocker.map(|[x,y,z]| [x+2.,y,z]);
    let red = [sample(&blocker,&[],1.)?, sample(&blocker,&[],-f32::from(comparison_mask(3)))?,
        sample(&moved,&[],1.)?, sample(&moved,&blocker,1.)?, sample(&[],&[],1.)?];
    println!("centre red (static, excluded, moved, scripted, removed) = {red:?}");
    assert_eq!(red, [0.,1.,1.,0.,1.]);

    // A straight edge parallel to Y. Read a strip across it on the
    // receiver. Red is sunlight, green is one lamp directly overhead.
    params[5][3] = 1.;
    params[7] = [1.,0.,0.,0.];
    params[8][0] = 1.;
    params[9] = [0.,0.,4.5,5.];
    params[10] = [0.,1.,0.,5.];
    params[11] = [10.,1.,0.,0.];
    let edge_width = |z| -> Result<[usize;2]> {
        let edge = [[0.,-2.,z],[0.,2.,z],[-2.,0.,z]];
        pass.casters.lock().unwrap().update(&device, &queue, [&[], &[], &[], &edge, &[]]);
        let (buffer, _, _) = pass.submit(&device, &queue, &target, &geometry, &params, 0, None);
        let pixels = gpu::read::<[u16;4]>(&device, buffer.unwrap())?;
        let mid = ((HEIGHT/2)*WIDTH + WIDTH/2) as usize;
        Ok([0,1].map(|channel| pixels[mid-190..mid+190].iter()
            .filter(|p| (0.02..0.98).contains(&positive_half(p[channel]))).count()))
    };
    let near = edge_width(0.6)?;
    let far = edge_width(1.5)?;
    println!("partial shadow pixels [sun, lamp] near={near:?} far={far:?}");
    for i in 0..2 { assert!(far[i] > near[i] + 5); }
    Ok(())
}

#[derive(Default)]
struct MovingGroup {
    last: Vec<[f32; 3]>,
    allocation: Option<TriangleBuffers>,
}

struct TriangleBuffers {
    vertices: Buffer,
    blas: Blas,
    size: BlasTriangleGeometrySizeDescriptor,
}

impl TriangleBuffers {
    fn new(device: &Device, count: u32) -> Self {
        let vertices = gpu::buffer(
            device,
            u64::from(count) * 12,
            BufferUsages::BLAS_INPUT | BufferUsages::COPY_DST,
        );
        let size = BlasTriangleGeometrySizeDescriptor {
            vertex_format: VertexFormat::Float32x3,
            vertex_count: count,
            index_format: None,
            index_count: None,
            flags: AccelerationStructureGeometryFlags::OPAQUE,
        };
        let blas = device.create_blas(
            &CreateBlasDescriptor {
                label: Some("moving shadow caster"),
                flags: AccelerationStructureFlags::PREFER_FAST_BUILD,
                update_mode: AccelerationStructureUpdateMode::Build,
            },
            BlasGeometrySizeDescriptors::Triangles {
                descriptors: vec![size.clone()],
            },
        );
        Self {
            vertices,
            blas,
            size,
        }
    }
}

impl Casters {
    fn update(&mut self, device: &Device, queue: &Queue, poses: [&[[f32; 3]]; 5]) {
        let start = std::time::Instant::now();
        let mut changed = false;
        let mut builds = Vec::new();
        for (i, (group, points)) in self.moving.iter_mut().zip(poses).enumerate() {
            if group.last == points {
                continue;
            }
            changed = true;
            group.last.clear();
            group.last.extend_from_slice(points);
            let slot = i + 1;
            if points.is_empty() {
                self.tree[slot] = None;
                continue;
            }
            let count = points.len() as u32;
            if group
                .allocation
                .as_ref()
                .is_none_or(|a| a.size.vertex_count != count)
            {
                group.allocation = Some(TriangleBuffers::new(device, count));
            }
            let a = group.allocation.as_ref().unwrap();
            queue.write_buffer(&a.vertices, 0, bytemuck::cast_slice(points));
            self.tree[slot] = Some(TlasInstance::new(
                &a.blas,
                [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.],
                slot as u32,
                1 << slot,
            ));
            builds.push(BlasBuildEntry {
                blas: &a.blas,
                geometry: BlasGeometries::TriangleGeometries(vec![BlasTriangleGeometry {
                    size: &a.size,
                    vertex_buffer: &a.vertices,
                    first_vertex: 0,
                    vertex_stride: 12,
                    index_buffer: None,
                    first_index: None,
                    transform_buffer: None,
                    transform_buffer_offset: None,
                }]),
            });
        }
        if changed {
            let mut encoder = device.create_command_encoder(&Default::default());
            encoder.build_acceleration_structures(&builds, [&self.tree]);
            queue.submit([encoder.finish()]);
            self.updates += 1;
            self.submit_time += start.elapsed();
        }
    }
}

pub struct Sunlight {
    casters: std::sync::Mutex<Casters>,
    model_pipeline: RenderPipeline,
    model_bindings: BindGroup,
    model_points: Buffer,
    pipeline: RenderPipeline,
    bindings: BindGroup,
    frame: Buffer,
    depth: TextureView,
    count: u32,
    timestamps: Option<QuerySet>,
}

impl Sunlight {
    pub fn new(device: &Device, scene: Scene, count: u32) -> Result<Self> {
        let scope = device.push_error_scope(ErrorFilter::Validation);
        let module = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("Daventry sunlight"),
            source: ShaderSource::Wgsl(include_str!("sunlight.wesl").into()),
        });
        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("Daventry sunlight"),
            layout: None,
            vertex: VertexState {
                module: &module,
                entry_point: Some("project"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(FragmentState {
                module: &module,
                entry_point: Some("illuminate"),
                compilation_options: Default::default(),
                targets: &[
                    Some(TextureFormat::Rgba16Float.into()),
                    Some(TextureFormat::Rgba32Float.into()),
                ],
            }),
            primitive: Default::default(),
            depth_stencil: Some(DepthStencilState {
                format: TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(CompareFunction::Greater),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let model_pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("Animated model vertex lighting"),
            layout: None,
            vertex: VertexState {
                module: &module,
                entry_point: Some("model_point"),
                compilation_options: Default::default(),
                buffers: &[Some(VertexBufferLayout {
                    array_stride: 32,
                    step_mode: VertexStepMode::Vertex,
                    attributes: &vertex_attr_array![0 => Float32x4, 1 => Float32x4],
                })],
            },
            fragment: Some(FragmentState {
                module: &module,
                entry_point: Some("model_light"),
                compilation_options: Default::default(),
                targets: &[Some(TextureFormat::Rgba32Float.into())],
            }),
            primitive: PrimitiveState {
                topology: PrimitiveTopology::PointList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let model_points = gpu::buffer(
            device,
            u64::from(MODEL_WIDTH * MODEL_ROWS) * 32,
            BufferUsages::VERTEX | BufferUsages::COPY_DST,
        );
        if let Some(e) = block_on(scope.pop()) {
            return Err(e.into());
        }
        let scope = device.push_error_scope(ErrorFilter::Validation);
        let frame = gpu::buffer(
            device,
            std::mem::size_of::<SunParams>() as u64,
            BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        );
        let depth = device
            .create_texture(&TextureDescriptor {
                label: Some("sun receiver depth"),
                size: SIZE,
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Depth32Float,
                usage: TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let bind = |pipeline: &RenderPipeline| {
            device.create_bind_group(&BindGroupDescriptor {
                label: Some("sun receivers"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: scene.tree.as_binding(),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: scene.vertices.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 2,
                        resource: frame.as_entire_binding(),
                    },
                ],
            })
        };
        let bindings = bind(&pipeline);
        let model_bindings = bind(&model_pipeline);
        if let Some(e) = block_on(scope.pop()) {
            return Err(e.into());
        }
        Ok(Self {
            model_pipeline,
            model_bindings,
            model_points,
            casters: std::sync::Mutex::new(Casters {
                tree: scene.tree,
                moving: Default::default(),
                updates: 0,
                submit_time: Default::default(),
            }),
            pipeline,
            bindings,
            frame,
            depth,
            count,
            timestamps: device
                .features()
                .contains(Features::TIMESTAMP_QUERY)
                .then(|| {
                    device.create_query_set(&QuerySetDescriptor {
                        label: Some("sun pass timings"),
                        ty: QueryType::Timestamp,
                        count: 64,
                    })
                }),
        })
    }

    pub fn draw(
        &self,
        device: &Device,
        queue: &Queue,
        target: &Texture,
        geometry: &TextureView,
        params: &SunParams,
        frame_number: u64,
        near_pub: bool,
        poses: [&[[f32; 3]]; 5],
        model_target: &Texture,
        model: &[ModelRow],
    ) -> Result<Option<(String, Option<f64>)>> {
        self.casters.lock().unwrap().update(device, queue, poses);
        // Warm up for 30 frames and sample 32 consecutive passes per mode.
        let measure = frame_number == 62;
        // On the measurement frame only, render the identical view without
        // local lights first. Submit the real view last for display.
        let mut comparisons = poses.map(|_| None);
        for (i, points) in poses.iter().enumerate() {
            if !measure || points.is_empty() {
                continue;
            }
            let mut off = *params;
            off[4][3] = -f32::from(comparison_mask(i));
            comparisons[i] = self
                .submit(device, queue, target, geometry, &off, 0, None)
                .0;
        }
        let (reference, model_reference) = if measure && params[8][0] > 0. {
            let mut off = *params;
            off[8][0] = 0.;
            let (surface, _, rows) = self.submit(
                device,
                queue,
                target,
                geometry,
                &off,
                0,
                Some((model_target, model)),
            );
            (surface, rows)
        } else {
            (None, None)
        };
        let pub_sample = if measure && near_pub {
            let mut probe = *params;
            probe[4][3] = 0.;
            self.submit(device, queue, target, geometry, &probe, 0, None)
                .0
        } else {
            None
        };
        let (sample, timing, model_sample) = self.submit(
            device,
            queue,
            target,
            geometry,
            params,
            frame_number,
            Some((model_target, model)),
        );
        let Some(buf) = sample else { return Ok(None) };
        let pixels = gpu::read::<[u16; 4]>(device, buf)?;
        let mut report = count_samples(&pixels, params[6][0]);
        if let Some(buf) = model_sample {
            let data = gpu::read::<[f32; 4]>(device, buf)?;
            let off = model_reference
                .map(|buf| gpu::read::<[f32; 4]>(device, buf))
                .transpose()?;
            let width = MODEL_WIDTH as usize;
            for (i, source) in model.iter().enumerate() {
                let range = i * width..(i + 1) * width;
                let (valid, rgb) = model_mean(&data[range.clone()], source);
                report.push_str(&format!(
                    " row={} model_valid={valid}/{} model_rgb={rgb:.5?}",
                    source.index,
                    source.samples.len()
                ));
                if let Some(off) = &off {
                    let (matched, unlit) = model_mean(&off[range], source);
                    report.push_str(&format!(
                        " lamps_off_valid={matched} lamps_off_rgb={unlit:.5?}"
                    ));
                }
            }
        }
        {
            let c = self.casters.lock().unwrap();
            let us = c.submit_time.as_secs_f64() * 1e6 / c.updates.max(1) as f64;
            report.push_str(&format!(
                " caster_updates={} submit_cpu_us_mean={us:.1}",
                c.updates
            ));
        }
        for (i, buffer) in comparisons.into_iter().enumerate() {
            let Some(buffer) = buffer else { continue };
            let baseline = gpu::read::<[u16; 4]>(device, buffer)?;
            let mut darker = 0;
            let mut loss = 0.0;
            for (base, shadow) in baseline.iter().zip(&pixels) {
                let delta = (0..3)
                    .map(|i| positive_half(base[i]) - positive_half(shadow[i]))
                    .fold(0.0_f32, f32::max);
                if delta > 0.001 {
                    darker += 1;
                    loss += delta;
                }
            }
            let name = ["caster", "connor", "characters", "props", "scripted"][i];
            report.push_str(&format!(
                " {name}_pixels={darker} {name}_channel_loss={loss:.4}"
            ));
        }
        if let Some(off) = reference {
            let baseline = gpu::read::<[u16; 4]>(device, off)?;
            let mut changed = 0;
            let mut peak = 0.0_f32;
            for (lit, unlit) in pixels.iter().zip(baseline) {
                let gain = (0..3)
                    .map(|i| positive_half(lit[i]) - positive_half(unlit[i]))
                    .fold(0.0_f32, f32::max);
                if gain > 0.001 {
                    changed += 1;
                }
                peak = peak.max(gain);
            }
            report.push_str(&format!(
                " lamp_pixels={changed} peak_channel_gain={peak:.4}"
            ));
        }
        if let Some(buffer) = pub_sample {
            report.push_str(&pub_report(&gpu::read::<[u16; 4]>(device, buffer)?));
        }
        let mut median = None;
        if let Some(staging) = timing {
            let times = gpu::read::<[u64; 2]>(device, staging)?;
            let mut ms: Vec<_> = times
                .iter()
                .map(|[a, b]| {
                    b.saturating_sub(*a) as f64 * queue.get_timestamp_period() as f64 / 1e6
                })
                .collect();
            ms.sort_by(f64::total_cmp);
            if ms[0] > 0. {
                median = Some((ms[15] + ms[16]) * 0.5);
                report.push_str(&format!(
                    " GPU_ms n=32 median={:.3} p95={:.3}",
                    (ms[15] + ms[16]) * 0.5,
                    ms[30]
                ));
            } else {
                report.push_str(" GPU timestamps invalid");
            }
        } else {
            report.push_str(" GPU timestamps unavailable");
        }
        Ok(Some((report, median)))
    }

    fn draw_model(
        &self,
        device: &Device,
        queue: &Queue,
        target: &Texture,
        encoder: &mut CommandEncoder,
        rows: &[ModelRow],
        measure: bool,
    ) -> Option<Buffer> {
        for row in rows {
            let range = row.range();
            if !range.is_empty() {
                queue.write_buffer(
                    &self.model_points,
                    u64::from(range.start) * 32,
                    bytemuck::cast_slice(&row.samples[..range.len()]),
                );
            }
        }
        let view = target.create_view(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("trace animated models"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color::TRANSPARENT),
                        store: StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            if !rows.is_empty() {
                pass.set_pipeline(&self.model_pipeline);
                pass.set_bind_group(0, &self.model_bindings, &[]);
                pass.set_vertex_buffer(0, self.model_points.slice(..));
                for row in rows {
                    let range = row.range();
                    if !range.is_empty() {
                        pass.draw(range, 0..1);
                    }
                }
            }
        }
        let sample = measure.then(|| {
            let buf = gpu::buffer(
                device,
                u64::from(MODEL_WIDTH) * 16 * rows.len().max(1) as u64,
                BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            );
            // Only read back the active rows, packed in submission order.
            for (i, row) in rows.iter().enumerate() {
                if row.range().is_empty() {
                    continue;
                }
                let mut source = target.as_image_copy();
                source.origin.y = row.index;
                encoder.copy_texture_to_buffer(
                    source,
                    TexelCopyBufferInfo {
                        buffer: &buf,
                        layout: TexelCopyBufferLayout {
                            offset: i as u64 * u64::from(MODEL_WIDTH) * 16,
                            ..Default::default()
                        },
                    },
                    Extent3d {
                        width: MODEL_WIDTH,
                        height: 1,
                        depth_or_array_layers: 1,
                    },
                );
            }
            buf
        });
        sample
    }

    fn submit(
        &self,
        device: &Device,
        queue: &Queue,
        target: &Texture,
        geometry: &TextureView,
        params: &SunParams,
        frame_number: u64,
        model: Option<(&Texture, &[ModelRow])>,
    ) -> (Option<Buffer>, Option<Buffer>, Option<Buffer>) {
        let timestamp_writes = self
            .timestamps
            .as_ref()
            .filter(|_| (31..=62).contains(&frame_number))
            .map(|query_set| {
                let first = (frame_number as u32 - 31) * 2;
                RenderPassTimestampWrites {
                    query_set,
                    beginning_of_pass_write_index: Some(first),
                    end_of_pass_write_index: Some(first + 1),
                }
            });
        queue.write_buffer(&self.frame, 0, bytemuck::cast_slice(params));
        let mut encoder = device.create_command_encoder(&Default::default());
        let model_sample = model.and_then(|(texture, points)| {
            self.draw_model(
                device,
                queue,
                texture,
                &mut encoder,
                points,
                matches!(frame_number, 0 | 62),
            )
        });
        {
            let view = target.create_view(&Default::default());
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("trace sunlight"),
                timestamp_writes,
                color_attachments: &[
                    Some(RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: Operations {
                            load: LoadOp::Clear(Color::TRANSPARENT),
                            store: StoreOp::Store,
                        },
                    }),
                    Some(RenderPassColorAttachment {
                        view: geometry,
                        depth_slice: None,
                        resolve_target: None,
                        ops: Operations {
                            load: LoadOp::Clear(Color::TRANSPARENT),
                            store: StoreOp::Store,
                        },
                    }),
                ],
                depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                    view: &self.depth,
                    depth_ops: Some(Operations {
                        load: LoadOp::Clear(0.),
                        store: StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bindings, &[]);
            pass.draw(0..self.count, 0..1);
        }
        // Read results once after warmup for each comparison.
        let timing = self
            .timestamps
            .as_ref()
            .filter(|_| frame_number == 62)
            .map(|queries| {
                let resolve = gpu::buffer(
                    device,
                    512,
                    BufferUsages::QUERY_RESOLVE | BufferUsages::COPY_SRC,
                );
                let staging =
                    gpu::buffer(device, 512, BufferUsages::MAP_READ | BufferUsages::COPY_DST);
                encoder.resolve_query_set(queries, 0..64, &resolve, 0);
                encoder.copy_buffer_to_buffer(&resolve, 0, &staging, 0, 512);
                staging
            });
        let sample = matches!(frame_number, 0 | 62).then(|| {
            let buf = gpu::buffer(
                device,
                u64::from(WIDTH * HEIGHT * 8),
                BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            );
            encoder.copy_texture_to_buffer(
                target.as_image_copy(),
                TexelCopyBufferInfo {
                    buffer: &buf,
                    layout: TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(WIDTH * 8),
                        rows_per_image: None,
                    },
                },
                SIZE,
            );
            buf
        });
        queue.submit([encoder.finish()]);
        (sample, timing, model_sample)
    }
}

// Probe channels are final luminance, reflectance, pre-fill luminance
// and an exact integer with orientation and region flags.
fn pub_report(pixels: &[[u16; 4]]) -> String {
    let mut sums = [(0usize, 0_f64, 0_f64); 3];
    let mut far = (0usize, 0_f64);
    let mut ramp_count = 0;
    let mut ramp_sum = [0_f64; 2];
    let mut dark = [0usize; 2];
    let mut bright_changed = 0;
    for &[light, paint, raw, tag] in pixels {
        let tag = positive_half(tag) as usize;
        let i = match tag & 3 {
            0 => continue,
            group => group - 1,
        };
        if tag & 8 != 0 {
            ramp_count += 1;
            for (j, value) in [raw, light].into_iter().enumerate() {
                let level = positive_half(value);
                ramp_sum[j] += f64::from(level);
                dark[j] += usize::from(level < 0.005);
            }
        }
        if positive_half(raw) > 0.2 && raw != light {
            bright_changed += 1;
        }
        if tag & 4 != 0 {
            far.0 += 1;
            far.1 += f64::from(positive_half(light));
        }
        sums[i].0 += 1;
        sums[i].1 += f64::from(positive_half(light));
        sums[i].2 += f64::from(positive_half(paint));
    }
    let mut report = String::new();
    for (name, (count, light, paint)) in ["up", "wall", "down"].into_iter().zip(sums) {
        if count > 0 {
            report.push_str(&format!(
                " pub_{name}={count} light={:.7} reflectance={:.4}",
                light / count as f64,
                paint / count as f64
            ));
        }
    }
    if far.0 > 0 {
        report.push_str(&format!(
            " pub_far={} light={:.7}",
            far.0,
            far.1 / far.0 as f64
        ));
    }
    if ramp_count > 0 {
        report.push_str(&format!(
            " pub_ramp={ramp_count} mean={:.7}->{:.7} below_005={}->{}",
            ramp_sum[0] / ramp_count as f64,
            ramp_sum[1] / ramp_count as f64,
            dark[0],
            dark[1]
        ));
    }
    report.push_str(&format!(" bright_changed={bright_changed}"));
    report
}

#[test]
fn pub_probe_separates_shadow_lift_from_existing_light() {
    // Two wall samples with both region flags (14), one bright and one black before fill.
    let report = pub_report(&[[0x3800, 0, 0x3800, 0x4b00], [0x3400, 0, 0, 0x4b00]]);
    assert!(report.contains("pub_far=2"));
    assert!(report.contains("pub_ramp=2 mean=0.2500000->0.3750000 below_005=1->0 bright_changed=0"));
}

#[test]
fn pub_measurement_ignores_non_pub_pixels() {
    let data = [[0x3800, 0x3400, 0, 0x4000], [0x3c00, 0x3c00, 0, 0]];
    assert_eq!(
        pub_report(&data),
        " pub_wall=1 light=0.5000000 reflectance=0.2500 bright_changed=0"
    );
}

fn positive_half(r: u16) -> f32 {
    if r < 0x400 {
        f32::from(r) / 16777216.
    } else {
        f32::from_bits(((r as u32) << 13) + (112 << 23))
    }
}

// Compare against the direct mode's constant ambient, allowing for
// half-float rounding. Fully sheltered receivers can be black.
fn count_samples(pixels: &[[u16; 4]], ambient: f32) -> String {
    let (mut visible, mut blocked, mut brighter, mut lifted) = (0, 0, 0, 0);
    let mut darker = 0usize;
    let mut delta = 0.0_f64;
    for &[r, _, _, depth] in pixels {
        if depth == 0 {
            continue;
        }
        visible += 1;
        let red = positive_half(r);
        let above = red > ambient * 1.001;
        brighter += usize::from(above);
        if depth & 0x8000 != 0 {
            blocked += 1;
            let below = red < ambient * 0.999;
            lifted += usize::from(above);
            darker += usize::from(below);
            if above || below {
                delta += f64::from(red - ambient);
            }
        }
    }
    format!("receivers={visible} blocked={blocked} brighter={brighter} blocked_above_ambient={lifted} blocked_below_ambient={darker} mean_blocked_red_delta={:.7}", delta / blocked.max(1) as f64)
}

#[test]
fn separates_indirect_light_from_visible_sun() {
    let lit = [0x3800, 0, 0, 0x3c00]; // red = 0.5
    let back = [0x3400, 0, 0, 0x3c00]; // red = 0.25
    let shadow = [0x3400, 0, 0, 0xbc00];
    let bounce = [0x3800, 0, 0, 0xbc00];
    let enclosed = [0, 0, 0, 0xbc00];
    let dark = count_samples(&[enclosed, shadow], 0.25);
    assert!(dark.contains("blocked_below_ambient=1 mean_blocked_red_delta=-0.1250000"));
    let report = count_samples(&[lit, back, shadow, bounce, [0; 4]], 0.25);
    assert_eq!(
        report,
        "receivers=4 blocked=2 brighter=2 blocked_above_ambient=1 blocked_below_ambient=0 mean_blocked_red_delta=0.1250000"
    );
    assert!(count_samples(&[lit, shadow], 0.25).contains("blocked_above_ambient=0"));
    assert!(count_samples(&[lit], 0.25).contains("mean_blocked_red_delta=0.0000000"));
}
