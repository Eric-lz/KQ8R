//! Rasterize the static receivers and query the sun on the display device.
use crate::{gpu, scene::Scene, Result};
use futures_lite::future::block_on;
use wgpu::*;

// Matches Frame in sunlight.wesl. Eight camera/sun vectors, one
// light header and three vectors for each surface point light.
pub const MAX_LIGHTS: usize = 128;
// The last five vectors carry the previous clip transform and history controls.
pub const HISTORY: usize = 9 + 3 * MAX_LIGHTS;
pub type SunParams = [[f32; 4]; HISTORY + 5];
// Sorted rows for Connor, animated scenery and characters, then doors
// and chests. Static meshes use contiguous texels in the remaining rows.
// These dimensions also determine the pixel centres in model_point.
pub const MODEL_WIDTH: u32 = 2048;
pub const DOOR_START: u32 = 256;
pub const STATIC_START: u32 = 320;
pub const MODEL_ROWS: u32 = 512;

// A panel's four keyed corners address the grid appended to its row.
// Grid keys sort below normal indices (>=1) and above unused texels (0).
// Keep in sync with model_light in sunlight.wesl and object_light.wesl.
pub const DOOR_GRID_SIDE: usize = 17;
pub const DOOR_GRID_KEY: f32 = 0.5;
pub const DOOR_GRID_MARKER: f32 = -4.;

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
    let mut addresses = 0;
    for (p, sample) in row.iter().zip(&source.samples) {
        if (DOOR_START..STATIC_START).contains(&source.index) && sample[1][3] == DOOR_GRID_MARKER {
            if p[..3] == sample[0][..3] && p[3].abs() == sample[0][3] {
                valid += 1;
                addresses += 1;
            }
            continue;
        }
        if p[3].abs() == sample[0][3] && p.iter().all(|v| v.is_finite()) {
            valid += 1;
            for i in 0..3 {
                // Connor's packed entries keep diffuse light in the low half.
                mean[i] += if p[i] < 0. { positive_half(p[i].to_bits() as u16) } else { p[i] };
            }
        }
    }
    (valid, mean.map(|v| v / (valid - addresses).max(1) as f32))
}

