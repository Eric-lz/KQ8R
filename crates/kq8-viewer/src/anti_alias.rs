//! Apply the Graphics page's exclusive anti-aliasing choice to each 3D camera.
//!
//! Bevy 0.20's `SmaaPlugin` binds the sRGB `ViewTarget` directly into
//! `perform_edge_detection`, so hardware sRGB->linear decoding crushes luma
//! deltas in dim KQ8 worlds (like Daventry) below `SMAA_THRESHOLD`. In Enhanced
//! mode, `install` patches Bevy's embedded `smaa.wesl` before `RenderStartup`
//! loads it so only `luma_edge_detection_fragment_main` converts sampled linear
//! RGB back to sRGB/gamma before computing luma, keeping
//! `neighborhood_blending_fragment_main` in linear light.
use std::path::{Path, PathBuf};

use bevy::anti_alias::{
    fxaa::Fxaa,
    smaa::{Smaa, SmaaPreset},
};
use bevy::asset::io::embedded::EmbeddedAssetRegistry;
use bevy::prelude::*;
use bevy::render::view::Msaa;
use kq8_core::kq8r_settings::AntiAliasing;

use crate::menu_view::MenuView;

const SMAA_EMBEDDED_PATH: &str = "bevy_anti_alias/smaa/smaa.wesl";

const SMAA_LUMA_OLD: &str = r#"@if(SMAA_EDGE_DETECTION)

