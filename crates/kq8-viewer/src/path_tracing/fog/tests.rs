use super::*;
const SIZE: wgpu::Extent3d = size(FogQuality::High);
fn high() -> Settings {
    Settings {
        quality: FogQuality::High,
        ..Settings::from(&Kq8rSettings::default())
    }
}

#[test]
fn profile_for_world() {
    assert_eq!(Profile::for_world("DAVENTRY"), Some(Profile::Daventry));
    assert_eq!(Profile::for_world("sWaMp"), Some(Profile::Swamp));
    assert_eq!(Profile::for_world("CaStLeD"), Some(Profile::CastleD));
    assert_eq!(Profile::for_world("IcEwOrLd"), Some(Profile::IceWorld));
    assert_eq!(Profile::for_world("Snowexit"), None);
    assert_eq!(Profile::for_world("DeadCity"), None);
    assert_eq!(Profile::for_world("Swamp2"), None);
    assert_eq!(Profile::for_world(""), None);
}

#[test]
fn history_rejects_camera_time_light_and_shadow_changes() {
    let mut history = History::default();
    let mut upload = [[0.; 4]; 12];
    assert!(!history.unchanged(&upload, 0));
    assert!(history.unchanged(&upload, 0));
    for row in [0, 4, 5, 7, 8, 10] {
        upload[row][3] += 1.;
        assert!(!history.unchanged(&upload, 0));
    }
    assert!(!history.unchanged(&upload, 1));
    assert!(!history.unchanged(&upload[..9], 1));
}

use bevy::{camera::CameraProjection, tasks::block_on};
use kq8_pt_lab::scene::Scene;
use wgpu::{Device, Queue};

fn ray_device() -> (Device, Queue) {
    let api = wgpu::Backends::VULKAN;
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: api,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let rays = wgpu::Features::EXPERIMENTAL_RAY_QUERY;
    let adapter = block_on(instance.enumerate_adapters(api))
        .into_iter()
        .find(|a| a.features().contains(rays))
        .expect("requires Vulkan ray queries");
    block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: rays,
        required_limits:
            wgpu::Limits::default().using_minimum_supported_acceleration_structure_values(),
        // SAFETY: these local tests trace against fixed, known triangles.
        experimental_features: unsafe { wgpu::ExperimentalFeatures::enabled() },
        ..default()
    }))
    .unwrap()
}

// A floor below the sampled air keeps the clear scene nonempty.
fn scene(device: &Device, queue: &Queue, shade_left: bool) -> Scene {
    let vertex = |x, y, z| [[x, y, z, 1.0], [0.5; 4]];
    let mut triangles = vec![
        vertex(0., -1., 0.),
        vertex(64., -1., 0.),
        vertex(32., -1., -256.),
    ];
    if shade_left {
        // Only rays left of x=32 meet this canopy when tracing straight up.
        let a = vertex(0., 10., 0.);
        let b = vertex(32., 10., 0.);
        let c = vertex(32., 10., -256.);
        let d = vertex(0., 10., -256.);
        triangles.extend([a, b, c, a, c, d]);
    }
    Scene::from_triangles(device, queue, &triangles)
}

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
    visibility_between(pixels, distance, 0..32)
}

fn visibility_between(pixels: &[Pixel], distance: f32, rays: std::ops::Range<usize>) -> f32 {
    // Interpolate between adjacent slices as the surface shader does.
    let depth = distance / RANGE * SIZE.depth_or_array_layers as f32;
    let lower = depth.floor() as usize;
    let upper = depth.ceil() as usize;
    let row_mean = |slice: usize| {
        pixels[(slice - 1) * 32..slice * 32][rays.clone()]
            .iter()
            // Half floats from 0.5 to 1.0 have a uniform step of 1/2048.
            .map(|p| 1.0 - f32::from(0x3c00 - p[3]) / 2048.0)
            .sum::<f32>()
            / rays.len() as f32
    };
    let a = row_mean(lower);
    a + (row_mean(upper) - a) * depth.fract()
}

