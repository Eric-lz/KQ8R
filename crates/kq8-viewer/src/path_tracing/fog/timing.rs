//! Measure the fog compute pass once per grid, reading back all samples together.
use std::time::Duration;

const WARMUP: u64 = 30;
const SAMPLES: usize = 32;
const LAST_FRAME: u64 = WARMUP + SAMPLES as u64;
const QUERIES: u32 = 2 * SAMPLES as u32;
type Timestamps = [[u64; 2]; SAMPLES];

pub(super) struct Timer {
    queries: wgpu::QuerySet,
}

fn first_query(frame: u64) -> Option<u32> {
    (WARMUP + 1..=LAST_FRAME)
        .contains(&frame)
        .then(|| 2 * (frame - WARMUP - 1) as u32)
}

impl Timer {
    pub(super) fn new(device: &wgpu::Device) -> Option<Self> {
        if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        Some(Self {
            queries: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("fog pass timings"),
                ty: wgpu::QueryType::Timestamp,
                count: QUERIES,
            }),
        })
    }

    pub(super) fn writes(&self, frame: u64) -> Option<wgpu::ComputePassTimestampWrites<'_>> {
        let first = first_query(frame)?;
        Some(wgpu::ComputePassTimestampWrites {
            query_set: &self.queries,
            beginning_of_pass_write_index: Some(first),
            end_of_pass_write_index: Some(first + 1),
        })
    }

    /// Called after submitting the frame, so the last pair is ready before the resolve.
    pub(super) fn report(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: u64,
    ) -> Option<String> {
        if frame != LAST_FRAME {
            return None;
        }
        Some(match self.read(device, queue) {
            Ok((median, p95)) => format!("GPU_ms n={SAMPLES} median={median:.3} p95={p95:.3}"),
            Err(error) => format!("GPU timing failed: {error}"),
        })
    }

    fn read(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<(f64, f64), Box<dyn std::error::Error>> {
        let size = size_of::<Timestamps>() as u64;
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("fog timestamps"),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let resolve = buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC);
        let staging = buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.resolve_query_set(&self.queries, 0..QUERIES, &resolve, 0);
        encoder.copy_buffer_to_buffer(&resolve, 0, &staging, 0, size);
        let submission = queue.submit([encoder.finish()]);

        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let slice = staging.slice(..);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        device.poll(wgpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: Some(Duration::from_secs(30)),
        })?;
        rx.recv_timeout(Duration::from_secs(1))??;
        let view = slice.get_mapped_range()?;
        Ok(stats(
            bytemuck::from_bytes(&view),
            queue.get_timestamp_period(),
        )?)
    }
}

fn stats(ticks: &Timestamps, period_ns: f32) -> Result<(f64, f64), &'static str> {
    let mut ms =
        ticks.map(|[start, end]| end.saturating_sub(start) as f64 * period_ns as f64 / 1e6);
    if ms.iter().any(|time| !time.is_finite() || *time <= 0.0) {
        return Err("invalid GPU timestamps");
    }
    ms.sort_by(f64::total_cmp);
    let middle = SAMPLES / 2;
    let rank = (95 * SAMPLES).div_ceil(100);
    Ok(((ms[middle - 1] + ms[middle]) * 0.5, ms[rank - 1]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_exactly_frames_31_through_62() {
        assert_eq!(first_query(0), None);
        assert_eq!(first_query(30), None);
        assert_eq!(first_query(31), Some(0));
        assert_eq!(first_query(62), Some(62));
        assert_eq!(first_query(63), None);
    }

    #[test]
    fn converts_ticks_to_milliseconds_before_reporting_median_and_p95() {
        let ticks = std::array::from_fn(|i| [100, 100 + (32 - i as u64) * 500_000]);
        assert_eq!(stats(&ticks, 2.0), Ok((16.5, 31.0)));
    }

    #[test]
    fn rejects_missing_or_reversed_timestamps() {
        let mut ticks = [[1, 2]; SAMPLES];
        ticks[12] = [0, 0];
        assert!(stats(&ticks, 1.0).is_err());
        ticks[12] = [12, 10];
        assert!(stats(&ticks, 1.0).is_err());
    }
}
