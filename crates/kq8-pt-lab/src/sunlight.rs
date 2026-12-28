//! Rasterize the static receivers and query the sun on the display device.
use crate::{gpu, scene::Scene, Result};
use futures_lite::future::block_on;
use wgpu::*;

pub const WIDTH: u32 = 960;
pub const HEIGHT: u32 = 720;
const SIZE: Extent3d = Extent3d {
    width: WIDTH,
    height: HEIGHT,
    depth_or_array_layers: 1,
};

pub struct Sunlight {
    pipeline: RenderPipeline,
    bindings: BindGroup,
    frame: Buffer,
    depth: TextureView,
    count: u32,
    timestamps: Option<QuerySet>,
}

impl Sunlight {
    pub fn new(device: &Device, scene: &Scene, count: u32) -> Result<Self> {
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
                targets: &[Some(TextureFormat::Rgba16Float.into())],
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
        if let Some(e) = block_on(scope.pop()) {
            return Err(e.into());
        }
        let scope = device.push_error_scope(ErrorFilter::Validation);
        let frame = gpu::buffer(
            device,
            std::mem::size_of::<[[f32; 4]; 10]>() as u64,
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
        let bindings = device.create_bind_group(&BindGroupDescriptor {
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
        });
        if let Some(e) = block_on(scope.pop()) {
            return Err(e.into());
        }
        Ok(Self {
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
        params: &[[f32; 4]; 10],
        frame_number: u64,
        near_pub: bool,
    ) -> Result<Option<(String, Option<f64>)>> {
        // Warm up for 30 frames and sample 32 consecutive passes per mode.
        let measure = frame_number == 62;
        // On the measurement frame only, render the identical view without
        // the lantern first. Submit the real view last for display.
        let reference = if measure && params[9][3] > 0. {
            let mut off = *params;
            off[9] = [0.; 4];
            self.submit(device, queue, target, &off, 0).0
        } else {
            None
        };
        let pub_sample = if measure && near_pub {
            let mut probe = *params;
            probe[4][3] = 0.;
            self.submit(device, queue, target, &probe, 0).0
        } else {
            None
        };
        let (sample, timing) = self.submit(device, queue, target, params, frame_number);
        let Some(buf) = sample else { return Ok(None) };
        let pixels = gpu::read::<[u16; 4]>(device, buf)?;
        let mut report = count_samples(&pixels, params[6][0]);
        if let Some(off) = reference {
            let baseline = gpu::read::<[u16; 4]>(device, off)?;
            let mut changed = 0;
            let mut peak = 0.0_f32;
            for (lit, unlit) in pixels.iter().zip(baseline) {
                let gain = positive_half(lit[0]) - positive_half(unlit[0]);
                if gain > 0.001 {
                    changed += 1;
                }
                peak = peak.max(gain);
            }
            report.push_str(&format!(" lamp_pixels={changed} peak_red_gain={peak:.4}"));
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

    fn submit(
        &self,
        device: &Device,
        queue: &Queue,
        target: &Texture,
        params: &[[f32; 4]; 10],
        frame_number: u64,
    ) -> (Option<Buffer>, Option<Buffer>) {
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
        {
            let view = target.create_view(&Default::default());
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("trace sunlight"),
                timestamp_writes,
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color::TRANSPARENT),
                        store: StoreOp::Store,
                    },
                })],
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
        (sample, timing)
    }
}

// Probe values are linear luminance, average material reflectance, an
// unused channel, and the orientation class as an exact half float.
fn pub_report(pixels: &[[u16; 4]]) -> String {
    let mut sums = [(0usize, 0_f64, 0_f64); 3];
    for &[light, paint, _, tag] in pixels {
        let i = match tag {
            0x3c00 => 0,
            0x4000 => 1,
            0x4200 => 2,
            _ => continue,
        };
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
    report
}

#[test]
fn pub_measurement_ignores_non_pub_pixels() {
    let data = [[0x3800, 0x3400, 0, 0x4000], [0x3c00, 0x3c00, 0, 0]];
    assert_eq!(
        pub_report(&data),
        " pub_wall=1 light=0.5000000 reflectance=0.2500"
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