fn world_from_clip(eye: Vec3, slope: f32) -> Mat4 {
    let clip = PerspectiveProjection {
        fov: 1.0,
        aspect_ratio: 16.0 / 9.0,
        ..default()
    }
    .get_clip_from_view();

    Mat4::from_translation(eye) * Mat4::from_rotation_x(slope.atan()) * clip.inverse()
}

fn mist_sampler(height: f32) -> impl Fn(Profile, &FogMap, f32, f32) -> Vec<Pixel> {
    let (device, queue) = ray_device();
    let scene = scene(&device, &queue, false);
    let volume = device.create_texture(&Fog::image(FogQuality::High).texture_descriptor);
    let view = volume.create_view(&default());
    let eye = Vec3::new(32., height, -32.);
    move |profile, map: &FogMap, seconds, slope| {
        let mut fog = Fog::new(&device, map, &scene.tree);
        fog.profile = profile;
        fog.draw(
            high(),
            &wake::Wake::default(),
            &mut History::default(),
            0,
            &device,
            &queue,
            &view,
            world_from_clip(eye, slope),
            eye,
            seconds,
            [[0.; 4]; 2],
            &[],
        );
        read_rays(&device, &queue, &volume)
    }
}

#[test]
#[ignore = "requires Vulkan ray queries"]
fn swamp_mist() {
    let sample = mist_sampler(1.);
    let compare = |name: &str, water: f32, hollow: f32| {
        let map = terrain(water, hollow, -1., 0.);
        let daventry = sample(Profile::Daventry, &map, 0., 0.);
        let swamp = sample(Profile::Swamp, &map, 0., 0.);
        let row = swamp.last_chunk::<32>().unwrap();
        let baseline = mean_visibility(&daventry, RANGE);
        let visibility = mean_visibility(&swamp, RANGE);
        println!(
            "{name} visibility Daventry={baseline:.4} Swamp={visibility:.4} Swamp centre RGBA (half bits)={:?}",
            row[16]
        );
        assert!(visibility < baseline, "{name}");
        assert!(
            row.iter().all(|&[r, g, b, _]| 0 < b && b < r && r < g),
            "{name}"
        );
        visibility
    };
    let dry = compare("dry", 0., 0.);
    assert!(compare("water", 1., 0.) < dry);
    assert!(compare("hollow", 0., 1.) < dry);

    let covered = terrain(1., 1., 4., 0.);
    let roof = sample(Profile::Swamp, &covered, 0., 0.);
    assert!(roof.iter().all(|p| *p == CLEAR));
}

#[test]
#[ignore = "requires Vulkan ray queries"]
fn ice_world_mist() {
    let sample = mist_sampler(1.);
    let flat = terrain(0., 0., -1., 0.);
    let daventry = sample(Profile::Daventry, &flat, 0., 0.);
    let ice = sample(Profile::IceWorld, &flat, 0., 0.);
    let row = ice.last_chunk::<32>().unwrap();
    let water = sample(Profile::IceWorld, &terrain(1., 0., -1., 0.), 0., 0.);
    let baseline = mean_visibility(&daventry, RANGE);
    let reference = mean_visibility(&water, RANGE);
    let visibility = mean_visibility(&ice, RANGE);
    println!(
        "High visibility Daventry={baseline:.4} IceWorld dry={visibility:.4} water={reference:.4} centre RGBA (half bits)={:?}",
        row[16]
    );
    assert!((reference - 0.8264).abs() < 0.002);
    assert!(baseline < reference && visibility < reference);
    assert!(row.iter().all(|&[r, g, b, _]| 0 < r && r < g && g < b));

    let drift = sample(Profile::IceWorld, &flat, 30., 0.);
    assert!(ice.iter().zip(&drift).any(|(a, b)| a[3] != b[3]));
    let roof = sample(Profile::IceWorld, &terrain(0., 0., 4., 0.), 0., 0.);
    assert!(roof.iter().all(|p| *p == CLEAR));
}

