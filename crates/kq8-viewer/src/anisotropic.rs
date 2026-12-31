//! Anisotropic samplers for 3D surface textures only. Light maps and
//! interface pictures keep their existing sampling.
use bevy::asset::AssetId;
use bevy::image::{ImageFilterMode, ImageSampler};
use bevy::prelude::*;
use std::collections::HashSet;

use crate::{
    building_light::BuildingMaterial, ground_haze::GroundMaterial, menu_view::MenuView,
    object_light::ObjectMaterial, Shared,
};

fn is_nearest_filtered(sampler: &ImageSampler) -> bool {
    matches!(
        sampler,
        ImageSampler::Descriptor(desc)
            if desc.mag_filter == ImageFilterMode::Nearest
                || desc.min_filter == ImageFilterMode::Nearest
    )
}

fn filtered_sampler(original: &ImageSampler, level: u16) -> ImageSampler {
    if is_nearest_filtered(original) {
        return original.clone();
    }
    let mut sampler = original.clone();
    let descriptor = sampler.get_or_init_descriptor();
    if level <= 1 {
        // Off: back to the classic sampler (level 0 only, no anisotropy).
        descriptor.anisotropy_clamp = 1;
        descriptor.mipmap_filter = ImageFilterMode::Nearest;
        descriptor.lod_max_clamp = 0.0;
    } else {
        // 4x/8x/16x: trilinear + anisotropic over the generated mip chain.
        descriptor.set_anisotropic_filter(level);
        descriptor.lod_max_clamp = 32.0;
    }
    sampler
}

fn apply_anisotropic_level(
    objects: &Assets<ObjectMaterial>,
    ground: &Assets<GroundMaterial>,
    buildings: &Assets<BuildingMaterial>,
    images: &mut Assets<Image>,
    level: u16,
) -> (usize, usize, usize, HashSet<AssetId<Image>>) {
    let cutout_textures: HashSet<AssetId<Image>> = objects
        .iter()
        .filter(|(_, material)| material.settings.cutout != 0)
        .filter_map(|(_, material)| material.texture.as_ref())
        .map(Handle::id)
        .collect();
    let textures: HashSet<AssetId<Image>> = objects
        .iter()
        .filter_map(|(_, material)| material.texture.as_ref())
        .chain(
            ground
                .iter()
                .filter_map(|(_, material)| material.texture.as_ref()),
        )
        .chain(
            buildings
                .iter()
                .filter_map(|(_, material)| material.texture.as_ref()),
        )
        .map(Handle::id)
        .collect();
    let mut changed = 0;
    let mut preserved = 0;
    let mut changed_images = HashSet::new();
    for id in &textures {
        let Some(image) = images.get(*id) else {
            continue;
        };
        if cutout_textures.contains(id) || is_nearest_filtered(&image.sampler) {
            preserved += 1;
            continue;
        }
        let sampler = filtered_sampler(&image.sampler, level);
        if sampler != image.sampler {
            images.get_mut(*id).unwrap().sampler = sampler;
            changed_images.insert(*id);
            changed += 1;
        }
    }
    (changed, textures.len(), preserved, changed_images)
}

/// Marks every material referencing any image in `image_ids` as modified so Bevy 0.20's
/// `ErasedRenderAssetPlugin` rebuilds its `BindGroup` with the updated `GpuImage.sampler`.
/// (In Bevy 0.20, `MaterialBindGroupAllocators` never react to `AssetEvent::<Image>::Modified`.)
fn touch_materials_for_images(
    objects: &mut Assets<ObjectMaterial>,
    ground: &mut Assets<GroundMaterial>,
    buildings: &mut Assets<BuildingMaterial>,
    image_ids: &HashSet<AssetId<Image>>,
) -> usize {
    let mut touched = 0usize;
    let obj_ids: Vec<_> = objects
        .iter()
        .filter(|(_, m)| {
            m.texture
                .as_ref()
                .is_some_and(|h| image_ids.contains(&h.id()))
        })
        .map(|(id, _)| id)
        .collect();
    for id in obj_ids {
        // Bevy 0.20's `AssetMut` only emits `AssetEvent::Modified` when dereferenced mutably.
        if let Some(mut mat) = objects.get_mut(id) {
            let _ = &mut *mat;
            touched += 1;
        }
    }
    let grd_ids: Vec<_> = ground
        .iter()
        .filter(|(_, m)| {
            m.texture
                .as_ref()
                .is_some_and(|h| image_ids.contains(&h.id()))
        })
        .map(|(id, _)| id)
        .collect();
    for id in grd_ids {
        if let Some(mut mat) = ground.get_mut(id) {
            let _ = &mut *mat;
            touched += 1;
        }
    }
    let bld_ids: Vec<_> = buildings
        .iter()
        .filter(|(_, m)| {
            m.texture
                .as_ref()
                .is_some_and(|h| image_ids.contains(&h.id()))
        })
        .map(|(id, _)| id)
        .collect();
    for id in bld_ids {
        if let Some(mut mat) = buildings.get_mut(id) {
            let _ = &mut *mat;
            touched += 1;
        }
    }
    touched
}

