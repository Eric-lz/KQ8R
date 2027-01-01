//! Camera-aligned illuminated fog. Each texel stores accumulated
//! linear light in RGB and the fraction of surface light still visible in A.
use super::{MAX_LIGHTS, fog_map::FogMap};
use bevy::{asset::RenderAssetUsages, image::ImageSampler, prelude::*};
use wgpu::util::DeviceExt;

use kq8_core::kq8r_settings::{FogQuality, Kq8rSettings};
use std::sync::Arc;
mod timing;
pub(super) mod wake;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Profile {
    Daventry,
    Swamp,
    CastleD,
    IceWorld,
}

// Virtual sources inside the two vaulted halls, in renderer coordinates.
// Each row is an X/Z centre, height and radius. See castle_probe for clearance.
const VAULTS: [[f32; 4]; 5] = [
    [110., -930., 40., 7.],
    [190., -930., 40., 7.],
    [325., -941., 40., 9.],
    [380., -962., 40., 9.],
    [435., -941., 40., 9.],
];

impl Profile {
    pub(super) fn for_world(name: &str) -> Option<Self> {
        if name.eq_ignore_ascii_case("Daventry") {
            Some(Self::Daventry)
        } else if name.eq_ignore_ascii_case("Swamp") {
            Some(Self::Swamp)
        } else if name.eq_ignore_ascii_case("CastleD") {
            Some(Self::CastleD)
        } else if name.eq_ignore_ascii_case("IceWorld") {
            Some(Self::IceWorld)
        } else {
            None
        }
    }

    // Linear air and mist colours with density multipliers, then water and
    // hollow weights and horizontal wind velocity in Bevy units per second.
    // The final row sets the shaft tint and how much air remains under roofs.
    fn rows(self) -> [[f32; 4]; 4] {
        match self {
            Self::Daventry => [
                [0.036, 0.049, 0.064, 1.0],
                [0.048, 0.065, 0.086, 1.0],
                [0.50, 0.40, 1.34, -0.55],
                [0.024, 0.029, 0.035, 0.0],
            ],
            Self::Swamp => [
                [0.049, 0.064, 0.027, 1.05],
                [0.072, 0.095, 0.042, 1.25],
                [0.95, 0.60, 1.34 * 0.65, -0.55 * 0.65],
                [0.024, 0.029, 0.035, 0.0],
            ],
            // The stock snow emitter already fills the air. Keep pale wisps
            // sparse even in hollows, with no water boost on hazardous ice.
            Self::IceWorld => [
                [0.102, 0.151, 0.185, 0.42],
                [0.140, 0.225, 0.335, 0.38],
                [0.0, 0.15, 2.20, -0.90],
                [0.028, 0.035, 0.042, 0.0],
            ],
            Self::CastleD => [
                [0.018, 0.023, 0.034, 0.75],
                [0.028, 0.036, 0.052, 0.10],
                [0.0, 0.0, 0.25, -0.12],
                [0.105, 0.155, 0.245, 1.0],
            ],
        }
    }
}