/// Luma Edge Detection
///
/// IMPORTANT NOTICE: luma edge detection requires gamma-corrected colors, and
/// thus 'color_texture' should be a non-sRGB texture.
@fragment
fn luma_edge_detection_fragment_main(in: EdgeDetectionVaryings) -> @location(0) vec4<f32> {
    // Calculate the threshold:
    // TODO: Predication.
    let threshold = vec2(SMAA_THRESHOLD);

    // Calculate luma:
    let weights = vec3(0.2126, 0.7152, 0.0722);
    let L = dot(textureSample(color_texture, color_sampler, in.tex_coord).rgb, weights);

    let Lleft = dot(textureSample(color_texture, color_sampler, in.offset_0.xy).rgb, weights);
    let Ltop  = dot(textureSample(color_texture, color_sampler, in.offset_0.zw).rgb, weights);

    // We do the usual threshold:
    var delta: vec4<f32> = vec4(abs(L - vec2(Lleft, Ltop)), 0.0, 0.0);
    var edges = step(threshold, delta.xy);

    // Then discard if there is no edge:
    if (dot(edges, vec2(1.0)) == 0.0) {
        discard;
    }

    // Calculate right and bottom deltas:
    let Lright  = dot(textureSample(color_texture, color_sampler, in.offset_1.xy).rgb, weights);
    let Lbottom = dot(textureSample(color_texture, color_sampler, in.offset_1.zw).rgb, weights);
    delta = vec4(delta.xy, abs(L - vec2(Lright, Lbottom)));

    // Calculate the maximum delta in the direct neighborhood:
    var max_delta = max(delta.xy, delta.zw);

    // Calculate left-left and top-top deltas:
    let Lleftleft = dot(textureSample(color_texture, color_sampler, in.offset_2.xy).rgb, weights);
    let Ltoptop   = dot(textureSample(color_texture, color_sampler, in.offset_2.zw).rgb, weights);
    delta = vec4(delta.xy, abs(vec2(Lleft, Ltop) - vec2(Lleftleft, Ltoptop)));"#;

const SMAA_LUMA_NEW: &str = r#"@if(SMAA_EDGE_DETECTION)
fn smaa_linear_to_srgb(linear: vec3<f32>) -> vec3<f32> {
    let c = clamp(linear, vec3<f32>(0.0), vec3<f32>(1.0));
    let low = c * 12.92;
    let high = 1.055 * pow(max(c, vec3<f32>(0.0031308)), vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(high, low, c <= vec3<f32>(0.0031308));
}

@if(SMAA_EDGE_DETECTION)
/// Luma Edge Detection
///
/// Bevy binds the sRGB ViewTarget directly, so hardware sRGB->linear decode has
/// already run; convert sampled linear RGB back to sRGB/gamma before computing
/// luma deltas against SMAA_THRESHOLD. Neighborhood blending stays in linear.
@fragment
fn luma_edge_detection_fragment_main(in: EdgeDetectionVaryings) -> @location(0) vec4<f32> {
    // Calculate the threshold:
    // TODO: Predication.
    let threshold = vec2(SMAA_THRESHOLD);

    // Calculate luma in sRGB/gamma space:
    let weights = vec3(0.2126, 0.7152, 0.0722);
    let L = dot(smaa_linear_to_srgb(textureSample(color_texture, color_sampler, in.tex_coord).rgb), weights);

    let Lleft = dot(smaa_linear_to_srgb(textureSample(color_texture, color_sampler, in.offset_0.xy).rgb), weights);
    let Ltop  = dot(smaa_linear_to_srgb(textureSample(color_texture, color_sampler, in.offset_0.zw).rgb), weights);

    // We do the usual threshold:
    var delta: vec4<f32> = vec4(abs(L - vec2(Lleft, Ltop)), 0.0, 0.0);
    var edges = step(threshold, delta.xy);

    // Then discard if there is no edge:
    if (dot(edges, vec2(1.0)) == 0.0) {
        discard;
    }

    // Calculate right and bottom deltas:
    let Lright  = dot(smaa_linear_to_srgb(textureSample(color_texture, color_sampler, in.offset_1.xy).rgb), weights);
    let Lbottom = dot(smaa_linear_to_srgb(textureSample(color_texture, color_sampler, in.offset_1.zw).rgb), weights);
    delta = vec4(delta.xy, abs(L - vec2(Lright, Lbottom)));

    // Calculate the maximum delta in the direct neighborhood:
    var max_delta = max(delta.xy, delta.zw);

    // Calculate left-left and top-top deltas:
    let Lleftleft = dot(smaa_linear_to_srgb(textureSample(color_texture, color_sampler, in.offset_2.xy).rgb), weights);
    let Ltoptop   = dot(smaa_linear_to_srgb(textureSample(color_texture, color_sampler, in.offset_2.zw).rgb), weights);
    delta = vec4(delta.xy, abs(vec2(Lleft, Ltop) - vec2(Lleftleft, Ltoptop)));"#;

const SMAA_PRESET: SmaaPreset = SmaaPreset::Ultra;

fn preset_label(preset: SmaaPreset) -> &'static str {
    match preset {
        SmaaPreset::Low => "Low",
        SmaaPreset::Medium => "Medium",
        SmaaPreset::High => "High",
        SmaaPreset::Ultra => "Ultra",
    }
}

/// Install the Enhanced-mode anti-aliasing sync system and patch Bevy's
/// embedded `smaa.wesl` shader before `RenderStartup` loads it.
///
/// Must NOT be called in `--original` mode.
pub fn install(app: &mut App) {
    match patch_embedded_smaa_shader(app) {
        Ok(()) => {
            if let Some(shared) = app.world().get_resource::<crate::Shared>() {
                shared.log.lock().unwrap().summary(format!(
                    "anti-aliasing: patched embedded {SMAA_EMBEDDED_PATH} for sRGB luma edge detection (preset {})",
                    preset_label(SMAA_PRESET)
                ));
            }
        }
        Err(err) => {
            if let Some(shared) = app.world().get_resource::<crate::Shared>() {
                shared
                    .log
                    .lock()
                    .unwrap()
                    .summary(format!("anti-aliasing: WARNING {err}"));
            }
            panic!("failed to patch Bevy SMAA shader: {err}");
        }
    }
    app.add_systems(PostUpdate, sync);
}

fn patch_smaa_shader(source: &str) -> Result<String, String> {
    let matches = source.matches(SMAA_LUMA_OLD).count();
    if matches != 1 {
        return Err(format!(
            "expected exactly 1 occurrence of SMAA luma edge-detection block in {SMAA_EMBEDDED_PATH}, found {matches}"
        ));
    }
    Ok(source.replacen(SMAA_LUMA_OLD, SMAA_LUMA_NEW, 1))
}

fn patch_embedded_smaa_shader(app: &mut App) -> Result<(), String> {
    let asset_path = Path::new(SMAA_EMBEDDED_PATH);
    let registry = app
        .world()
        .get_resource::<EmbeddedAssetRegistry>()
        .ok_or_else(|| "EmbeddedAssetRegistry resource missing".to_string())?;
    let original = registry
        .remove_asset(asset_path)
        .ok_or_else(|| format!("embedded asset {SMAA_EMBEDDED_PATH} not found"))?;
    let source = match std::str::from_utf8(original.value()) {
        Ok(s) => s,
        Err(err) => {
            registry.insert_asset(PathBuf::new(), asset_path, original.value().to_vec());
            return Err(format!("{SMAA_EMBEDDED_PATH} is not valid UTF-8: {err}"));
        }
    };
    let patched = match patch_smaa_shader(source) {
        Ok(s) => s,
        Err(err) => {
            registry.insert_asset(PathBuf::new(), asset_path, original.value().to_vec());
            return Err(err);
        }
    };
    registry.insert_asset(PathBuf::new(), asset_path, patched.into_bytes());
    Ok(())
}

pub fn sync(world: &mut World) {
    let Some(choice) = world
        .get_resource::<MenuView>()
        .map(|p| p.kq8r_settings.anti_aliasing)
    else {
        return;
    };
    apply(world, choice);
}

fn apply(world: &mut World, choice: AntiAliasing) {
    apply_with_preset(world, choice, SMAA_PRESET);
}

fn apply_with_preset(world: &mut World, choice: AntiAliasing, preset: SmaaPreset) {
    let mut query = world.query_filtered::<Entity, With<Camera3d>>();
    let cameras: Vec<_> = query.iter(world).collect();
    let mut applied = Vec::new();
    for id in cameras {
        let mut camera = world.entity_mut(id);
        let mut changed = false;
        if camera.get::<Msaa>() != Some(&Msaa::Off) {
            camera.insert(Msaa::Off);
            changed = true;
        }
        match choice {
            AntiAliasing::Off => {
                if camera.get::<Fxaa>().is_some() {
                    camera.remove::<Fxaa>();
                    changed = true;
                }
                if camera.get::<Smaa>().is_some() {
                    camera.remove::<Smaa>();
                    changed = true;
                }
            }
            AntiAliasing::Smaa => {
                if camera.get::<Fxaa>().is_some() {
                    camera.remove::<Fxaa>();
                    changed = true;
                }
                if camera.get::<Smaa>().map(|s| s.preset) != Some(preset) {
                    camera.insert(Smaa { preset });
                    changed = true;
                }
            }
            AntiAliasing::Fxaa => {
                if camera.get::<Smaa>().is_some() {
                    camera.remove::<Smaa>();
                    changed = true;
                }
                if camera.get::<Fxaa>().is_none() {
                    camera.insert(Fxaa::default());
                    changed = true;
                }
            }
        }
        if changed {
            applied.push(format!(
                "anti-aliasing: camera {id:?} uses {} (MSAA off)",
                choice.label()
            ));
        }
    }
    if let Some(shared) = world.get_resource::<crate::Shared>() {
        let mut log = shared.log.lock().unwrap();
        for line in applied {
            log.summary(line);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choice_switches_live_camera_and_new_camera_without_stacking_effects() {
        let mut world = World::new();
        let mut choice = AntiAliasing::Off;
        let first = world.spawn(Camera3d::default()).id();
        apply(&mut world, choice);
        assert_eq!(world.entity(first).get::<Msaa>(), Some(&Msaa::Off));
        assert!(world.entity(first).get::<Fxaa>().is_none());
        assert!(world.entity(first).get::<Smaa>().is_none());

        choice = AntiAliasing::Smaa;
        apply(&mut world, choice);
        let second = world.spawn(Camera3d::default()).id();
        apply(&mut world, choice);
        for id in [first, second] {
            assert_eq!(world.entity(id).get::<Msaa>(), Some(&Msaa::Off));
            assert_eq!(
                world.entity(id).get::<Smaa>().map(|s| preset_label(s.preset)),
                Some("Ultra")
            );
            assert!(world.entity(id).get::<Fxaa>().is_none());
        }

        choice = AntiAliasing::Fxaa;
        apply(&mut world, choice);
        for id in [first, second] {
            assert!(world.entity(id).get::<Fxaa>().is_some());
            assert!(world.entity(id).get::<Smaa>().is_none());
        }

        choice = AntiAliasing::Off;
        apply(&mut world, choice);
        for id in [first, second] {
            assert!(world.entity(id).get::<Fxaa>().is_none());
            assert!(world.entity(id).get::<Smaa>().is_none());
        }
    }

    #[test]
    fn smaa_shader_patch_applies_cleanly_to_bevy_embedded_asset() {
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()));
        app.init_asset::<Image>();
        app.add_plugins(bevy::anti_alias::smaa::SmaaPlugin);
        patch_embedded_smaa_shader(&mut app).expect("embedded smaa.wesl should patch cleanly");

        let registry = app.world().resource::<EmbeddedAssetRegistry>();
        let patched = registry
            .remove_asset(Path::new(SMAA_EMBEDDED_PATH))
            .expect("patched smaa.wesl should remain in EmbeddedAssetRegistry");
        let text = std::str::from_utf8(patched.value()).unwrap();

        assert!(text.contains("fn smaa_linear_to_srgb("));
        assert_eq!(
            text.matches("smaa_linear_to_srgb(textureSample(").count(),
            7,
            "all 7 edge-detection taps must convert linear->sRGB before luma dot"
        );
        // Second call must fail loudly rather than silently double-patching.
        assert!(patch_smaa_shader(text).is_err());
        // Neighborhood blending pass must remain untouched in linear light.
        let nb = text
            .split("fn neighborhood_blending_fragment_main")
            .nth(1)
            .expect("neighborhood blending entry point must still exist");
        assert!(!nb.contains("smaa_linear_to_srgb"));
    }

    fn run_gpu_aa_case(
        patch_smaa: bool,
        preset: SmaaPreset,
        bg_srgb: f32,
        fg_srgb: f32,
    ) -> (usize, usize, usize, usize, usize, usize, usize, usize) {
        use bevy::asset::RenderAssetUsages;
        use bevy::camera::RenderTarget;
        use bevy::core_pipeline::tonemapping::{DebandDither, Tonemapping};
        use bevy::render::render_asset::RenderAssets;
        use bevy::render::render_resource::{
            Extent3d, TextureDimension, TextureFormat, TextureUsages,
        };
        use bevy::render::renderer::{RenderDevice, RenderQueue};
        use bevy::render::texture::GpuImage;
        use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderSystems};
        use bevy::winit::WinitPlugin;
        use std::sync::{Arc, Mutex};

        const W: u32 = 128;
        const H: u32 = 128;

        #[derive(Resource, Clone)]
        struct ReadbackTarget {
            handle: Handle<Image>,
            request: Arc<Mutex<bool>>,
            pixels: Arc<Mutex<Option<Vec<u8>>>>,
        }

        #[derive(Resource, Clone)]
        struct ExtractedReadback {
            id: AssetId<Image>,
            request: bool,
            pixels: Arc<Mutex<Option<Vec<u8>>>>,
        }

        fn extract_readback(mut commands: Commands, target: Extract<Option<Res<ReadbackTarget>>>) {
            if let Some(t) = target.as_ref() {
                let mut req = t.request.lock().unwrap();
                let do_read = *req;
                if do_read {
                    *req = false;
                }
                commands.insert_resource(ExtractedReadback {
                    id: t.handle.id(),
                    request: do_read,
                    pixels: t.pixels.clone(),
                });
            }
        }

        fn perform_readback(
            req: Option<Res<ExtractedReadback>>,
            images: Res<RenderAssets<GpuImage>>,
            device: Res<RenderDevice>,
            queue: Res<RenderQueue>,
        ) {
            let Some(req) = req.filter(|r| r.request) else {
                return;
            };
            let Some(gpu_img) = images.get(req.id) else {
                return;
            };
            let bytes_per_row = W * 4;
            assert_eq!(bytes_per_row % 256, 0, "128*4 must be 256-aligned");
            let buf = device.create_buffer(&bevy::render::render_resource::BufferDescriptor {
                label: Some("aa_readback"),
                size: (bytes_per_row * H) as u64,
                usage: bevy::render::render_resource::BufferUsages::COPY_DST
                    | bevy::render::render_resource::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut encoder = device.create_command_encoder(&default());
            encoder.copy_texture_to_buffer(
                bevy::render::render_resource::TexelCopyTextureInfo {
                    texture: &gpu_img.texture,
                    mip_level: 0,
                    origin: bevy::render::render_resource::Origin3d::ZERO,
                    aspect: bevy::render::render_resource::TextureAspect::All,
                },
                bevy::render::render_resource::TexelCopyBufferInfo {
                    buffer: &buf,
                    layout: bevy::render::render_resource::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(bytes_per_row),
                        rows_per_image: Some(H),
                    },
                },
                Extent3d {
                    width: W,
                    height: H,
                    depth_or_array_layers: 1,
                },
            );
            queue.submit([encoder.finish()]);
            buf.slice(..)
                .map_async(bevy::render::render_resource::MapMode::Read, |r| r.unwrap());
            device
                .wgpu_device()
                .poll(bevy::render::render_resource::PollType::wait_indefinitely())
                .unwrap();
            let mapped = buf.slice(..).get_mapped_range().unwrap();
            *req.pixels.lock().unwrap() = Some(mapped.to_vec());
            drop(mapped);
            buf.unmap();
        }

        let mut app = App::new();
        app.add_plugins(
            DefaultPlugins
                .build()
                .disable::<WinitPlugin>()
                .disable::<bevy::log::LogPlugin>()
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: bevy::window::ExitCondition::DontExit,
                    ..default()
                }),
        );
        if patch_smaa {
            patch_embedded_smaa_shader(&mut app).expect("SMAA shader patch should succeed");
        }
        app.get_sub_app_mut(RenderApp)
            .unwrap()
            .add_systems(ExtractSchedule, extract_readback)
            .add_systems(Render, perform_readback.in_set(RenderSystems::Cleanup));
        app.finish();
        app.cleanup();

        let mut target_img = Image::new_fill(
            Extent3d {
                width: W,
                height: H,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            &[0, 0, 0, 255],
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::RENDER_WORLD,
        );
        target_img.texture_descriptor.usage = TextureUsages::TEXTURE_BINDING
            | TextureUsages::COPY_DST
            | TextureUsages::COPY_SRC
            | TextureUsages::RENDER_ATTACHMENT;
        let target_handle = app.world_mut().resource_mut::<Assets<Image>>().add(target_img);

        let request = Arc::new(Mutex::new(false));
        let pixels = Arc::new(Mutex::new(None));
        app.insert_resource(ReadbackTarget {
            handle: target_handle.clone(),
            request: request.clone(),
            pixels: pixels.clone(),
        });
        app.insert_resource(ClearColor(Color::srgb(bg_srgb, bg_srgb, bg_srgb)));

        let bg_u8 = (bg_srgb * 255.0).round() as u8;
        let fg_u8 = (fg_srgb * 255.0).round() as u8;
        let lo = bg_u8.saturating_add(2);
        let hi = fg_u8.saturating_sub(2);

        let mesh = app
            .world_mut()
            .resource_mut::<Assets<Mesh>>()
            .add(Rectangle::new(4.0, 1.5));
        let mat = app
            .world_mut()
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial {
                base_color: Color::srgb(fg_srgb, fg_srgb, fg_srgb),
                unlit: true,
                ..default()
            });
        app.world_mut().spawn((
            Mesh3d(mesh),
            MeshMaterial3d(mat),
            Transform::from_rotation(Quat::from_rotation_z(0.35)),
        ));
        app.world_mut().spawn((
            Camera3d::default(),
            Tonemapping::None,
            DebandDither::Disabled,
            Msaa::Off,
            RenderTarget::Image(target_handle.into()),
            Transform::from_xyz(0.0, 0.0, 5.0).looking_at(Vec3::ZERO, Vec3::Y),
        ));

        let mut capture = |choice: AntiAliasing, wait_mid: bool, iters: usize| -> Vec<u8> {
            apply_with_preset(app.world_mut(), choice, preset);
            let mut last = Vec::new();
            for _ in 0..iters {
                app.update();
                std::thread::sleep(std::time::Duration::from_millis(10));
                *pixels.lock().unwrap() = None;
                *request.lock().unwrap() = true;
                for _ in 0..3 {
                    app.update();
                    if pixels.lock().unwrap().is_some() {
                        break;
                    }
                }
                if let Some(buf) = pixels.lock().unwrap().take() {
                    let fg = buf.chunks_exact(4).filter(|p| p[0] >= hi).count();
                    let mid = buf
                        .chunks_exact(4)
                        .filter(|p| p[0] > lo && p[0] < hi)
                        .count();
                    last = buf;
                    let ready = if wait_mid {
                        fg > 100 && mid > 20
                    } else {
                        fg > 100
                    };
                    if ready {
                        return last;
                    }
                }
            }
            last
        };

        let off_px = capture(AntiAliasing::Off, false, 80);
        // For unpatched dim cases SMAA legitimately changes 0 pixels, so give pipelines enough frames to finish compiling.
        let smaa_iters = if patch_smaa { 80 } else { 40 };
        let smaa_px = capture(AntiAliasing::Smaa, patch_smaa, smaa_iters);
        let fxaa_px = capture(AntiAliasing::Fxaa, true, 80);
        let off_again_px = capture(AntiAliasing::Off, false, 80);

        let intermediate = |buf: &[u8]| -> usize {
            buf.chunks_exact(4)
                .filter(|px| px[0] > lo && px[0] < hi)
                .count()
        };
        let diff_pixels = |a: &[u8], b: &[u8]| -> usize {
            a.chunks_exact(4)
                .zip(b.chunks_exact(4))
                .filter(|(pa, pb)| pa[0] != pb[0] || pa[1] != pb[1] || pa[2] != pb[2])
                .count()
        };

        let off_fg = off_px.chunks_exact(4).filter(|p| p[0] >= hi).count();
        let off_bg = off_px.chunks_exact(4).filter(|p| p[0] <= lo).count();
        let off_mid = intermediate(&off_px);
        let off_again_mid = intermediate(&off_again_px);
        let smaa_mid = intermediate(&smaa_px);
        let fxaa_mid = intermediate(&fxaa_px);
        let smaa_diff = diff_pixels(&off_px, &smaa_px);
        let fxaa_diff = diff_pixels(&off_px, &fxaa_px);
        eprintln!(
            "AA GPU ({W}x{H}) patch={patch_smaa} preset={} sRGB=({bg_srgb:.2},{fg_srgb:.2}): fg={off_fg} bg={off_bg} mid off={off_mid} smaa={smaa_mid} fxaa={fxaa_mid} off_again={off_again_mid} diff smaa_vs_off={smaa_diff} fxaa_vs_off={fxaa_diff}",
            preset_label(preset)
        );
        (off_fg, off_bg, off_mid, smaa_mid, fxaa_mid, off_again_mid, smaa_diff, fxaa_diff)
    }

    #[test]
    #[ignore = "needs a graphics adapter"]
    fn gpu_smaa_and_fxaa_smooth_diagonal_edge() {
        // High-contrast white bar on black (sanity check).
        let (fg, bg, off_mid, smaa_mid, fxaa_mid, off_again_mid, smaa_diff, fxaa_diff) =
            run_gpu_aa_case(true, SMAA_PRESET, 0.0, 1.0);
        assert!(fg > 100 && bg > 100, "high-contrast scene did not render");
        assert_eq!(off_mid, off_again_mid, "toggling back to Off should match initial Off");
        assert!(smaa_diff > 20 && smaa_mid > off_mid + 20, "patched SMAA failed high-contrast edge");
        assert!(fxaa_diff > 20 && fxaa_mid > off_mid + 20, "FXAA failed high-contrast edge");

        // Compare High vs Ultra and unpatched vs patched on dim Daventry-like contrast.
        // sRGB 0.08 vs 0.23 => linear 0.007 vs 0.043 (delta 0.036 < 0.04), sRGB delta = 0.15.
        let (_, _, _, _, _, _, unpatched_high_diff, _) =
            run_gpu_aa_case(false, SmaaPreset::High, 0.08, 0.23);
        let (_, _, dim_off_mid, dim_high_mid, dim_fxaa_mid, dim_off_again_mid, dim_high_diff, dim_fxaa_diff) =
            run_gpu_aa_case(true, SmaaPreset::High, 0.08, 0.23);
        let (_, _, _, dim_ultra_mid, _, _, dim_ultra_diff, _) =
            run_gpu_aa_case(true, SmaaPreset::Ultra, 0.08, 0.23);

        // Subtle dim Daventry edge: sRGB 0.12 vs 0.20 => linear delta ~0.019, sRGB delta = 0.08.
        let (_, _, subtle_off_mid, _, _, _, subtle_high_diff, _) =
            run_gpu_aa_case(true, SmaaPreset::High, 0.12, 0.20);
        let (_, _, _, subtle_ultra_mid, _, _, subtle_ultra_diff, _) =
            run_gpu_aa_case(true, SmaaPreset::Ultra, 0.12, 0.20);

        assert_eq!(unpatched_high_diff, 0, "expected unpatched Bevy SMAA High to miss linear delta < 0.04");
        assert_eq!(dim_off_mid, dim_off_again_mid, "dim Off toggle mismatch");
        assert!(
            dim_high_diff > 20 && dim_high_mid > dim_off_mid + 20,
            "patched SMAA High missed dim edge: off={dim_off_mid} smaa={dim_high_mid} diff={dim_high_diff}"
        );
        assert!(
            dim_ultra_diff > 20 && dim_ultra_mid > dim_off_mid + 20,
            "patched SMAA Ultra missed dim edge: off={dim_off_mid} smaa={dim_ultra_mid} diff={dim_ultra_diff}"
        );
        assert_eq!(subtle_high_diff, 0, "expected SMAA High (0.10) to miss sRGB delta 0.08");
        assert!(
            subtle_ultra_diff > 20 && subtle_ultra_mid > subtle_off_mid + 20,
            "patched SMAA Ultra missed subtle dim edge: off={subtle_off_mid} smaa={subtle_ultra_mid} diff={subtle_ultra_diff}"
        );
        assert!(
            dim_fxaa_diff > 20 && dim_fxaa_mid > dim_off_mid + 20,
            "FXAA missed dim edge: off={dim_off_mid} fxaa={dim_fxaa_mid} diff={dim_fxaa_diff}"
        );
    }
}