#[allow(clippy::too_many_arguments)]
pub fn sync(
    preferences: Option<Res<MenuView>>,
    mut objects: ResMut<Assets<ObjectMaterial>>,
    mut ground: ResMut<Assets<GroundMaterial>>,
    mut buildings: ResMut<Assets<BuildingMaterial>>,
    mut images: ResMut<Assets<Image>>,
    shared: Res<Shared>,
    mut last: Local<Option<u16>>,
    mut pending_rebind: Local<HashSet<AssetId<Image>>>,
) {
    // Rebind on the frame AFTER mutating Image.sampler so RenderAssets<GpuImage>
    // is guaranteed to already contain the new wgpu::Sampler (MaterialPlugin has no
    // ordering dependency on prepare_assets::<GpuImage> in Bevy 0.20).
    if !pending_rebind.is_empty() {
        let to_rebind = std::mem::take(&mut *pending_rebind);
        let rebound =
            touch_materials_for_images(&mut objects, &mut ground, &mut buildings, &to_rebind);
        if rebound > 0 {
            shared.log.lock().unwrap().summary(format!(
                "anisotropic: rebound {rebound} material(s) for {} updated texture sampler(s)",
                to_rebind.len()
            ));
        }
    }
    let Some(preferences) = preferences else {
        return;
    };
    let level = preferences.kq8r_settings.anisotropic.level;
    let selection_changed = *last != Some(level);
    if !selection_changed
        && !objects.is_changed()
        && !ground.is_changed()
        && !buildings.is_changed()
    {
        return;
    }
    *last = Some(level);
    let (changed, total, preserved, changed_images) =
        apply_anisotropic_level(&objects, &ground, &buildings, &mut images, level);
    if !changed_images.is_empty() {
        pending_rebind.extend(changed_images);
    }
    if selection_changed || changed > 0 {
        shared.log.lock().unwrap().summary(format!(
            "anisotropic: {} selected; {} of {} 3D surface texture samplers changed ({} cutout/nearest preserved, image pixels unchanged)",
            preferences.kq8r_settings.anisotropic.label(), changed, total, preserved
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSamplerDescriptor};

    fn test_object_material(texture: Handle<Image>, cutout: u32) -> ObjectMaterial {
        let settings = crate::object_light::Settings {
            base_colour: Vec4::ONE,
            ambient: Vec4::ZERO,
            sun_colour: [Vec4::ZERO; crate::object_light::MAX_SUNS],
            sun_aim: [Vec4::ZERO; crate::object_light::MAX_SUNS],
            sun_count: 0,
            lighting: 2,
            mode: 0,
            textured: 1,
            haze_halved: 0,
            haze_solid: 0,
            haze_multiplier: 1.0,
            game_units: 1.0,
            haze_from: Vec4::ZERO,
            cutout,
            scenery: 0,
            model_row: 0,
            metal: Vec2::ZERO,
            plate_tuning: Vec4::ZERO,
        };
        ObjectMaterial {
            #[cfg(feature = "path-tracing")]
            solid_texture: true,
            settings,
            texture: Some(texture),
            scene_lights: Handle::default(),
            alpha_mode: AlphaMode::Opaque,
            anim_points: Handle::default(),
            anim_normals: Handle::default(),
            anim_nodes: Handle::default(),
            anim_joins: Handle::default(),
            haze_params: Handle::default(),
            model_light: None,
            plate_map: None,
            fog_volume: None,
            animated: false,
        }
    }

    #[test]
    fn filtering_preserves_texture_pixels_and_addressing() {
        let image =
            crate::object_light::texture_image(2, 2, vec![17; 16], ImageAddressMode::Repeat);
        let pixels = image.data.clone();
        for level in [1, 4, 8, 16] {
            let sampler = filtered_sampler(&image.sampler, level);
            let ImageSampler::Descriptor(descriptor) = sampler else {
                panic!("expected descriptor")
            };
            assert_eq!(descriptor.anisotropy_clamp, level);
            assert_eq!(descriptor.address_mode_u, ImageAddressMode::Repeat);
            assert_eq!(descriptor.address_mode_v, ImageAddressMode::Repeat);
            assert_eq!(descriptor.mag_filter, ImageFilterMode::Linear);
            assert_eq!(descriptor.min_filter, ImageFilterMode::Linear);
            if level > 1 {
                assert_eq!(descriptor.mipmap_filter, ImageFilterMode::Linear);
                assert_eq!(descriptor.lod_max_clamp, 32.0);
            } else {
                assert_eq!(descriptor.mipmap_filter, ImageFilterMode::Nearest);
                assert_eq!(descriptor.lod_max_clamp, 0.0);
            }
        }
        let enabled = filtered_sampler(&image.sampler, 16);
        let disabled = filtered_sampler(&enabled, 1);
        assert_eq!(disabled, image.sampler);
        assert_eq!(image.data, pixels);
    }

    #[test]
    fn cutout_and_nearest_textures_keep_nearest_across_anisotropic_levels() {
        let mut images = Assets::<Image>::default();
        let mut objects = Assets::<ObjectMaterial>::default();
        let ground = Assets::<GroundMaterial>::default();
        let buildings = Assets::<BuildingMaterial>::default();

        let linear_tex = images.add(crate::object_light::texture_image(
            4,
            4,
            vec![200; 4 * 4 * 4],
            ImageAddressMode::Repeat,
        ));
        let mut cutout_mat = test_object_material(linear_tex.clone(), 0);
        let mut cache = None;
        let _ = crate::object_light::apply_black_cutout(&mut cutout_mat, &mut images, &mut cache);
        let cutout_tex = cutout_mat.texture.clone().unwrap();

        // Also test a texture flagged cutout=1 even if its sampler is still Linear,
        // and a Nearest-filtered image whose material has cutout=0.
        let flagged_linear_tex = images.add(crate::object_light::texture_image(
            2,
            2,
            vec![128; 16],
            ImageAddressMode::Repeat,
        ));
        let mut nearest_img = crate::object_light::texture_image(
            2,
            2,
            vec![90; 16],
            ImageAddressMode::Repeat,
        );
        nearest_img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
            address_mode_u: ImageAddressMode::Repeat,
            address_mode_v: ImageAddressMode::Repeat,
            mag_filter: ImageFilterMode::Nearest,
            min_filter: ImageFilterMode::Nearest,
            mipmap_filter: ImageFilterMode::Nearest,
            ..default()
        });
        let nearest_only_tex = images.add(nearest_img);

        objects.add(test_object_material(linear_tex.clone(), 0));
        objects.add(cutout_mat);
        objects.add(test_object_material(flagged_linear_tex.clone(), 1));
        objects.add(test_object_material(nearest_only_tex.clone(), 0));

        for level in [4, 8, 16, 1, 16, 1] {
            let (changed, total, preserved, changed_images) =
                apply_anisotropic_level(&objects, &ground, &buildings, &mut images, level);
            assert_eq!(total, 4);
            assert_eq!(preserved, 3);
            assert_eq!(changed, 1);
            assert_eq!(changed_images.len(), 1);
            assert!(changed_images.contains(&linear_tex.id()));

            let ImageSampler::Descriptor(lin) = &images.get(&linear_tex).unwrap().sampler else {
                panic!("expected linear descriptor")
            };
            assert_eq!(lin.anisotropy_clamp, level);
            assert_eq!(lin.mag_filter, ImageFilterMode::Linear);
            assert_eq!(lin.min_filter, ImageFilterMode::Linear);
            assert_eq!(
                lin.mipmap_filter,
                if level > 1 { ImageFilterMode::Linear } else { ImageFilterMode::Nearest }
            );
            assert_eq!(lin.lod_max_clamp, if level > 1 { 32.0 } else { 0.0 });

            for tex in [&cutout_tex, &nearest_only_tex] {
                let ImageSampler::Descriptor(desc) = &images.get(tex).unwrap().sampler else {
                    panic!("expected nearest descriptor")
                };
                assert_eq!(desc.mag_filter, ImageFilterMode::Nearest);
                assert_eq!(desc.min_filter, ImageFilterMode::Nearest);
                assert_eq!(desc.mipmap_filter, ImageFilterMode::Nearest);
                assert_eq!(desc.anisotropy_clamp, 1);
            }

            let ImageSampler::Descriptor(flagged) = &images.get(&flagged_linear_tex).unwrap().sampler
            else {
                panic!("expected flagged descriptor")
            };
            assert_eq!(flagged.anisotropy_clamp, 1);
        }
    }

    #[test]
    #[ignore = "needs a graphics adapter"]
    fn gpu_anisotropic_live_rebind_and_oblique_difference() {
        use bevy::asset::RenderAssetUsages;
        use bevy::camera::RenderTarget;
        use bevy::core_pipeline::tonemapping::{DebandDither, Tonemapping};
        use bevy::mesh::{Indices, PrimitiveTopology};
        use bevy::render::render_asset::RenderAssets;
        use bevy::render::render_resource::{
            Extent3d, TextureDimension, TextureFormat, TextureUsages,
        };
        use bevy::render::renderer::{RenderDevice, RenderQueue};
        use bevy::render::texture::GpuImage;
        use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderSystems};
        use bevy::winit::WinitPlugin;
        use kq8_core::kq8r_settings::GameMode;
        use kq8_data::haze::Haze;
        use kq8_data::lights::Lights;
        use std::sync::{Arc, Mutex};

        const W: u32 = 128;
        const H: u32 = 128;

        #[derive(Resource, Clone)]
        struct ReadbackTarget {
            handle: Handle<Image>,
            checker: Handle<Image>,
            mat: Handle<ObjectMaterial>,
            request: Arc<Mutex<bool>>,
            pixels: Arc<Mutex<Option<Vec<u8>>>>,
            diag: Arc<Mutex<String>>,
        }

        #[derive(Resource, Clone)]
        struct ExtractedReadback {
            id: AssetId<Image>,
            checker_id: AssetId<Image>,
            mat_id: AssetId<ObjectMaterial>,
            request: bool,
            pixels: Arc<Mutex<Option<Vec<u8>>>>,
            diag: Arc<Mutex<String>>,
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
                    checker_id: t.checker.id(),
                    mat_id: t.mat.id(),
                    request: do_read,
                    pixels: t.pixels.clone(),
                    diag: t.diag.clone(),
                });
            }
        }

        fn perform_readback(
            req: Option<Res<ExtractedReadback>>,
            images: Res<RenderAssets<GpuImage>>,
            bindings: Res<bevy::render::material_bind_groups::RenderMaterialBindings>,
            device: Res<RenderDevice>,
            queue: Res<RenderQueue>,
        ) {
            let Some(req) = req.filter(|r| r.request) else {
                return;
            };
            let Some(gpu_img) = images.get(req.id) else {
                return;
            };
            let checker_info = images
                .get(req.checker_id)
                .map(|g| {
                    format!(
                        "checker_mips={} tex_mips={} sampler={:?}",
                        g.texture_descriptor.mip_level_count,
                        g.texture.mip_level_count(),
                        g.sampler.id()
                    )
                })
                .unwrap_or_else(|| "checker_missing".into());
            let mat_info = format!("mat_binding={:?}", bindings.get(&req.mat_id.untyped()));
            let mut mip7_px = [0u8; 4];
            let mip_buf = device.create_buffer(&bevy::render::render_resource::BufferDescriptor {
                label: Some("mip7_readback"),
                size: 256,
                usage: bevy::render::render_resource::BufferUsages::COPY_DST
                    | bevy::render::render_resource::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            if let Some(cg) = images.get(req.checker_id) {
                if cg.texture.mip_level_count() >= 8 {
                    let mut enc = device.create_command_encoder(&default());
                    enc.copy_texture_to_buffer(
                        bevy::render::render_resource::TexelCopyTextureInfo {
                            texture: &cg.texture,
                            mip_level: 7,
                            origin: bevy::render::render_resource::Origin3d::ZERO,
                            aspect: bevy::render::render_resource::TextureAspect::All,
                        },
                        bevy::render::render_resource::TexelCopyBufferInfo {
                            buffer: &mip_buf,
                            layout: bevy::render::render_resource::TexelCopyBufferLayout {
                                offset: 0,
                                bytes_per_row: Some(256),
                                rows_per_image: Some(1),
                            },
                        },
                        Extent3d {
                            width: 1,
                            height: 1,
                            depth_or_array_layers: 1,
                        },
                    );
                    queue.submit([enc.finish()]);
                    mip_buf
                        .slice(..)
                        .map_async(bevy::render::render_resource::MapMode::Read, |r| r.unwrap());
                    device
                        .wgpu_device()
                        .poll(bevy::render::render_resource::PollType::wait_indefinitely())
                        .unwrap();
                    let m = mip_buf.slice(..).get_mapped_range().unwrap();
                    mip7_px.copy_from_slice(&m[..4]);
                    drop(m);
                    mip_buf.unmap();
                }
            }
            *req.diag.lock().unwrap() = format!("{checker_info} mip7={mip7_px:?} {mat_info}");
            let bytes_per_row = W * 4;
            let buf = device.create_buffer(&bevy::render::render_resource::BufferDescriptor {
                label: Some("af_readback"),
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
        app.insert_resource(crate::object_light::ObjectLight::new(
            Lights::default(),
            crate::light_view::LightMode::Off,
            Haze::new(100_000.0, 200_000.0, [0.0; 3]),
            false,
        ));
        crate::object_light::add(&mut app, GameMode::Enhanced);
        app.init_resource::<Assets<GroundMaterial>>();
        app.init_resource::<Assets<BuildingMaterial>>();
        app.get_sub_app_mut(RenderApp)
            .unwrap()
            .add_systems(ExtractSchedule, extract_readback)
            .add_systems(Render, perform_readback.in_set(RenderSystems::Cleanup));
        app.finish();
        app.cleanup();

        // High-contrast 128x128 checkerboard with full mip chain (8 levels).
        let tex_size = 128u32;
        let mut rgba = Vec::with_capacity((tex_size * tex_size * 4) as usize);
        for y in 0..tex_size {
            for x in 0..tex_size {
                let c = if ((x / 8) + (y / 8)) % 2 == 0 { 255u8 } else { 0u8 };
                rgba.extend_from_slice(&[c, c, c, 255]);
            }
        }
        let checker_img = crate::object_light::texture_image(
            tex_size,
            tex_size,
            rgba,
            ImageAddressMode::Repeat,
        );
        assert_eq!(checker_img.texture_descriptor.mip_level_count, 8);
        let checker_handle = app
            .world_mut()
            .resource_mut::<Assets<Image>>()
            .add(checker_img);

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
        let diag = Arc::new(Mutex::new(String::new()));
        app.insert_resource(ClearColor(Color::srgb(0.0, 0.0, 0.2)));

        // Receding ground plane covering the lower half at a steep grazing angle.
        let mut quad = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default());
        quad.insert_attribute(
            Mesh::ATTRIBUTE_POSITION,
            vec![
                [-20.0, 0.0, 0.0],
                [20.0, 0.0, 0.0],
                [20.0, 0.0, -80.0],
                [-20.0, 0.0, -80.0],
            ],
        );
        quad.insert_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 1.0, 0.0]; 4]);
        quad.insert_attribute(
            Mesh::ATTRIBUTE_UV_0,
            vec![[0.0, 0.0], [10.0, 0.0], [10.0, 20.0], [0.0, 20.0]],
        );
        quad.insert_attribute(
            crate::object_light::ATTRIBUTE_PART_BALL,
            vec![[0.0, 0.0, 0.0, 100.0]; 4],
        );
        quad.insert_indices(Indices::U32(vec![0, 1, 2, 0, 2, 3]));
        let mesh_handle = app.world_mut().resource_mut::<Assets<Mesh>>().add(quad);

        let (scene_lights, haze_params) = {
            let light = app.world().resource::<crate::object_light::ObjectLight>();
            (light.scene_lights.clone(), light.haze_buffer.handle.clone())
        };
        let mut mat = test_object_material(checker_handle.clone(), 0);
        mat.settings.lighting = 0; // unlit
        mat.settings.mode = 2; // full bright
        mat.scene_lights = scene_lights.clone();
        mat.anim_points = scene_lights.clone();
        mat.anim_normals = scene_lights.clone();
        mat.anim_nodes = scene_lights.clone();
        mat.anim_joins = scene_lights;
        mat.haze_params = haze_params;
        let mat_handle = app
            .world_mut()
            .resource_mut::<Assets<ObjectMaterial>>()
            .add(mat);
        app.insert_resource(ReadbackTarget {
            handle: target_handle.clone(),
            checker: checker_handle.clone(),
            mat: mat_handle.clone(),
            request: request.clone(),
            pixels: pixels.clone(),
            diag: diag.clone(),
        });

        app.world_mut()
            .spawn((Mesh3d(mesh_handle), MeshMaterial3d(mat_handle.clone())));
        app.world_mut().spawn((
            Camera3d::default(),
            Tonemapping::None,
            DebandDither::Disabled,
            Msaa::Off,
            RenderTarget::Image(target_handle.into()),
            Transform::from_xyz(0.0, 1.0, 0.0).looking_at(Vec3::new(0.0, 0.0, -15.0), Vec3::Y),
        ));

        let render_and_read = |app: &mut App, frames: usize, wait_checker: bool| -> Vec<u8> {
            let mut last = Vec::new();
            for step in 0..frames {
                app.update();
                std::thread::sleep(std::time::Duration::from_millis(10));
                if !wait_checker && step + 1 < frames {
                    continue;
                }
                *pixels.lock().unwrap() = None;
                *request.lock().unwrap() = true;
                for _ in 0..3 {
                    app.update();
                    if pixels.lock().unwrap().is_some() {
                        break;
                    }
                }
                if let Some(buf) = pixels.lock().unwrap().take() {
                    let bright = (H / 2..H)
                        .flat_map(|y| (0..W).map(move |x| ((y * W + x) * 4) as usize))
                        .filter(|&i| buf[i] > 200)
                        .count();
                    last = buf;
                    if !wait_checker || bright > 500 {
                        return last;
                    }
                }
            }
            last
        };

        // 1) Initial render at Off (level = 1, lod_max_clamp = 0.0, anisotropy_clamp = 1).
        let off_px = render_and_read(&mut app, 60, true);
        eprintln!("AF diag off: {}", diag.lock().unwrap());
        let lower_bright = (H / 2..H)
            .flat_map(|y| (0..W).map(move |x| ((y * W + x) * 4) as usize))
            .filter(|&i| off_px[i] > 200)
            .count();
        let lower_dark = (H / 2..H)
            .flat_map(|y| (0..W).map(move |x| ((y * W + x) * 4) as usize))
            .filter(|&i| off_px[i] < 50 && off_px[i + 2] < 50)
            .count();
        eprintln!(
            "AF scene check (lower half): bright={lower_bright} dark={lower_dark} sample0={:?}",
            &off_px[0..4]
        );
        assert!(
            lower_bright > 500 && lower_dark > 500,
            "test checkerboard did not draw: bright={lower_bright} dark={lower_dark}"
        );

        // 2) Live switch AFTER initial material preparation via apply_anisotropic_level
        //    WITHOUT touching materials first — proves whether Bevy ignores sampler-only edits.
        let changed_imgs = app.world_mut().resource_scope(
            |world, mut images: Mut<Assets<Image>>| {
                let objects = world.resource::<Assets<ObjectMaterial>>();
                let ground = world.resource::<Assets<GroundMaterial>>();
                let buildings = world.resource::<Assets<BuildingMaterial>>();
                let (changed, _, _, ids) =
                    apply_anisotropic_level(objects, ground, buildings, &mut images, 16);
                assert_eq!(changed, 1);
                ids
            },
        );
        let stale_px = render_and_read(&mut app, 4, false);
        eprintln!("AF diag stale (no material touch): {}", diag.lock().unwrap());

        // 3) Now run touch_materials_for_images on the next frame (exact sync() protocol).
        let rebound = app.world_mut().resource_scope(
            |world, mut objects: Mut<Assets<ObjectMaterial>>| {
                let mut ground = world.remove_resource::<Assets<GroundMaterial>>().unwrap();
                let mut buildings = world.remove_resource::<Assets<BuildingMaterial>>().unwrap();
                let count = touch_materials_for_images(
                    &mut objects,
                    &mut ground,
                    &mut buildings,
                    &changed_imgs,
                );
                world.insert_resource(ground);
                world.insert_resource(buildings);
                count
            },
        );
        assert_eq!(rebound, 1);
        let aniso16_px = render_and_read(&mut app, 4, false);
        eprintln!("AF diag 16x (after material touch): {}", diag.lock().unwrap());

        // 4) Compare against isotropic trilinear (anisotropy_clamp = 1, lod_max_clamp = 32.0).
        {
            let mut images = app.world_mut().resource_mut::<Assets<Image>>();
            let mut img = images.get_mut(&checker_handle).unwrap();
            let desc = img.sampler.get_or_init_descriptor();
            desc.mag_filter = ImageFilterMode::Linear;
            desc.min_filter = ImageFilterMode::Linear;
            desc.mipmap_filter = ImageFilterMode::Linear;
            desc.anisotropy_clamp = 1;
            desc.lod_max_clamp = 32.0;
        }
        app.update();
        if let Some(mut mat) = app
            .world_mut()
            .resource_mut::<Assets<ObjectMaterial>>()
            .get_mut(&mat_handle)
        {
            let _ = &mut *mat;
        }
        let iso_px = render_and_read(&mut app, 4, false);
        eprintln!("AF diag iso trilinear: {}", diag.lock().unwrap());

        // Measure pixel differences on the receding ground plane (lower half, y >= H/2).
        let region_diff = |a: &[u8], b: &[u8]| -> (usize, u64) {
            let mut count = 0usize;
            let mut sum = 0u64;
            for y in (H / 2)..H {
                for x in 0..W {
                    let i = ((y * W + x) * 4) as usize;
                    let d = (a[i] as i32 - b[i] as i32).unsigned_abs()
                        + (a[i + 1] as i32 - b[i + 1] as i32).unsigned_abs()
                        + (a[i + 2] as i32 - b[i + 2] as i32).unsigned_abs();
                    if d > 0 {
                        count += 1;
                        sum += d as u64;
                    }
                }
            }
            (count, sum)
        };
        let (stale_diff_px, stale_diff_sum) = region_diff(&off_px, &stale_px);
        let (live_px, live_sum) = region_diff(&off_px, &aniso16_px);
        let (aniso_px, aniso_sum) = region_diff(&iso_px, &aniso16_px);
        let (iso_off_px, iso_off_sum) = region_diff(&off_px, &iso_px);
        let col64 = |buf: &[u8]| -> Vec<u8> {
            (64..128)
                .step_by(8)
                .map(|y| buf[((y * W + 64) * 4) as usize])
                .collect()
        };
        eprintln!(
            "AF col64 red (y=64..128 step 8): off={:?} 16x={:?} iso={:?}",
            col64(&off_px),
            col64(&aniso16_px),
            col64(&iso_px)
        );
        eprintln!(
            "AF GPU readback ({W}x{H} lower half): stale_without_rebind={stale_diff_px} px (sum {stale_diff_sum}), 16x_vs_off={live_px} px (sum {live_sum}), 16x_vs_iso_trilinear={aniso_px} px (sum {aniso_sum}), iso_vs_off={iso_off_px} px (sum {iso_off_sum})"
        );
        assert!(
            live_px > 500 && live_sum > 20_000,
            "live AF switch 1x -> 16x did not meaningfully change rendered pixels: {live_px} px, sum {live_sum}"
        );
        assert!(
            aniso_px > 500 && aniso_sum > 10_000,
            "16x AF did not differ from isotropic trilinear on oblique plane: {aniso_px} px, sum {aniso_sum}"
        );
    }
}
