//! Compare path counts and filters in memory, only on an explicit profile.
use super::*;

type Pixel = [f32; 4];

fn read_ms(device: &Device, queue: &Queue, times: Buffer) -> Result<Vec<f64>> {
    gpu::read::<[u64; 2]>(device, times)?
        .into_iter()
        .map(|[a, b]| {
            if b <= a {
                return Err("invalid indirect timestamps".into());
            }
            Ok((b - a) as f64 * queue.get_timestamp_period() as f64 / 1e6)
        })
        .collect()
}

fn median(mut times: Vec<f64>) -> f64 {
    times.sort_by(f64::total_cmp);
    let half = times.len() / 2;
    (times[half - 1] + times[half]) * 0.5
}

// Measure error before albedo and display conversion. Exclude backgrounds,
// but include dark receivers and report rejected-neighbour areas separately.
fn metrics(reference: &[Pixel], candidate: &[Pixel], edges: &[Pixel]) -> String {
    let mut errors = Vec::new();
    let (mut squared, mut boundary, mut edge_count) = (0., 0., 0);
    let mut energy = [0.; 2];
    for ((a, b), mask) in reference.iter().zip(candidate).zip(edges) {
        if a[3] == 0. {
            continue;
        }
        let mut error = 0.;
        for c in 0..3 {
            let delta = f64::from(a[c] - b[c]);
            error += delta * delta / 3.;
            energy[0] += f64::from(a[c]);
            energy[1] += f64::from(b[c]);
        }
        squared += error;
        if mask[3] > 0. {
            boundary += error;
            edge_count += 1;
        }
        errors.push(error.sqrt());
    }
    let n = errors.len();
    if n == 0 {
        return "no surface pixels".into();
    }
    let (_, p95, _) = errors.select_nth_unstable_by(n * 95 / 100, f64::total_cmp);
    format!(
        "rmse={:.6} p95={p95:.6} boundary={:.6} edges={edge_count}/{n} rgb_ratio={:.5}",
        (squared / n as f64).sqrt(),
        (boundary / edge_count.max(1) as f64).sqrt(),
        energy[1] / energy[0].max(1e-12)
    )
}

impl Sunlight {
    pub(super) fn profile_indirect(
        &self,
        device: &Device,
        queue: &Queue,
        target: &Texture,
        geometry: &TextureView,
        indirect: &TextureView,
        params: &SunParams,
    ) -> Result<String> {
        if params[5][3] == 0. {
            return Err("enable bounce lighting for indirect study".into());
        }
        let mut report = format!(
            "\nPT indirect eye={:?} lights={} depth={} reference=128",
            params[4], params[8][0], params[6][3]
        );
        let frame = |paths: u32| {
            let mut p = *params;
            p[8][1] = -(paths as f32);
            p
        };
        let draw =
            |paths, index| self.submit(device, queue, target, geometry, &frame(paths), index, None);
        let image = |paths| -> Result<Vec<Pixel>> {
            let data = draw(paths, 0).0.ok_or("missing surface image")?;
            Ok(gpu::read::<[u16; 4]>(device, data)?
                .into_iter()
                .map(|[r, g, b, d]| {
                    [
                        positive_half(r),
                        positive_half(g),
                        positive_half(b),
                        f32::from(d),
                    ]
                })
                .collect())
        };
        let counts = [8, 4, 2, 1];
        let mut times: [Vec<f64>; 4] = Default::default();
        for paths in counts {
            draw(paths, 1);
        }
        for block in 0..2 {
            let order = |i: usize| (i + i / 4 + block) % 4;
            let mut staging = None;
            for i in 0..32 {
                staging = draw(counts[order(i)], 31 + i as u64).1;
            }
            let ticks = read_ms(device, queue, staging.ok_or("missing indirect timings")?)?;
            for (i, ms) in ticks.into_iter().enumerate() {
                times[order(i)].push(ms);
            }
        }
        let reference = image(128)?;
        let view = target.create_view(&Default::default());
        let bytes = u64::from(WIDTH * HEIGHT) * 16;
        let output = gpu::buffer(
            device,
            bytes,
            BufferUsages::STORAGE | BufferUsages::COPY_SRC,
        );
        let mut filters = Vec::new();
        for radius in [1, 2] {
            let source = format!(
                "const RADIUS: i32 = {radius};\n{}",
                include_str!("indirect_study.wesl")
            );
            let pipeline = gpu::compile(device, &source)?;
            let bindings = device.create_bind_group(&BindGroupDescriptor {
                label: Some("indirect filter study"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: BindingResource::TextureView(&view),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: BindingResource::TextureView(geometry),
                    },
                    BindGroupEntry {
                        binding: 2,
                        resource: BindingResource::TextureView(indirect),
                    },
                    BindGroupEntry {
                        binding: 3,
                        resource: output.as_entire_binding(),
                    },
                ],
            });
            filters.push((pipeline, bindings));
        }
        let queries = self.timestamps.as_ref().ok_or("missing GPU timestamps")?;
        for (paths, samples) in counts.into_iter().zip(times) {
            let raw = image(paths)?;
            let trace = median(samples);
            for (index, (pipeline, bindings)) in filters.iter().enumerate() {
                let mut encoder = device.create_command_encoder(&Default::default());
                for i in 0..32 {
                    let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
                        label: Some("indirect filter"),
                        timestamp_writes: Some(ComputePassTimestampWrites {
                            query_set: queries,
                            beginning_of_pass_write_index: Some(2 * i),
                            end_of_pass_write_index: Some(2 * i + 1),
                        }),
                    });
                    pass.set_pipeline(pipeline);
                    pass.set_bind_group(0, bindings, &[]);
                    pass.dispatch_workgroups(WIDTH.div_ceil(8), HEIGHT.div_ceil(8), 1);
                }
                let resolve = gpu::buffer(
                    device,
                    512,
                    BufferUsages::QUERY_RESOLVE | BufferUsages::COPY_SRC,
                );
                let staging =
                    gpu::buffer(device, 512, BufferUsages::MAP_READ | BufferUsages::COPY_DST);
                let values = gpu::buffer(
                    device,
                    bytes,
                    BufferUsages::MAP_READ | BufferUsages::COPY_DST,
                );
                encoder.resolve_query_set(queries, 0..64, &resolve, 0);
                encoder.copy_buffer_to_buffer(&resolve, 0, &staging, 0, 512);
                encoder.copy_buffer_to_buffer(&output, 0, &values, 0, bytes);
                queue.submit([encoder.finish()]);
                let filter = median(read_ms(device, queue, staging)?);
                let result = gpu::read::<Pixel>(device, values)?;
                if index == 0 {
                    report.push_str(&format!(
                        "\nPT indirect paths={paths} width=1 trace_ms={trace:.3} {}",
                        metrics(&reference, &raw, &result)
                    ));
                }
                report.push_str(&format!("\nPT indirect paths={paths} width={} filter_ms={filter:.3} estimated_ms={:.3} {}",
                    3+index*2,trace+filter,metrics(&reference,&result,&result)));
            }
        }
        Ok(report)
    }
}