#[test]
#[ignore = "requires Vulkan ray queries"]
fn ice_world_chase() {
    let sample = mist_sampler(27.);
    let dry = terrain(0., 0., -1., 0.);
    let water = terrain(1., 0., -1., 0.);
    let opacity = |target: f32| {
        let rise = target - 27.;
        let distance = rise.hypot(50.);
        let mean = |map: &FogMap| {
            let times = [0., 10., 20., 30., 40., 50.];
            let mut total = 0.;
            for seconds in times {
                let pixels = sample(Profile::IceWorld, map, seconds, rise / 50.);
                total += 1. - mean_visibility(&pixels, distance);
            }
            total / times.len() as f32
        };
        let snow = mean(&dry);
        let reference = mean(&water);
        println!(
            "High IceWorld chase target={target} mean opacity dry={snow:.5} water={reference:.5}"
        );
        (snow, reference)
    };
    let (feet, water_feet) = opacity(0.);
    let (head, water_head) = opacity(13.);
    assert!(water_feet > 0. && feet > 2. * water_feet);
    assert_eq!(head, water_head);
}

#[test]
#[ignore = "requires Vulkan ray queries"]
fn visibility() {
    let (device, queue) = ray_device();
    let scene = scene(&device, &queue, false);
    let volume = device.create_texture(&Fog::image(FogQuality::High).texture_descriptor);
    let sample = |name: &str, map: &FogMap, height: f32, slope: f32, seconds: f32| {
        let eye = Vec3::new(32.0, height, -32.0);
        Fog::new(&device, map, &scene.tree).draw(
            high(),
            &wake::Wake::default(),
            &mut History::default(),
            0,
            &device,
            &queue,
            &volume.create_view(&default()),
            world_from_clip(eye, slope),
            eye,
            seconds,
            [[0.0; 4]; 2],
            &[],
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
    assert!(
        far_row
            .iter()
            .all(|&[r, g, b, _]| 0 < r && r < g && g < b && b < 0x2a00)
    );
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

#[test]
#[ignore = "requires Vulkan ray queries"]
fn sunlight() {
    let (device, queue) = ray_device();
    let clear = scene(&device, &queue, false);
    let shaded = scene(&device, &queue, true);
    let flat = terrain(0.0, 0.0, -1.0, 0.0);
    let covered = terrain(0.0, 0.0, 4.0, 0.0);
    let volume = device.create_texture(&Fog::image(FogQuality::High).texture_descriptor);
    let eye = Vec3::new(32.0, 1.0, -32.0);
    let render = |settings: Settings, scene: &Scene, map: &FogMap, sun: [[f32; 4]; 2]| {
        Fog::new(&device, map, &scene.tree).draw(
            settings,
            &wake::Wake::default(),
            &mut History::default(),
            0,
            &device,
            &queue,
            &volume.create_view(&default()),
            world_from_clip(eye, 0.0),
            eye,
            0.0,
            sun,
            &[],
        );
        let pixels = read_rays(&device, &queue, &volume);
        assert!(pixels[..6 * 32].iter().all(|p| *p == CLEAR));
        pixels
    };
    let rgb = [1.0, 1.0, 1.0, 0.0];
    let overhead = [[0.0, 1.0, 0.0, 0.0], rgb];
    let sample = |scene, map, sun| render(high(), scene, map, sun);
    let ambient = sample(&clear, &flat, [[0.0; 4]; 2]);
    assert!(
        render(
            Settings {
                sun: false,
                ..high()
            },
            &clear,
            &flat,
            overhead
        ) == ambient
    );
    let visibility = |settings| mean_visibility(&render(settings, &clear, &flat, overhead), 50.);
    let baseline = visibility(high());
    assert!(
        visibility(Settings {
            density: 25,
            ..high()
        }) > baseline
    );
    assert!(
        visibility(Settings {
            density: 200,
            ..high()
        }) < baseline
    );
    assert!(
        visibility(Settings {
            ground: false,
            ..high()
        }) > baseline
    );
    let lit = sample(&clear, &flat, overhead);
    let partial = sample(&shaded, &flat, overhead);
    let forward = sample(&clear, &flat, [[0.0, 0.0, -1.0, 0.0], rgb]);
    let roof = sample(&clear, &covered, overhead);
    assert!(roof.iter().all(|p| *p == CLEAR));

    for i in 0..ambient.len() {
        assert_eq!(
            partial[i],
            if i % 32 < 16 { ambient[i] } else { lit[i] },
            "pixel {i}"
        );
        assert_eq!(lit[i][3], ambient[i][3]);
        assert_eq!(forward[i][3], ambient[i][3]);
    }
    // Positive half floats sort by their bit patterns.
    for i in ambient.len() - 32..ambient.len() {
        for channel in 0..3 {
            assert!(lit[i][channel] > ambient[i][channel]);
            assert!(forward[i][channel] > lit[i][channel]);
        }
    }
    println!(
        "180 units visibility={:.4} centre blue (half bits) ambient/blocked/lit/forward={:?}",
        mean_visibility(&lit, RANGE),
        [&ambient, &partial, &lit, &forward].map(|p| p[p.len() - 17][2])
    );
}

#[test]
#[ignore = "requires Vulkan ray queries"]
fn local_light() {
    let (device, queue) = ray_device();
    let clear = scene(&device, &queue, false);
    let shaded = scene(&device, &queue, true);
    let flat = terrain(0.0, 0.0, -1.0, 0.0);
    let covered = terrain(0.0, 0.0, 4.0, 0.0);
    let fog = Fog::new(&device, &flat, &clear.tree);
    let shadow = Fog::new(&device, &flat, &shaded.tree);
    let roof = Fog::new(&device, &covered, &clear.tree);
    let volume = device.create_texture(&Fog::image(FogQuality::High).texture_descriptor);
    let view = volume.create_view(&default());
    let eye = Vec3::new(32.0, 1.0, -32.0);
    let render = |settings: Settings, pass: &Fog, lights: &[[f32; 4]]| {
        pass.draw(
            settings,
            &wake::Wake::default(),
            &mut History::default(),
            0,
            &device,
            &queue,
            &view,
            world_from_clip(eye, 0.0),
            eye,
            0.0,
            [[0.0; 4]; 2],
            lights,
        );
        read_rays(&device, &queue, &volume)
    };

    // Amber with zero blue lets us measure the glow separately from ambient.
    // At y=14 the emitter sits above the y=10 canopy. From x<32 to x=24
    // the entire segment stays on the shadowed side of the canopy edge.
    let lamp = |x, y| {
        [
            [x, y, -102.0, 2.0],
            [1.0, 0.35, 0.0, 30.0],
            [32.0, 10.0, 0.0, 0.0],
        ]
    };
    let left = lamp(24.0, 14.0);
    let right = lamp(40.0, 14.0);
    let sample = |pass: &Fog, lights: &[[f32; 4]]| render(high(), pass, lights);
    let ambient = sample(&fog, &[]);
    assert!(
        render(
            Settings {
                local: false,
                ..high()
            },
            &fog,
            &left
        ) == ambient
    );
    let lit = sample(&fog, &left);
    let moved = sample(&fog, &right);
    let off = sample(&fog, &[]);
    let distant = sample(&fog, &lamp(24.0, 60.0));
    let blocked = sample(&shadow, &left);
    let open = sample(&shadow, &right);
    let indoor = sample(&roof, &left);
    assert!(off == ambient, "removed light left a glow");
    assert!(distant == ambient, "light exceeded its reach");
    assert!(indoor.iter().all(|p| *p == CLEAR));

    for i in 0..ambient.len() {
        assert_eq!(lit[i][3], ambient[i][3]);
        assert_eq!(moved[i][3], ambient[i][3]);
        if i % 32 < 16 {
            assert_eq!(blocked[i], ambient[i], "light leaked at pixel {i}");
        } else {
            assert_eq!(open[i], moved[i], "false shadow at pixel {i}");
        }
    }

    // At 75 units the outer rays pass just beneath each lamp.
    let l = 39 * 32;
    let r = l + 31;
    for (near, light, other) in [(l, &lit, &moved), (r, &moved, &lit)] {
        let [red, green, blue, _] = light[near];
        let base = ambient[near];
        println!(
            "ray {} ambient/lit/blocked/moved/off RGBA (half bits)={:?}",
            near % 32,
            [&ambient, &lit, &blocked, &moved, &off].map(|p| p[near])
        );
        assert!(red > base[0] && green > base[1]);
        assert_eq!(blue, base[2]);
        // Positive half floats sort by their bit patterns. Compare each
        // ray at fixed density before and after moving the emitter.
        assert!(light[near][0] > other[near][0]);
    }
}

#[test]
#[ignore = "requires Vulkan ray queries"]
fn interactive_mist() {
    let (device, queue) = ray_device();
    let scene = scene(&device, &queue, false);
    let fog = Fog::new(&device, &terrain(0., 0., -1., 0.), &scene.tree);
    let volume = device.create_texture(&Fog::image(FogQuality::High).texture_descriptor);
    let view = volume.create_view(&default());
    let active = Settings {
        interactive: true,
        ..high()
    };
    // Hold the wind still to isolate the disturbance. Look down a path
    // that ends 70 units ahead, then read just beyond the feet.
    let sample = |settings: Settings, trail: &wake::Wake, height: f32| {
        let eye = Vec3::new(32., height, -32.);
        fog.draw(
            settings,
            trail,
            &mut History::default(),
            0,
            &device,
            &queue,
            &view,
            world_from_clip(eye, 0.),
            eye,
            0.,
            [[0.; 4]; 2],
            &[],
        );
        read_rays(&device, &queue, &volume)
    };
    let trail = |x: f32, speed: f32| {
        let mut path = wake::Wake::default();
        for tick in 0..=15 {
            let t = tick as f64 / 15.;
            path.advance(t, Vec3::new(x, 0., -102. + speed * (1. - t as f32)), true);
        }
        path
    };
    let empty = wake::Wake::default();
    let mut run = trail(32., 24.);
    let still = sample(active, &empty, 1.);
    assert!(sample(high(), &run, 1.) == still);
    let ground_off = Settings {
        ground: false,
        ..active
    };
    assert!(sample(ground_off, &run, 1.) == sample(ground_off, &empty, 1.));
    assert!(sample(active, &run, 9.) == sample(active, &empty, 9.));
    let centre = |pixels: &[Pixel]| pixels[42 * 32 + 16][3];
    let baseline = centre(&still);
    let walking = centre(&sample(active, &trail(32., 11.), 1.));
    let running = centre(&sample(active, &run, 1.));
    let edge = centre(&sample(active, &trail(37.5, 24.), 1.));
    println!(
        "wake transmission (half bits) edge={edge} still={baseline} walking={walking} running={running}"
    );
    assert!(edge < baseline && baseline < walking && walking < running);
    for tick in 16..=35 {
        run.advance(tick as f64 / 15., Vec3::new(32., 0., -102.), true);
    }
    assert!(sample(active, &run, 1.) == still);
}

#[test]
#[ignore = "requires Vulkan ray queries"]
fn chase_wake() {
    let (device, queue) = ray_device();
    let scene = scene(&device, &queue, false);
    let fog = Fog::new(&device, &terrain(0., 0., -1., 0.), &scene.tree);
    let volume = device.create_texture(&Fog::image(FogQuality::High).texture_descriptor);
    let view = volume.create_view(&default());
    let active = Settings {
        interactive: true,
        ..high()
    };
    // Look at the ground five units behind Connor. Shift his path sideways
    // for the fringe measurement so both samples see the same patch of mist.
    let eye = Vec3::new(32., 20., -32.);
    let clip = world_from_clip(eye, -20. / 45.);
    let distance = 20_f32.hypot(45.);
    let transmission = |offset: f32, speed: f32| {
        let mut trail = wake::Wake::default();
        for tick in 0..=18 {
            let z = -82. + speed * (18 - tick) as f32 / 15.;
            trail.advance(tick as f64 / 15., Vec3::new(32. + offset, 0., z), true);
        }
        let times = [0., 10., 20., 30., 40., 50.];
        let mut total = 0.;
        for seconds in times {
            fog.draw(
                active,
                &trail,
                &mut History::default(),
                0,
                &device,
                &queue,
                &view,
                clip,
                eye,
                seconds,
                [[0.; 4]; 2],
                &[],
            );
            let pixels = read_rays(&device, &queue, &volume);
            total += visibility_between(&pixels, distance, 15..17);
        }
        100. * total / times.len() as f32
    };
    let still = transmission(0., 0.);
    for (gait, speed) in [("walk", 11.), ("run", 24.)] {
        for (position, offset) in [("centre", 0.), ("edge", 6.5)] {
            let moving = transmission(offset, speed);
            println!(
                "chase {gait} {position} transmission={moving:.4}% still={still:.4}% change={:+.4} percentage points",
                moving - still
            );
            if offset == 0. {
                assert!(moving > still, "the path should clear");
            } else {
                assert!(
                    moving < still - 0.5,
                    "the displaced bank should register in the chase view"
                );
            }
        }
    }
}

#[test]
#[ignore = "requires Vulkan ray queries and stock CastleD data in KQ8_GAME_DIR"]
fn castle_vaults() {
    use super::super::{Log, display_coordinates, load, triangles};
    let game = kq8_data::GameDir::open(std::env::var_os("KQ8_GAME_DIR").unwrap()).unwrap();
    let world = load::World::open(&game, "CastleD").unwrap();
    let mut log = Log::create("castle-vaults").unwrap();
    log.quiet = true;
    let ground = load::load_ground(&game, &world, &mut log).unwrap();
    let objects = load::load_objects(&game, &world, &ground.terrain, &mut log, None, None);
    let (mut vertices, count) = triangles(&ground, &objects, false);
    display_coordinates(&mut vertices);
    let map = FogMap::build(&ground.terrain, &vertices[3 * count..]);
    let (device, queue) = ray_device();
    let scene = Scene::from_triangles(&device, &queue, &vertices);
    let mut fog = Fog::new(&device, &map, &scene.tree);
    fog.profile = Profile::CastleD;
    let volume = device.create_texture(&Fog::image(FogQuality::High).texture_descriptor);
    let view = volume.create_view(&default());
    let sample = |eye: Vec3, sun: bool, density| {
        let direction = Vec3::new(0., 0.66, 1.).normalize().extend(0.).to_array();
        fog.draw(
            Settings {
                sun,
                density,
                ground: false,
                ..high()
            },
            &wake::Wake::default(),
            &mut History::default(),
            0,
            &device,
            &queue,
            &view,
            Mat4::from_translation(eye)
                * Mat4::from_rotation_y(std::f32::consts::PI)
                * world_from_clip(Vec3::ZERO, 0.),
            eye,
            0.,
            [direction, [1.6, 1.6, 1.6, 0.]],
            &[],
        );
        read_rays(&device, &queue, &volume)
    };
    // Across the hall toward the angled light, then inside the enclosed passage.
    for (eye, shaft) in [
        (Vec3::new(325., 13., -1025.), true),
        (Vec3::new(265.45, 13., -983.11), false),
    ] {
        let ambient = sample(eye, false, 100);
        let lit = sample(eye, true, 100);
        let dense = sample(eye, true, 200);
        let slice = 32 * 32;
        let centre = slice - 16;
        println!(
            "Castle eye={eye:?} ambient={:?} lit={:?} density200={:?}",
            ambient[centre], lit[centre], dense[centre]
        );
        assert!(lit[centre][3] < CLEAR[3] && dense[centre][3] < lit[centre][3]);
        assert_eq!(ambient[centre][3], lit[centre][3]);
        assert_eq!(lit[centre][2] > ambient[centre][2], shaft);
        assert!(lit[centre][2] > lit[centre][0]);
    }
}