const fn size(quality: FogQuality) -> wgpu::Extent3d {
    let (width, height, depth_or_array_layers) = match quality {
        FogQuality::Medium => (160, 90, 64),
        FogQuality::High => (240, 135, 96),
        FogQuality::Ultra => (320, 180, 128),
        FogQuality::Experimental => (480, 270, 160),
        FogQuality::Off => unreachable!(),
    };
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(super) struct Settings {
    quality: FogQuality,
    density: u16,
    ground: bool,
    interactive: bool,
    sun: bool,
    pub(super) local: bool,
}

impl From<&Kq8rSettings> for Settings {
    fn from(s: &Kq8rSettings) -> Self {
        Self {
            quality: s.rt_fog,
            density: s.rt_fog_density,
            ground: s.rt_fog_ground,
            interactive: s.rt_fog_interactive,
            sun: s.rt_fog_sun,
            local: s.rt_fog_local,
        }
    }
}

#[derive(Resource)]
pub(super) struct Launch(pub Settings, pub bool);

pub(super) fn sync(
    launch: Res<Launch>,
    menu: Option<Res<crate::menu_view::MenuView>>,
    display: Option<ResMut<super::DisplayScene>>,
    light: Option<ResMut<crate::object_light::ObjectLight>>,
    terrain: Option<Res<crate::terrain_view::GroundLookup>>,
    device: Res<super::RenderDevice>,
    mut images: ResMut<Assets<Image>>,
    mut ground: ResMut<Assets<crate::ground_haze::GroundMaterial>>,
    mut walls: ResMut<Assets<crate::building_light::BuildingMaterial>>,
    mut objects: ResMut<Assets<crate::object_light::ObjectMaterial>>,
) {
    let (Some(mut display), Some(mut light), Some(terrain)) = (display, light, terrain) else {
        return;
    };
    let mut settings = menu
        .as_ref()
        .map_or(launch.0, |m| Settings::from(&m.kq8r_settings));
    if light.surface_view != Some(4)
        || !light.haze_on
        || !light.haze_buffer.per_pixel()
        || !light.haze_buffer.fog_options().height_fog
    {
        settings = Settings::default();
    }
    let super::DisplayScene {
        profile,
        sunlight,
        fog_buildings,
        fog_pass,
    } = &mut *display;
    let Some(frame) = sunlight else { return };
    if settings == frame.fog_settings {
        return;
    }
    let resize = settings.quality != frame.fog_settings.quality;
    frame.fog_settings = settings;
    frame
        .shared
        .log
        .lock()
        .unwrap()
        .summary(format!("PT: fog settings {settings:?} profile={profile:?}"));
    if !resize {
        return;
    }
    frame.volume = (settings.quality != FogQuality::Off).then(|| {
        // Keep the static cover map across quality changes. Release the source
        // triangles after the first upload and the 3D grid when switched off.
        let pass = fog_pass.get_or_insert_with(|| {
            let map = match profile {
                Profile::IceWorld => FogMap::ice_world(&terrain.0, fog_buildings),
                _ => FogMap::build(&terrain.0, fog_buildings),
            };
            *fog_buildings = Vec::new();
            let mut pass = frame
                .pass
                .with_shadow_tree(|tree| Fog::new(device.wgpu_device(), &map, tree));
            pass.profile = *profile;
            if launch.1 {
                pass.timer = timing::Timer::new(device.wgpu_device());
                if pass.timer.is_none() {
                    frame
                        .shared
                        .log
                        .lock()
                        .unwrap()
                        .summary("PT: fog GPU timestamps unavailable");
                }
            }
            Arc::new(pass)
        });
        (pass.clone(), images.add(Fog::image(settings.quality)))
    });
    let image = frame.volume.as_ref().map(|(_, handle)| handle.clone());
    light.fog_volume = image.clone();
    for (_, m) in ground.iter_mut() {
        m.fog_volume = image.clone();
    }
    for (_, m) in walls.iter_mut() {
        m.fog_volume = image.clone();
    }
    for (_, m) in objects.iter_mut() {
        m.fog_volume = image.clone();
    }
}

#[derive(Default)]
pub(super) struct History {
    camera: Vec<[f32; 4]>,
    revision: u64,
    frames: u64,
    reused: u64,
}

impl History {
    // The caller resets this on grid/world changes. All camera, time and
    // emitter inputs are in the upload, including the active emitter count.
    fn unchanged(&mut self, camera: &[[f32; 4]], revision: u64) -> bool {
        if self.revision == revision && self.camera == camera {
            return true;
        }
        self.revision = revision;
        self.camera.clear();
        self.camera.extend_from_slice(camera);
        false
    }
}

const RANGE: f32 = 18_000.0 / crate::UNITS_PER_METRE; // game units to Bevy units

// Eight camera and sun rows, one control row, four profile rows, nearby mist, vaults, the wake
// and three rows per active emitter. Keep in sync with Camera in fog.wesl.
const NEAR_MIST: usize = 13;
const VAULT_START: usize = NEAR_MIST + 1;
const WAKE_START: usize = VAULT_START + VAULTS.len();
const LIGHT_START: usize = WAKE_START + wake::ROWS;
const ROWS: usize = LIGHT_START + 3 * MAX_LIGHTS;

pub(super) struct Fog {
    pub(super) profile: Profile,
    timer: Option<timing::Timer>,
    pipeline: wgpu::ComputePipeline,
    scene: wgpu::BindGroup,
    camera: wgpu::Buffer,
    terrain: wgpu::Buffer,
    map_info: [f32; 3],
}

impl Fog {
    pub(super) fn image(quality: FogQuality) -> Image {
        let mut image = Image::new_uninit(
            size(quality),
            wgpu::TextureDimension::D3,
            wgpu::TextureFormat::Rgba16Float,
            RenderAssetUsages::default(),
        );
        image.texture_descriptor.usage = wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC;
        image.sampler = ImageSampler::linear();
        image
    }

    pub(super) fn new(device: &wgpu::Device, map: &FogMap, tree: &wgpu::Tlas) -> Self {
        let terrain = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("fog terrain and cover"),
            contents: bytemuck::cast_slice(&map.cells),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let map_info = [map.width as f32, map.height as f32, map.spacing.recip()];
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("volumetric fog"),
            source: wgpu::ShaderSource::Wgsl(include_str!("fog.wesl").into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("integrate fog along camera rays"),
            layout: None,
            module: &shader,
            entry_point: Some("main"),
            compilation_options: default(),
            cache: None,
        });
        let scene = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shared sunlight casters"),
            layout: &pipeline.get_bind_group_layout(1),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: tree.as_binding(),
            }],
        });
        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fog camera"),
            size: size_of::<[[f32; 4]; ROWS]>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            profile: Profile::Daventry,
            timer: None,
            pipeline,
            scene,
            camera,
            terrain,
            map_info,
        }
    }

    pub(super) fn draw(
        &self,
        settings: Settings,
        wake: &wake::Wake,
        history: &mut History,
        revision: u64,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        view: &wgpu::TextureView,
        world_from_clip: Mat4,
        eye: Vec3,
        seconds: f32,
        sun: [[f32; 4]; 2],
        lights: &[[f32; 4]],
    ) -> (usize, Option<String>) {
        let size = size(settings.quality);
        let mut camera = [[0.0; 4]; ROWS];
        camera[..4].copy_from_slice(&world_from_clip.to_cols_array_2d());
        camera[4] = eye.extend(RANGE).to_array();
        camera[5][..3].copy_from_slice(&self.map_info);
        camera[5][3] = seconds;
        if settings.sun {
            camera[6..8].copy_from_slice(&sun);
        }
        let lights = if settings.local { lights } else { &[] };
        // Reject lights whose sphere cannot reach even the farthest fog
        // slice. A light behind the eye can still illuminate visible mist.
        let mut end = LIGHT_START;
        for light in lights.chunks_exact(3).take(MAX_LIGHTS) {
            let [x, y, z, _] = light[0];
            let reach = light[2][0];
            if eye.distance_squared(Vec3::new(x, y, z)) < (RANGE + reach).powi(2) {
                camera[end..end + 3].copy_from_slice(light);
                end += 3;
            }
        }
        let nearby = (end - LIGHT_START) / 3;
        let segments = if settings.interactive && settings.ground {
            wake.pack(&mut camera[WAKE_START..LIGHT_START])
        } else {
            0
        };
        camera[8] = [
            nearby as f32,
            settings.density as f32 / 100.,
            settings.ground as u8 as f32,
            segments as f32,
        ];
        camera[9..NEAR_MIST].copy_from_slice(&self.profile.rows());
        if self.profile == Profile::IceWorld {
            // Extra low mist over snow, fading out beyond the chase camera.
            camera[NEAR_MIST] = [2.5, 55., 85., 0.];
        }
        if self.profile == Profile::CastleD {
            camera[VAULT_START..WAKE_START].copy_from_slice(&VAULTS);
        }
        history.frames += 1;
        let n = history.frames;
        if self.timer.is_none() && history.unchanged(&camera[..end], revision) {
            history.reused += 1;
            return (
                nearby,
                (n == 62).then(|| format!("reused={}/62", history.reused)),
            );
        }
        queue.write_buffer(&self.camera, 0, bytemuck::cast_slice(&camera[..end]));

        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fog camera and volume"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.camera.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.terrain.as_entire_binding(),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&default());
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("volumetric fog"),
                timestamp_writes: self.timer.as_ref().and_then(|t| t.writes(n)),
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.set_bind_group(1, &self.scene, &[]);
            pass.dispatch_workgroups(size.width.div_ceil(8), size.height.div_ceil(8), 1);
        }
        queue.submit([encoder.finish()]);
        let report = if let Some(timer) = &self.timer {
            timer.report(device, queue, n)
        } else {
            (n == 62).then(|| format!("reused={}/62", history.reused))
        };
        (nearby, report)
    }
}

#[cfg(test)]
mod tests;