// Compare the middle column of each upright door panel with lamps off.
// Report the two edges separately so frame shadows can be distinguished
// from a dark interior. Rows can run along either axis of a moving door.
fn panel_report(report: &mut String, source: &ModelRow, lit: &[[f32; 4]], off: &[[f32; 4]]) {
    let Some(first) = source.samples.iter().position(|s| s[0][3] == DOOR_GRID_KEY) else { return };
    let side = DOOR_GRID_SIDE;
    for (i, grid) in source.samples[first..].chunks_exact(side * side).enumerate() {
        let start = first + i * side * side;
        let (across, up) = if grid[side - 1][0][1] == grid[0][0][1] { (1, side) } else { (side, 1) };
        let reverse = grid[up * (side - 1)][0][1] < grid[0][0][1];
        let gains = [0, 1, 8, 15, 16].map(|y| {
            let y = if reverse { side - 1 - y } else { y };
            let k = start + across * (side / 2) + up * y;
            lit[k][0] - off[k][0]
        });
        report.push_str(&format!(" panel={i} normal={:.2?} bottom_to_top_red_gain={gains:.4?}", &grid[0][1][..3]));
    }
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
fn model_door_addresses_preserve_keys_without_biasing_brightness() {
    let address = [-24., 1., 0., 41.];
    let sample = [1., 2., 3., DOOR_GRID_KEY];
    let mut source = ModelRow {
        index: DOOR_START,
        samples: vec![[address, [0., 0., 0., DOOR_GRID_MARKER]], [sample, [0.; 4]]],
    };
    assert_eq!(model_mean(&[address, sample], &source), (2, [1., 2., 3.]));
    assert_eq!(model_mean(&[[0.; 4], sample], &source).0, 1);
    // The same seed on Connor is an ordinary highlight sample.
    source.index = 0;
    let value = [1., 2., 3., 41.];
    assert_eq!(model_mean(&[value, sample], &source), (2, [1., 2., 3.]));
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
#[cfg(test)]
fn check_bounce_history(
    mut frame: SunParams,
    read: &impl Fn(&SunParams) -> Result<Vec<[u16; 4]>>,
) -> Result<()> {
    // A vertical receiver sees a constant half sky. Measure grain on an
    // interior patch, away from silhouettes, textures and direct lights.
    frame[6] = [0.04, 0.04, 0.04, 0.];
    frame[7] = [0.; 4];
    frame[8] = [0.; 4];
    let patch = |p: &SunParams| -> Result<Vec<f32>> {
        let pixels = read(p)?;
        Ok((300..420).flat_map(|y| (420..540).map(move |x| y*WIDTH as usize+x))
            .map(|i| positive_half(pixels[i][0])).collect())
    };
    let rms = |a: &[f32], b: &[f32]| (a.iter().zip(b)
        .map(|(a,b)| (a-b).powi(2)).sum::<f32>() / a.len() as f32).sqrt();
    let noise = |a: &[f32]| rms(a, &vec![a.iter().sum::<f32>() / a.len() as f32; a.len()]);
    for mode in [1., 2.] {
        frame[5][3] = mode;
        frame[HISTORY+4] = [0.; 4];
        let raw = patch(&frame)?;
        let mut samples = Vec::new();
        for i in 0..5 {
            frame[HISTORY+4] = [(i%4) as f32, i.min(3) as f32, 0., 1.];
            samples.push(patch(&frame)?);
        }
        let settled = &samples[3];
        let drift = rms(settled, &samples[4]);
        println!("bounce mode={mode} noise raw={:.6} spatial={:.6} settled={:.6} drift={drift:.6}",
            noise(&raw), noise(&samples[0]), noise(settled));
        assert!(noise(settled) < 0.8*noise(&samples[0]));
        assert!(drift < 0.00025);

        // A green lamp changes the direct illumination without contributing
        // to the red noise measurement. Test a fresh frame with no history.
        let mut lamp = frame;
        lamp[8][0] = 1.;
        lamp[9] = [0.,0.,4.5,5.];
        lamp[10] = [0.,0.04,0.,5.];
        lamp[11] = [10.,1.,0.,0.];
        lamp[HISTORY+4] = [0.,0.,0.,1.];
        let dim = patch(&lamp)?;
        lamp[10][1] = 1.;
        assert_eq!(patch(&lamp)?, samples[0], "bright lamp changes bounce filter");
        println!("dim lamp mode={mode} spatial noise={:.6}", noise(&dim));
        assert!(noise(&dim) < 0.8*noise(&samples[0]));
        let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
        assert!((mean(&dim)-mean(&samples[0])).abs() < 0.0001);
    }
    // Force a large, repeatable difference between phases. It should
    // settle after a second cycle yet drop immediately on a real change.
    let mut last = Vec::new();
    for i in 0..9 {
        let sky = if i%2 == 0 { 0.12 } else { 0.04 };
        frame[6] = [sky,sky,sky,0.];
        frame[HISTORY+4] = [(i%4) as f32,i.min(4) as f32,0.,1.];
        let now = patch(&frame)?;
        if i == 8 { assert!(rms(&now, &last) < 0.0001); }
        last = now;
    }
    frame[6] = [0.; 4];
    frame[HISTORY+4] = [1.,4.,0.,1.];
    assert!(patch(&frame)?.iter().all(|&v| v == 0.), "stale repeated phase");
    frame[6] = [0.04,0.04,0.04,0.];
    // Simulate a one-pixel pan. Compare the actual blend with the
    // corresponding previous pixel, then force a depth mismatch and a cut.
    frame[HISTORY..HISTORY+4].copy_from_slice(&[
        [1.,0.,0.,0.], [0.,1.,0.,0.], [0.,0.,1.,0.], [2./WIDTH as f32,0.,0.,1.],
    ]);
    frame[HISTORY+4] = [0.,0.,0.,1.];
    let first = patch(&frame)?;
    frame[HISTORY+4] = [1.,0.,0.,1.];
    let fresh = patch(&frame)?;
    frame[HISTORY+4] = [1.,1.,1.,1.];
    let pan = patch(&frame)?;
    let mut reused = 0;
    for i in 0..pan.len()-1 {
        if i%120 == 119 || pan[i] == fresh[i] { continue; }
        assert!((pan[i]-0.8*fresh[i]-0.2*first[i+1]).abs() < 0.00005);
        reused += 1;
    }
    println!("pan reused={reused}/14280");
    assert!(reused > 10000);
    frame[HISTORY+3][2] = 0.05;
    assert_eq!(patch(&frame)?, fresh, "different depth");
    frame[HISTORY+3] = [0.25,0.,0.,1.];
    assert_eq!(patch(&frame)?, fresh, "fast pan");
    frame[HISTORY+4] = [1.,1.,0.,1.];
    frame[6] = [0.; 4];
    frame[7] = [1.,0.,0.,0.];
    assert!(patch(&frame)?.iter().all(|&v| v == 1.), "light switch");
    frame[7] = [0.; 4];
    assert!(patch(&frame)?.iter().all(|&v| v == 0.), "indirect blackout");
    Ok(())
}

#[test]
#[ignore = "requires Vulkan ray queries"]
fn prop_shadows_without_window() -> Result<()> {
    let api = Backends::VULKAN;
    let instance = Instance::new(InstanceDescriptor {
        backends: api,
        ..InstanceDescriptor::new_without_display_handle()
    });
    let mut rays = Features::EXPERIMENTAL_RAY_QUERY;
    if std::env::var_os("KQ8_PT_PROFILE").is_some_and(|p| p == "indirect") {
        rays |= Features::TIMESTAMP_QUERY;
    }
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
    let mut pass = Sunlight::new(&device, Scene::from_triangles(&device, &queue, &floor), 3, true, false)?;
    let texture = |format| device.create_texture(&TextureDescriptor {
        label: None, size: SIZE, mip_level_count: 1, sample_count: 1,
        dimension: TextureDimension::D2, format, view_formats: &[],
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC | TextureUsages::TEXTURE_BINDING
            | if format == TextureFormat::Rgba16Float { TextureUsages::STORAGE_BINDING } else { TextureUsages::empty() },
    });
    let target = texture(TextureFormat::Rgba16Float);
    let geometry = texture(TextureFormat::Rgba32Float).create_view(&Default::default());
    let mut params = [[0.;4]; HISTORY + 5];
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
    // Check the packed highlights with both direct sources at the
    // normal, a glancing camera and a blocker beyond the receiver.
    let model = device.create_texture(&TextureDescriptor {
        label: None, size: Extent3d { width: MODEL_WIDTH, height: MODEL_ROWS, depth_or_array_layers: 1 },
        mip_level_count: 1, sample_count: 1, dimension: TextureDimension::D2,
        format: TextureFormat::Rgba32Float, view_formats: &[],
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
    });
    let gear = |x: f32, props: &[[f32;3]]| -> Result<[f32;3]> {
        let mut frame = params;
        frame[4][0] = x;
        pass.casters.lock().unwrap().update(&device, &queue, [&[], &[], &[], props, &[]]);
        let rows = [ModelRow { index: 0, samples: vec![
            [[0.,0.,0.5,7.], [0.,0.,1.,-1.]],
            [[0.,0.,0.5,6.], [0.,0.,1.,0.]],
            [[0.,0.,0.5,5.], [0.,0.,1.,-1.5]],
        ] }];
        let buffer = pass.submit(&device,&queue,&target,&geometry,&frame,0,Some((&model,&rows))).2.unwrap();
        let data = gpu::read::<[f32;4]>(&device,buffer)?;
        assert_eq!(data[0][3], 7.);
        assert_eq!(data[1][3], 6.);
        assert_eq!(data[2][3], 5.);
        let plate = ((-data[2][2]).to_bits() >> 16) - 4096;
        assert_eq!(plate / 512, if props.is_empty() { 17 } else { 0 });
        assert_eq!(plate % 512, 0);
        assert_eq!(positive_half(data[2][0].to_bits() as u16), data[1][0]);
        Ok([0,1,2].map(|i| {
            let packed = data[0][i];
            let diffuse = if packed < 0. { positive_half(packed.to_bits() as u16) } else { packed };
            assert!((diffuse - data[1][i]).abs() < 0.001);
            if packed < 0. { positive_half(((-packed).to_bits() >> 16) as u16) - 1. } else { 0. }
        }))
    };
    let front = gear(0., &[])?;
    let grazing = gear(10., &[])?;
    let dark = gear(0., &blocker)?;
    println!("gear [sun, lamp, unused] front={front:?} grazing={grazing:?} blocked={dark:?}");
    assert_eq!([front[2], grazing[2]], [0.,0.]);
    for i in 0..2 {
        assert!((front[i] - 1.6).abs() < 0.002);
        assert!((0.30..0.40).contains(&grazing[i]));
    }
    assert_eq!(dark, [0.;3]);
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
    if pass.supports_filter() {
        // Compare what the player receives with and without frame 62
        // diagnostics. This adapter request deliberately omits timestamps.
        let draw = |pass: &Sunlight| -> Result<Vec<[u16;4]>> {
            let (report, median) = pass.draw(&device, &queue, &target, &geometry, &params,
                62, false, [&[], &[], &[], &blocker, &[]], &model, &[], None)?.unwrap();
            assert_eq!(median, None);
            assert_eq!(report.contains("lamp_pixels="), pass.compare_lighting);
            assert_eq!(report.contains("comparisons=off"), !pass.compare_lighting);
            let mut encoder = device.create_command_encoder(&Default::default());
            let copy = copy_surface(&device, &mut encoder, &target);
            queue.submit([encoder.finish()]);
            gpu::read(&device, copy)
        };
        let saved = pass.compare_lighting;
        pass.compare_lighting = false;
        let interactive = draw(&pass)?;
        pass.compare_lighting = true;
        let measured = draw(&pass)?;
        assert!(interactive == measured, "comparison renders changed displayed lighting");
        pass.compare_lighting = saved;
        let edge = [[0.,-2.,1.5],[0.,2.,1.5],[-2.,0.,1.5]];
        pass.casters.lock().unwrap().update(&device,&queue,[&[],&[],&[],&edge,&[]]);
        let read = |p: &SunParams| -> Result<Vec<[u16;4]>> {
            let buffer = pass.submit(&device,&queue,&target,&geometry,p,0,None).0.unwrap();
            gpu::read(&device,buffer)
        };
        let direct = read(&params)?;
        // Correct for incidence on the floor before counting lamp levels.
        let centre = ((HEIGHT/2)*WIDTH + WIDTH/2) as usize;
        let lamp_levels = (0..180).map(|i| {
            let x = (i as f32 - 89.5) / (WIDTH as f32 * 0.5);
            let gain = (1. + (x/3.995).powi(2)).sqrt();
            (positive_half(direct[centre-90+i][1])*gain*100.).round() as i32
        }).collect::<std::collections::BTreeSet<_>>();
        println!("lamp levels at 1% precision={}",lamp_levels.len());
        assert!(lamp_levels.len() > 35);
        // A distant edge spans 120 pixels on this receiver. The visible
        // area of a unit disk cut by a straight line has a closed form.
        let distant = [[0.,-5.,5.5],[0.,5.,5.5],[-5.,0.,5.5]];
        pass.casters.lock().unwrap().update(&device,&queue,[&[],&[],&[],&distant,&[]]);
        let wide = read(&params)?;
        let mid = ((HEIGHT/2)*WIDTH + WIDTH/2) as usize;
        let mut reference = params;
        reference[5][3] = 0.; // direct-only comparison uses the fixed disk
        let fixed = read(&reference)?;
        let mut fixed_error = 0.;
        let mut levels = std::collections::BTreeSet::new();
        let mut error = 0.;
        for i in 0..120 {
            let x = (i as f32 + 0.5)/60. - 1.;
            let expected = 0.5 + (x.asin() + x*(1.-x*x).sqrt())/std::f32::consts::PI;
            let sample = wide[mid-60+i][0];
            fixed_error += (positive_half(fixed[mid-60+i][0])-expected).abs();
            levels.insert(sample);
            error += (positive_half(sample)-expected).abs();
        }
        println!("wide sun levels={} mean error fixed={:.4} smooth={:.4}",
                 levels.len(),fixed_error/120.,error/120.);
        assert!(error < fixed_error);
        assert!(levels.len() > 55 && error/120. < 0.04);
        assert_eq!(wide[mid-90][0],0);
        assert_eq!(positive_half(wide[mid+90][0]),1.);
        let edge = [[0.,-2.,1.5],[0.,2.,1.5],[-2.,0.,1.5]];
        pass.casters.lock().unwrap().update(&device,&queue,[&[],&[],&[],&edge,&[]]);
        params[5][3] = 2.;
        assert_eq!(read(&params)?,direct, "direct lights and signed depth must be unchanged");
        params[6] = [0.15,0.2,0.3,1.];
        let filtered = read(&params)?;
        params[5][3] = 1.;
        let raw = read(&params)?;
        assert!(filtered.iter().zip(&raw).all(|(a,b)| a[3] == b[3]));
        assert!(filtered.iter().zip(&raw).any(|(a,b)| a[..3] != b[..3]));
        assert_eq!(read(&params)?,raw, "switching back restores the reference");
        pass.casters.lock().unwrap().update(&device,&queue,[&[],&[],&[],&[],&[]]);
        check_bounce_history(params, &read)?;
        // Same triangle with a water tag. Aim the reflection up into a
        // blue sky, then put a moving blocker directly in the reflected ray.
        let water = floor.map(|[p, _]| [p, [0.5, 0.5, 0.5, -1.]]);
        // An equal-depth dry triangle must not replace the first material.
        let overlap = [water, floor].concat();
        let wet = Sunlight::new(&device, Scene::from_triangles(&device, &queue, &overlap), 6, true, true)?;
        params[8][0] = 0.;
        params[7] = [0.; 4];
        params[6] = [0., 0., 0.25, 0.];
        let blue = |y: f32, mode: f32, eye_mode: f32, props: &[[f32; 3]]| -> Result<f32> {
            let mut frame = params;
            frame[4][1] = y;
            frame[4][3] = eye_mode;
            frame[5][3] = mode;
            wet.casters.lock().unwrap().update(&device, &queue, [&[], &[], &[], props, &[]]);
            let buffer = wet.submit(&device, &queue, &target, &geometry, &frame, 0, None).0.unwrap();
            let pixel = gpu::read::<[u16;4]>(&device, buffer)?[((HEIGHT/2)*WIDTH + WIDTH/2) as usize];
            assert_eq!(pixel[3], raw[((HEIGHT/2)*WIDTH + WIDTH/2) as usize][3]);
            Ok(positive_half(pixel[2]))
        };
        let across = blocker.map(|[x,y,z]| [x,y+10.,z]);
        let steep = blue(-0.1, 2., 1., &[])?;
        let shallow = blue(-15., 2., 1., &[])?;
        let blocked = blue(-15., 2., 1., &across)?;
        println!("water blue steep={steep} shallow={shallow} blocked={blocked}");
        assert!(shallow > steep + 0.3 && shallow > blocked + 0.3);
        assert!(blue(-15., 2., 3., &[])? < shallow - 0.3);
        assert!(blue(-15., 1., 1., &[])? > 0.5);
        assert_eq!(blue(-15., 0., 1., &[])?, 0.25);
    } else if let Some(indirect) = &pass.indirect {
        // This scene has no indirect light. Filtering must leave the two
        // sources and their soft shadow edges untouched.
        let report = pass.profile_indirect(&device, &queue, &target, &geometry, indirect, &params)?;
        println!("{report}");
        assert_eq!(report.matches("rmse=0.000000").count(), 12);
    }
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

#[path = "indirect_study.rs"]
mod indirect_study;

pub struct Sunlight {
    indirect: Option<TextureView>,
    filter: Option<LiveFilter>,
    casters: std::sync::Mutex<Casters>,
    model_pipeline: RenderPipeline,
    model_bindings: BindGroup,
    model_points: Buffer,
    prepass: Option<(RenderPipeline, BindGroup)>,
    pipeline: RenderPipeline,
    bindings: BindGroup,
    frame: Buffer,
    depth: TextureView,
    count: u32,
    timestamps: Option<QuerySet>,
    compare_lighting: bool,
    pending_time: std::sync::Mutex<Option<PendingTime>>,
    profile_pending: std::sync::atomic::AtomicBool,
}

struct PendingTime {
    buffer: Buffer,
    ready: std::sync::mpsc::Receiver<std::result::Result<(), BufferAsyncError>>,
}

struct LiveFilter {
    history: Buffer,
    raw: TextureView,
    shadows: ComputePipeline,
    pipeline: ComputePipeline,
}

impl Sunlight {
    /// Bind the live scene for secondary passes without duplicating its geometry.
    pub fn with_shadow_tree<R>(&self, bind: impl FnOnce(&Tlas) -> R) -> R {
        bind(&self.casters.lock().unwrap().tree)
    }

    pub fn shadow_revision(&self) -> u64 {
        self.casters.lock().unwrap().updates
    }

    pub fn supports_filter(&self) -> bool {
        self.filter.is_some()
    }

    pub fn new(device: &Device, scene: Scene, count: u32, bounce: bool, bounded: bool) -> Result<Self> {
        let mode = std::env::var_os("KQ8_PT_PROFILE");
        // Interactive play only needs the timestamp pairs for the HUD.
        // Keep image comparisons for bounded tests and explicit studies.
        let compare_lighting = match mode.as_deref().and_then(|v| v.to_str()) {
            Some("timing") => false,
            Some("1" | "indirect" | "chandelier" | "compare") => true,
            _ => bounded,
        };
        let profile = mode.as_deref() == Some("1".as_ref());
        let study = mode.as_deref() == Some("indirect".as_ref());
        let live = bounce && !study && !profile && mode.as_deref() != Some("chandelier".as_ref());
        let intermediate = |label| {
            device.create_texture(&TextureDescriptor {
                label: Some(label), size: SIZE, mip_level_count: 1,
                sample_count: 1, dimension: TextureDimension::D2, format: TextureFormat::Rgba16Float,
                usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            }).create_view(&Default::default())
        };
        let filter = if live {
            let source = concat!("const RADIUS: i32 = 2;\n", include_str!("indirect_study.wesl"));
            Some(LiveFilter {
                // Four independent 16-byte samples per pixel. No recursive feedback.
                history: gpu::buffer(device, u64::from(WIDTH * HEIGHT) * 4 * 16, BufferUsages::STORAGE),
                shadows: gpu::compile_entry(device, source, "shadows")?,
                raw: intermediate("unfiltered lighting"),
                pipeline: gpu::compile_entry(device, source, "live")?,
            })
        } else { None };
        let indirect = (study || live).then(|| intermediate("indirect light and fill"));
        let scope = device.push_error_scope(ErrorFilter::Validation);
        let module = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("Daventry sunlight"),
            source: ShaderSource::Wgsl(include_str!("sunlight.wesl").into()),
        });
        let mut targets = vec![Some(TextureFormat::Rgba16Float.into()), Some(TextureFormat::Rgba32Float.into())];
        if indirect.is_some() { targets.push(Some(TextureFormat::Rgba16Float.into())); }
        let descriptor = RenderPipelineDescriptor {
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
                entry_point: Some(if indirect.is_some() { "split_surface" } else { "illuminate" }),
                compilation_options: PipelineCompilationOptions {
                    constants: if study { &[("INDIRECT_STUDY", 1.)] }
                        else if profile { &[("PROFILE", 1.)] }
                        else if live { &[("SMOOTH_SHADOWS", 1.)] } else { &[] },
                    ..Default::default()
                },
                targets: &targets,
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
        };
        let prepass = live.then(|| device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("visible receiver depth"),
            fragment: None,
            ..descriptor.clone()
        }));
        let mut lighting = descriptor;
        let reverse = [("REVERSE_VERTEX_COUNT", f64::from(count))];
        if live {
            // Equal depth accepts ties. Draw in reverse triangle order so
            // the first triangle still wins, as with the old strict Greater.
            lighting.vertex.compilation_options.constants = &reverse;
            let depth = lighting.depth_stencil.as_mut().unwrap();
            depth.depth_compare = Some(CompareFunction::Equal);
            depth.depth_write_enabled = Some(false);
        }
        let pipeline = device.create_render_pipeline(&lighting);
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
        let prepass = prepass.map(|pipeline| {
            let bindings = device.create_bind_group(&BindGroupDescriptor {
                label: Some("receiver depth"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    BindGroupEntry { binding: 1, resource: scene.vertices.as_entire_binding() },
                    BindGroupEntry { binding: 2, resource: frame.as_entire_binding() },
                ],
            });
            (pipeline, bindings)
        });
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
            prepass,
            pipeline,
            bindings,
            frame,
            depth,
            count,
            compare_lighting,
            pending_time: Default::default(),
            profile_pending: std::sync::atomic::AtomicBool::new(profile || study),
            indirect,
            filter,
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
        fixture: Option<&[(i32, std::ops::Range<usize>)]>,
    ) -> Result<Option<(String, Option<f64>)>> {
        self.casters.lock().unwrap().update(device, queue, poses);
        // Warm up for 30 frames and sample 32 consecutive passes per mode.
        let measure = frame_number == 62 && self.compare_lighting;
        if !measure {
            let (_, timing, _) = self.submit(device, queue, target, geometry, params,
                frame_number, Some((model_target, model)));
            if self.compare_lighting { return Ok(None); }
            return self.interactive_timing(queue, frame_number, timing);
        }
        // On the measurement frame only, render the identical view without
        // local lights first. Submit the real view last for display.
        // Measurement replays may read older slots but must never overwrite
        // the current phase before the displayed draw checks for repeats.
        let mut comparison = *params;
        if comparison[HISTORY+4][3] == 1. { comparison[HISTORY+4][3] = 2.; }
        let mut comparisons = poses.map(|_| None);
        for (i, points) in poses.iter().enumerate() {
            if points.is_empty() {
                continue;
            }
            let mut off = comparison;
            off[4][3] = -f32::from(comparison_mask(i));
            comparisons[i] = self
                .submit(device, queue, target, geometry, &off, 0, None)
                .0;
        }
        let (reference, model_reference) = if params[8][0] > 0. {
            let mut off = comparison;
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
        let pub_sample = if near_pub {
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
                if source.index == 0 {
                    // Plate entries also carry visibility when the highlight is zero.
                    let packed = data[range.clone()].iter().filter(|p| p[0] < 0.).count();
                    report.push_str(&format!(" connor_packed_samples={packed}"));
                }
                report.push_str(&format!(
                    " row={} model_valid={valid}/{} model_rgb={rgb:.5?}",
                    source.index,
                    source.samples.len()
                ));
                if let Some(off) = &off {
                    if (DOOR_START..STATIC_START).contains(&source.index) {
                        panel_report(&mut report, source, &data[range.clone()], &off[range.clone()]);
                    }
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
        let times = timing.map(|buf| gpu::read::<[u64; 2]>(device, buf)).transpose()?;
        let median = Self::report_timing(queue, times.as_deref(), &mut report);
        if let Some(parts) = fixture.filter(|_| near_pub && self.timestamps.is_some()) {
            let result = self.profile_fixture(device, queue, target, geometry, params, poses, parts);
            // Restore all shadow geometry and the displayed lighting even on readback failure.
            self.casters.lock().unwrap().update(device, queue, poses);
            self.submit(device, queue, target, geometry, params, 1, None);
            report.push_str(&result?);
        }
        if self.profile_pending.swap(false, std::sync::atomic::Ordering::Relaxed) {
            if self.timestamps.is_some() {
                let result = if let Some(indirect) = &self.indirect {
                    self.profile_indirect(device, queue, target, geometry, indirect, params)
                } else {
                    self.profile(device, queue, target, geometry, params, model_target, model)
                };
                // Never present a comparison, including after readback errors.
                self.submit(device, queue, target, geometry, params, 1, None);
                report.push_str(&result?);
            } else {
                report.push_str(" profile skipped: GPU timestamps unavailable");
            }
        }
        Ok(Some((report, median)))
    }

    // Queue submissions drive mapping callbacks. Never wait for a GPU
    // fence in play. A new sampling cycle invalidates the old result.
    fn interactive_timing(
        &self, queue: &Queue, frame: u64, timing: Option<Buffer>,
    ) -> Result<Option<(String, Option<f64>)>> {
        use std::sync::mpsc::{sync_channel, TryRecvError};
        let mut pending = self.pending_time.lock().unwrap();
        if frame == 1 { *pending = None; }
        if frame == 62 {
            let Some(buffer) = timing else {
                return Ok(Some(("comparisons=off GPU timestamps unavailable".into(), None)));
            };
            let (tx, ready) = sync_channel(1);
            buffer.slice(..).map_async(MapMode::Read, move |result| {
                let _ = tx.send(result);
            });
            *pending = Some(PendingTime { buffer, ready });
            return Ok(None);
        }
        let Some(request) = pending.as_ref() else { return Ok(None) };
        let result = request.ready.try_recv();
        if matches!(result, Err(TryRecvError::Empty)) { return Ok(None); }
        let request = pending.take().unwrap();
        result??;
        let view = request.buffer.slice(..).get_mapped_range()?;
        let mut report = String::from("comparisons=off");
        let median = Self::report_timing(queue, Some(bytemuck::cast_slice(&view)), &mut report);
        Ok(Some((report, median)))
    }

    fn report_timing(queue: &Queue, times: Option<&[[u64; 2]]>, report: &mut String) -> Option<f64> {
        let mut median = None;
        if let Some(times) = times {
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
        median
    }

    // Change only the shadow triangles of the named pub fixture. For
    // each version subtract the matching lamps-off view to isolate the
    // fixture's contribution, including any reflected light.
    fn profile_fixture(
        &self, device: &Device, queue: &Queue, target: &Texture, geometry: &TextureView,
        params: &SunParams, poses: [&[[f32; 3]]; 5], parts: &[(i32, std::ops::Range<usize>)],
    ) -> Result<String> {
        let mut off = *params;
        let mut lights = 0;
        for node in off[9..].chunks_exact_mut(3).take(params[8][0] as usize) {
            if node[2][2] > 0. {
                node[1][..3].fill(0.);
                lights += 1;
            }
        }
        if lights != 3 || parts.is_empty() {
            return Ok(format!("\nPT fixture skipped lights={lights} parts={}", parts.len()));
        }
        let names = ["intact", "no_wood", "no_housings", "no_chains", "no_fixture"];
        let variants = names.map(|name| {
            let mut scripted = poses[4].to_vec();
            // append_pose records disjoint spans in draw order.
            for (material, span) in parts.iter().rev() {
                if name == "no_fixture" || matches!((name, *material),
                    ("no_wood", 0) | ("no_housings", 1) | ("no_chains", 2)) {
                    scripted.drain(span.clone());
                }
            }
            scripted
        });
        let mut report = format!("\nPT fixture lights={lights} eye={:?}", params[4]);
        let mut times: [Vec<f64>; 5] = Default::default();
        let mut gains = [0.; 5];
        let mut means = [0.; 5];
        let mut reached = [0usize; 5];
        for reverse in [false,true] {
            let order = |i: usize| if reverse { 4-i } else { i };
            let mut timing = None;
            for group in 0..5 {
                let id = order(group);
                let [door, connor, characters, props, _] = poses;
                self.casters.lock().unwrap().update(device, queue,
                    [door, connor, characters, props, &variants[id]]);
                let draw = |p: &SunParams, n| self.submit(device, queue, target, geometry, p, n, None);
                if !reverse {
                    let on = gpu::read::<[u16;4]>(device, draw(params,0).0.unwrap())?;
                    let dark = gpu::read::<[u16;4]>(device, draw(&off,0).0.unwrap())?;
                    let mut count = 0;
                    for (a,b) in on.iter().zip(dark) {
                        if a[3] == 0 { continue; }
                        let luma = |p: &[u16;4]| [0.2126,0.7152,0.0722].into_iter().enumerate()
                            .map(|(c,w)| w*f64::from(positive_half(p[c]))).sum::<f64>();
                        let value = luma(a);
                        let gain = value - luma(&b);
                        means[id] += value;
                        gains[id] += gain;
                        reached[id] += usize::from(gain > 0.001);
                        count += 1;
                    }
                    if count == 0 { return Err("empty chandelier view".into()); }
                    means[id] /= count as f64;
                    gains[id] /= count as f64;
                }
                // Warm up after each geometry change. Six timed draws per
                // group, then two padding draws to resolve the 32 pairs.
                draw(params,1);
                for j in 0..if group == 4 { 8 } else { 6 } {
                    timing = draw(params,31+(group*6+j) as u64).1;
                }
            }
            let ticks = gpu::read::<[u64;2]>(device, timing.ok_or("missing fixture timestamps")?)?;
            for (i,[a,b]) in ticks.into_iter().take(30).enumerate() {
                if b <= a { return Err("invalid fixture timestamps".into()); }
                times[order(i/6)].push((b-a) as f64 * queue.get_timestamp_period() as f64 / 1e6);
            }
        }
        for (i, mut values) in times.into_iter().enumerate() {
            values.sort_by(f64::total_cmp);
            report.push_str(&format!("\nPT fixture {} removed={} mean={:.6} lamp_gain={:.6} reached={} median_ms={:.3} n=12",
                names[i], (poses[4].len()-variants[i].len())/3, means[i], gains[i], reached[i], (values[5]+values[6])*0.5));
        }
        Ok(report)
    }

    // Reuse the live scene and the existing 32 timestamp pairs. Each
    // block contains four rounds of eight modes with rotated starting
    // points. No animation, camera or light updates between measurements.
    fn profile(
        &self, device: &Device, queue: &Queue, target: &Texture, geometry: &TextureView,
        params: &SunParams, model_target: &Texture, model: &[ModelRow],
    ) -> Result<String> {
        let mut report = format!("\nPT profile eye={:?} lights={} depth={} model_samples={}",
            params[4], params[8][0], params[6][3], model.iter().map(|r| r.range().len()).sum::<usize>());
        let queries = self.timestamps.as_ref().unwrap();
        let mut encoder = device.create_command_encoder(&Default::default());
        for i in 0..32 {
            self.draw_model(device, queue, model_target, &mut encoder, model, false,
                Some(RenderPassTimestampWrites {
                    query_set: queries,
                    beginning_of_pass_write_index: Some(2*i),
                    end_of_pass_write_index: Some(2*i+1),
                }));
        }
        let resolve = gpu::buffer(device, 512, BufferUsages::QUERY_RESOLVE | BufferUsages::COPY_SRC);
        let staging = gpu::buffer(device, 512, BufferUsages::MAP_READ | BufferUsages::COPY_DST);
        encoder.resolve_query_set(queries, 0..64, &resolve, 0);
        encoder.copy_buffer_to_buffer(&resolve, 0, &staging, 0, 512);
        queue.submit([encoder.finish()]);
        let read = |buf| -> Result<Vec<f64>> {
            gpu::read::<[u64; 2]>(device, buf)?.into_iter().map(|[a,b]| {
                if b <= a { return Err("invalid profile timestamps".into()); }
                Ok((b-a) as f64 * queue.get_timestamp_period() as f64 / 1e6)
            }).collect()
        };
        let mut models = read(staging)?;
        models.sort_by(f64::total_cmp);
        report.push_str(&format!("\nPT profile models n=32 median_ms={:.3}", (models[15]+models[16])*0.5));

        // Indices match the profile switches in sunlight.wesl.
        let names = ["full", "hard_lamps", "no_lamps", "no_indirect_lamps",
                     "no_primary_lamps", "no_bounce", "four_paths", "hard_sun"];
        let mut samples: [Vec<f64>; 8] = Default::default();
        for block in 0..4 {
            let mut timing = None;
            let mode = |i: usize| (i + i/8 + 4*block) % 8;
            for i in 0..32 {
                let mut frame = *params;
                let id = mode(i);
                if id == 2 { frame[8][0] = 0.; }
                if id != 0 { frame[8][1] = -(id as f32); }
                timing = self.submit(device, queue, target, geometry, &frame, 31+i as u64, None).1;
            }
            for (i, ms) in read(timing.ok_or("missing profile timestamps")?)?.into_iter().enumerate() {
                samples[mode(i)].push(ms);
            }
        }
        // Alternate the old and new lamp pattern in pairs on the same
        // frame. Read back the two complete surface images outside timing.
        let mut old = *params;
        old[8][1] = -8.;
        let original = |i: usize| matches!(i % 4, 0 | 3);
        let mut timing = None;
        for i in 0..32 {
            let frame = if original(i) { &old } else { params };
            timing = self.submit(device, queue, target, geometry, frame, 31+i as u64, None).1;
        }
        let mut pair: [Vec<f64>; 2] = Default::default();
        for (i, ms) in read(timing.ok_or("missing lamp timestamps")?)?.into_iter().enumerate() {
            pair[usize::from(original(i))].push(ms);
        }
        let [compact, reference] = pair.map(|mut v| {
            v.sort_by(f64::total_cmp);
            (v[7]+v[8])*0.5
        });
        let image = |frame| {
            let buffer = self.submit(device, queue, target, geometry, frame, 0, None).0.unwrap();
            gpu::read::<[u16;4]>(device, buffer)
        };
        let before = image(&old)?;
        let after = image(params)?;
        let mut errors = Vec::new();
        let mut total = [0_f64; 2];
        for (a,b) in before.iter().zip(&after) {
            if a[3] == 0 { continue; }
            let mut peak = 0_f32;
            for c in 0..3 {
                let (x,y) = (positive_half(a[c]), positive_half(b[c]));
                total[0] += f64::from(x);
                total[1] += f64::from(y);
                peak = peak.max((x-y).abs());
            }
            errors.push(peak);
        }
        errors.sort_by(f32::total_cmp);
        let n = errors.len();
        if n > 0 {
            report.push_str(&format!("\nPT lamp comparison n=16 old_ms={reference:.3} compact_ms={compact:.3} pixels={n} mean_max_rgb_delta={:.6} p95={:.6} p99={:.6} max={:.6} rgb_sum_ratio={:.5}",
                errors.iter().map(|&v| f64::from(v)).sum::<f64>()/n as f64,
                errors[n*95/100], errors[n*99/100], errors[n-1], total[1]/total[0].max(1e-12)));
        }
        for (name, mut values) in names.into_iter().zip(samples) {
            values.sort_by(f64::total_cmp);
            report.push_str(&format!("\nPT profile {name} n=16 median_ms={:.3} middle_half_ms={:.3}..{:.3}",
                (values[7]+values[8])*0.5, values[4], values[11]));
        }
        Ok(report)
    }

    fn draw_model(
        &self,
        device: &Device,
        queue: &Queue,
        target: &Texture,
        encoder: &mut CommandEncoder,
        rows: &[ModelRow],
        measure: bool,
        timestamp_writes: Option<RenderPassTimestampWrites<'_>>,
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
        // The pub diagnostic uses the colour channels for statistics.
        let filter = self.filter.as_ref().filter(|_| params[5][3] > 0. && params[4][3] != 0.);
        let mut timestamp_writes = self
            .timestamps
            .as_ref()
            .filter(|_| (31..=62).contains(&frame_number))
            .map(|query_set| {
                let first = (frame_number as u32 - 31) * 2;
                RenderPassTimestampWrites {
                    query_set,
                    beginning_of_pass_write_index: Some(first),
                    end_of_pass_write_index: filter.is_none().then_some(first + 1),
                }
            });
        let filter_timestamps = timestamp_writes.as_ref().map(|t| ComputePassTimestampWrites {
            query_set: t.query_set,
            beginning_of_pass_write_index: None,
            end_of_pass_write_index: t.beginning_of_pass_write_index.map(|index| index + 1),
        });
        queue.write_buffer(&self.frame, 0, bytemuck::cast_slice(params));
        let mut encoder = device.create_command_encoder(&Default::default());
        // Frame zero is an explicit diagnostic draw, including lab tests.
        let capture = frame_number == 0 || (frame_number == 62 && self.compare_lighting);
        let model_sample = model.and_then(|(texture, points)| {
            self.draw_model(
                device,
                queue,
                texture,
                &mut encoder,
                points,
                capture,
                None,
            )
        });
        {
            // Resolve visibility before tracing any shadows or indirect rays.
            // Start the GPU timer here so it includes both draws.
            let load = if let Some((pipeline, bindings)) = &self.prepass {
                let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                    label: Some("visible receiver depth"),
                    timestamp_writes: timestamp_writes.as_mut().map(|t| RenderPassTimestampWrites {
                        query_set: t.query_set,
                        beginning_of_pass_write_index: t.beginning_of_pass_write_index.take(),
                        end_of_pass_write_index: None,
                    }),
                    color_attachments: &[],
                    depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                        view: &self.depth,
                        depth_ops: Some(Operations {
                            load: LoadOp::Clear(0.),
                            store: StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                });
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, bindings, &[]);
                pass.draw(0..self.count, 0..1);
                LoadOp::Load
            } else {
                LoadOp::Clear(0.)
            };
            let view = target.create_view(&Default::default());
            let attachments = [
                    Some(RenderPassColorAttachment {
                        view: filter.map_or(&view, |f| &f.raw),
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
                    self.indirect.as_ref().map(|view| RenderPassColorAttachment {
                        view, depth_slice: None, resolve_target: None,
                        ops: Operations { load: LoadOp::Clear(Color::TRANSPARENT), store: StoreOp::Store },
                    }),
                ];
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("trace sunlight"),
                timestamp_writes: timestamp_writes.filter(|t| {
                    t.beginning_of_pass_write_index.is_some() || t.end_of_pass_write_index.is_some()
                }),
                color_attachments: &attachments[..if self.indirect.is_some() { 3 } else { 2 }],
                depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                    view: &self.depth,
                    depth_ops: Some(Operations {
                        load,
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
        if let Some(filter) = filter {
            let pipeline = if params[5][3] == 2. { &filter.pipeline } else { &filter.shadows };
            let output = target.create_view(&Default::default());
            let bindings = device.create_bind_group(&BindGroupDescriptor {
                label: Some("live indirect lighting"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    BindGroupEntry { binding: 0, resource: BindingResource::TextureView(&filter.raw) },
                    BindGroupEntry { binding: 1, resource: BindingResource::TextureView(geometry) },
                    BindGroupEntry { binding: 2, resource: BindingResource::TextureView(self.indirect.as_ref().unwrap()) },
                    BindGroupEntry { binding: 4, resource: BindingResource::TextureView(&output) },
                    BindGroupEntry { binding: 5, resource: self.frame.as_entire_binding() },
                    BindGroupEntry { binding: 6, resource: filter.history.as_entire_binding() },
                ],
            });
            let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
                label: Some("filter surface light"), timestamp_writes: filter_timestamps,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &bindings, &[]);
            pass.dispatch_workgroups(WIDTH.div_ceil(8), HEIGHT.div_ceil(8), 1);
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
        let sample = capture.then(|| copy_surface(device, &mut encoder, target));
        queue.submit([encoder.finish()]);
        (sample, timing, model_sample)
    }
}

fn copy_surface(device: &Device, encoder: &mut CommandEncoder, target: &Texture) -> Buffer {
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
