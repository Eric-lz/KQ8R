use super::*;
use bevy::{camera::CameraProjection, tasks::block_on};

/// The eye starts above row 32, looking toward larger row numbers.
fn terrain(water: f32, hollow: f32, roof: f32, slope: f32) -> FogMap {
    let mut cells = Vec::new();
    for row in 0..257 {
        let height = slope * (row as f32 - 32.0);
        cells.extend([[height, water, hollow, roof]; 65]);
    }
    FogMap {
        width: 65,
        height: 257,
        spacing: 1.0,
        cells,
    }
}

type Pixel = [u16; 4];
const CLEAR: Pixel = [0, 0, 0, 0x3c00];

fn read_rays(device: &wgpu::Device, queue: &wgpu::Queue, volume: &wgpu::Texture) -> Vec<Pixel> {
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
    bytemuck::cast_slice(&bytes).to_vec()
}

fn mean_visibility(pixels: &[Pixel], distance: f32) -> f32 {
    // Interpolate between adjacent slices as the surface shader does.
    let depth = distance / RANGE * SIZE.depth_or_array_layers as f32;
    let lower = depth.floor() as usize;
    let upper = depth.ceil() as usize;
    let row_mean = |slice: usize| {
        pixels[(slice - 1) * 32..slice * 32]
            .iter()
            // Half floats from 0.5 to 1.0 have a uniform step of 1/2048.
            .map(|p| 1.0 - f32::from(0x3c00 - p[3]) / 2048.0)
            .sum::<f32>()
            / 32.0
    };
    let a = row_mean(lower);
    a + (row_mean(upper) - a) * depth.fract()
}

#[test]
#[ignore = "requires a local GPU"]
fn visibility() {
    let instance = wgpu::Instance::default();
    let adapter = block_on(instance.request_adapter(&default())).unwrap();
    let (device, queue) = block_on(adapter.request_device(&default())).unwrap();
    let image = Fog::image();
    let volume = device.create_texture(&image.texture_descriptor);
    let clip = PerspectiveProjection {
        fov: 1.0,
        aspect_ratio: 16.0 / 9.0,
        ..default()
    }
    .get_clip_from_view();

    let sample = |name: &str, map: &FogMap, height: f32, slope: f32, seconds: f32| {
        let eye = Vec3::new(32.0, height, -32.0);
        let world_from_clip =
            Mat4::from_translation(eye) * Mat4::from_rotation_x(slope.atan()) * clip.inverse();
        Fog::new(&device, map).draw(
            &device,
            &queue,
            &volume.create_view(&default()),
            world_from_clip,
            eye,
            seconds,
        );
        let pixels = read_rays(&device, &queue, &volume);
        for ray in 0..32 {
            let mut previous = CLEAR[3];
            for (i, row) in pixels.chunks_exact(32).enumerate() {
                let pixel = row[ray];
                if i < 6 {
                    assert_eq!(pixel, CLEAR, "{name} ray {ray} slice {i}");
                }
                assert!(
                    (0x3800..=previous).contains(&pixel[3]),
                    "{name} ray {ray} slice {i}"
                );
                previous = pixel[3];
            }
        }
        let near = mean_visibility(&pixels, 50.0);
        let far = mean_visibility(&pixels, RANGE);
        println!(
            "{name} height={height} slope={slope} time={seconds}s visibility 50={near:.4} 180={far:.4}"
        );
        pixels
    };

    let flat = terrain(0.0, 0.0, -1.0, 0.0);
    let ground = sample("ground", &flat, 1.0, 0.0, 0.0);
    let head = sample("head", &flat, 13.0, 0.0, 0.0);
    let ground_far = mean_visibility(&ground, RANGE);
    assert!(mean_visibility(&ground, 50.0) < 0.98);
    assert!((0.55..0.95).contains(&ground_far));
    assert!(mean_visibility(&head, 50.0) >= 0.97);
    assert!(mean_visibility(&head, RANGE) > ground_far);
    let far_row = ground.last_chunk::<32>().unwrap();
    assert!(far_row
        .iter()
        .all(|&[r, g, b, _]| 0 < r && r < g && g < b && b < 0x2a00));
    assert!(far_row.iter().any(|p| p[3] != far_row[0][3]));

    // The chase camera looks down at Connor from 50 units behind him.
    let chase = |name: &str, target: f32| {
        let rise = target - 27.0;
        let distance = rise.hypot(50.0);
        let mut total = 0.0;
        let mut min = 1.0_f32;
        let mut max = 0.0_f32;
        let times = [0.0, 10.0, 20.0, 30.0, 40.0, 50.0];
        for seconds in times {
            let pixels = sample(name, &flat, 27.0, rise / 50.0, seconds);
            let visibility = mean_visibility(&pixels, distance);
            total += visibility;
            min = min.min(visibility);
            max = max.max(visibility);
        }
        let mean = total / times.len() as f32;
        println!(
            "{name} distance={distance:.2} visibility mean={mean:.4} range={min:.4}..{max:.4}"
        );
        (mean, min, max)
    };
    let (feet, low, high) = chase("chase feet", 0.0);
    let (_, head_min, _) = chase("chase head", 13.0);
    assert!(head_min > 0.97);
    assert!(feet > 0.88 && feet < 0.97);
    assert!(high - low > 0.002);

    let water = terrain(1.0, 0.0, -1.0, 0.0);
    let hollow = terrain(0.0, 1.0, -1.0, 0.0);
    let ridge = terrain(0.0, -1.0, -1.0, 0.0);
    let far = |name: &str, map: &FogMap| mean_visibility(&sample(name, map, 1.0, 0.0, 0.0), RANGE);
    assert!(far("water", &water) < ground_far);
    assert!(far("hollow", &hollow) < far("ridge", &ridge));

    let covered = terrain(0.0, 0.0, 4.0, 0.0);
    let uphill = terrain(0.0, 0.0, -1.0, 0.1);
    for (name, map) in [("roof", &covered), ("below ground", &uphill)] {
        let pixels = sample(name, map, 1.0, 0.0, 0.0);
        assert!(pixels.iter().all(|p| *p == CLEAR), "{name}");
    }
    // A rising ray leaves the low mist on level land but follows it uphill.
    let climb = sample("uphill", &uphill, 1.0, 0.1, 0.0);
    let above = sample("above flat", &flat, 1.0, 0.1, 0.0);
    assert!(mean_visibility(&climb, RANGE) < mean_visibility(&above, RANGE));

    let repeat = sample("repeat", &flat, 1.0, 0.0, 0.0);
    let drift = sample("drift", &flat, 1.0, 0.0, 30.0);
    assert!(ground == repeat, "mist changed at fixed simulation time");
    assert!(ground != drift, "mist stayed still over 30 seconds");
}
