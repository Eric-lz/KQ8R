//! Models lit by the world's ambient light and suns (M1 step 5b,
//! docs/DESIGN.md; rules: docs/behaviour/object-lighting.md, rule numbers
//! are that note's). See docs/provenance/README.md.
//!
//! Every model (placed objects, animated objects, doors and chests, items,
//! particles, Connor, the `--model` view) is drawn with `ObjectMaterial`.
//! The light is worked out on the graphics card (`object_light.wesl`), per
//! corner, from the corner's normal turned into world space with the
//! object's own rotation (rules 4, 5, 7, 9). This way copies of one mesh
//! that face different ways, and objects that turn, are all lit right.
//!
//! - The lights are the files the world's `swtohwlt.cs` loads (rule 1),
//!   read by `load::load_object_lights`.
//! - Lighting kind per material (rule 7): smooth, flat (all three corners
//!   carry the first corner's normal, see `model_mesh`), none. A material
//!   whose shading bits the note doesn't cover: none (STAND-IN; no model
//!   material in the data has them).
//! - The per-object "unlit" switch is treated as always off (rule 10).
//! - STAND-IN (as the ground, M1 4c): the multiply is on the colour as shown
//!   on screen; the shader turns the light into Bevy's linear colour space.
//! - F7 (`light_view`) changes the mode of every object material too:
//!   x1 (the note), x2 (doubled, capped; for comparison), off (full bright).
//! - Haze (M1 step 6, rules 19-23): per object, from the camera's distance
//!   to the object's position, in the shader; F8 switches it on and off.
//!   Objects with their own `b_hazeSolid` / `hazeMultiplier` get their own
//!   material copy (`for_object`).
//! - Particles (M1 6g, rule 30): one haze per emitter, from the emitter's
//!   location (`haze_from`, set by `effects_view`).
//! - Objects far from Connor are switched off by `draw_distance` (M1 6h,
//!   rules 34-40), not here.
//! - Fog over the ground and the background (M1 step 6b, STAND-IN from the
//!   user's check, Q68): Bevy's distance fog on every 3D camera (linear,
//!   haze start to end, haze colour), and the clear colour = the haze
//!   colour; `sync_fog`. F8 switches it with the rest.
//! - Point lights (rule 24, M1 7c): the scene's light list
//!   (`scene_lights`) is a storage buffer every material shares; each
//!   vertex carries its model part's ball (`ATTRIBUTE_PART_BALL`).
//! - Brightness (`setBrightness`, rules 17 & 32): scales final screen RGB
//!   (including haze and sky background) by `0.3 + 1.4 * value / 100`
//!   (`50` -> `1.0`), preserving hue when any channel exceeds `1.0`, via the
//!   shared [`HazeBuffer`].

use bevy::asset::embedded_asset;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::pbr::{Material, MaterialPlugin};
use bevy::prelude::*;
use bevy::mesh::{MeshVertexAttribute, MeshVertexBufferLayoutRef, VertexFormat};
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::render::render_resource::{
    AsBindGroup, Extent3d, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError, TextureDimension, TextureFormat,
};
use bevy::render::storage::ShaderBuffer;
use bevy::asset::RenderAssetUsages;
use bevy::shader::{ShaderDefVal, ShaderRef};
use std::time::Instant;

use kq8_core::kq8r_settings::{AtmosphericFog, DrawDistance, GameMode, Kq8rSettings};
use kq8_data::haze::{Haze, Hazed};
use kq8_data::lights::Lights;
use kq8_data::Lighting;

use crate::light_view::LightMode;
use crate::load::{Look, Shading};
use crate::{Shared, UNITS_PER_METRE};

const SHADER: &str = concat!("embedded://", env!("CARGO_CRATE_NAME"), "/object_light.wesl");

/// Suns the shader takes; more are left out and logged (the data has one
/// per world).
pub const MAX_SUNS: usize = 4;

/// The material's settings, as the shader reads them (`Settings` in
/// `object_light.wesl`).
#[derive(Debug, Clone, Copy, ShaderType)]
pub struct Settings {
    /// Linear colour (white for textures); alpha = opacity.
    pub base_colour: Vec4,
    pub ambient: Vec4,
    /// Suns: colour (w unused) and aim in Bevy's world space (rule 5).
    pub sun_colour: [Vec4; MAX_SUNS],
    /// In Bevy's world space, not unit length (rule 5).
    pub sun_aim: [Vec4; MAX_SUNS],
    pub sun_count: u32,
    /// 0 none, 1 flat, 2 smooth.
    pub lighting: u32,
    /// 0 x1, 1 x2, 2 off.
    pub mode: u32,
    pub textured: u32,
    /// Material flag 0x10000 (rule 20).
    pub haze_halved: u32,
    /// The object's `b_hazeSolid` (rule 21).
    pub haze_solid: u32,
    /// The object's `hazeMultiplier` (rule 22).
    pub haze_multiplier: f32,
    /// Game units per Bevy unit (distances in the shader are in Bevy's).
    pub game_units: f32,
    /// Particles (rule 30): xyz = their emitter's location in Bevy's world
    /// space, w = 1: the haze is measured from there instead of from the
    /// drawn part's own position (w = 0).
    pub haze_from: Vec4,
    /// 1 = texture pixels with alpha below one half are holes (Connor
    /// while Invisible runs, `potions.md` rule 29; M5 5g-6).
    pub cutout: u32,
    pub scenery: u32,
    /// Row zero is Connor. Other characters get separate rows on spawn.
    pub model_row: u32,
    /// Connor only. Steel response and warm metal response, respectively.
    pub metal: Vec2,
    /// Shine, roughness multiplier, scale tilt and painted base weight.
    pub plate_tuning: Vec4,
}

/// Each corner's model part ball (rule 24): centre in model space (Bevy
/// units), w = radius in game units (`Triangle::part_ball`).
pub const ATTRIBUTE_PART_BALL: MeshVertexAttribute = MeshVertexAttribute::new("Part_Ball", 0x4B51_3807, VertexFormat::Float32x4);

/// Dense index of this position and normal within a static model part.
pub const ATTRIBUTE_RECEIVER: MeshVertexAttribute = MeshVertexAttribute::new("Receiver", 0x4B51_3810, VertexFormat::Uint32);

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
#[bind_group_data(ObjectKey)]
pub struct ObjectMaterial {
    #[cfg(feature = "path-tracing")]
    pub solid_texture: bool,
    #[uniform(0)]
    pub settings: Settings,
    #[texture(1)]
    #[sampler(2)]
    pub texture: Option<Handle<Image>>,
    /// The scene's lights (`scene_lights`), shared by every material.
    #[storage(3, read_only)]
    pub scene_lights: Handle<ShaderBuffer>,
    pub alpha_mode: AlphaMode,
    /// The world's animations on the graphics card (`anim_gpu`, step 4),
    /// shared by every material; read only by animated ones.
    #[storage(4, read_only)]
    pub anim_points: Handle<ShaderBuffer>,
    #[storage(5, read_only)]
    pub anim_normals: Handle<ShaderBuffer>,
    #[storage(6, read_only)]
    pub anim_nodes: Handle<ShaderBuffer>,
    /// Smooth joins (J-2): the join records.
    #[storage(7, read_only)]
    pub anim_joins: Handle<ShaderBuffer>,
    /// Shared haze parameters (`HazeBuffer`), bound by objects, ground, and buildings.
    #[storage(8, read_only)]
    pub haze_params: Handle<ShaderBuffer>,
    #[texture(9, filterable = false)]
    pub model_light: Option<Handle<Image>>,
    #[texture(10)]
    pub plate_map: Option<Handle<Image>>,
    #[texture(11, dimension = "3d")]
    #[sampler(12)]
    pub fog_volume: Option<Handle<Image>>,
    /// Drawn from the animation buffers (a topology mesh and a `MeshTag`)
    /// instead of a finished mesh.
    pub animated: bool,
}

/// What picks the pipeline: animated or not.
#[derive(Eq, PartialEq, Hash, Copy, Clone)]
pub struct ObjectKey {
    animated: bool,
    plate: bool,
}

impl From<&ObjectMaterial> for ObjectKey {
    fn from(m: &ObjectMaterial) -> Self {
        ObjectKey { animated: m.animated, plate: m.plate_map.is_some() }
    }
}

/// Applies a pure-black `(0, 0, 0)` colour-key cutout to `mat`'s texture
/// (e.g. IceWorld dragon `chains.bmp`, `fighting.md` 7c / `models-and-textures.md` `0x1000`),
/// caching the converted `Image` handle in `cache` so repeated materials share one GPU image.
/// Returns the number of pixels zeroed on first conversion (0 on cache hits).
pub fn apply_black_cutout(
    mat: &mut ObjectMaterial,
    images: &mut Assets<Image>,
    cache: &mut Option<Handle<Image>>,
) -> usize {
    let mut zeroed_px = 0usize;
    if cache.is_none() {
        if let Some(orig) = mat.texture.as_ref().and_then(|th| images.get(th)).cloned() {
            let mut img = orig;
            let base_len = (img.texture_descriptor.size.width as usize)
                .checked_mul(img.texture_descriptor.size.height as usize)
                .and_then(|px| px.checked_mul(4));
            if let Some(data) = img.data.as_mut() {
                // Keep only mip level 0 so downsampled mips cannot blend pure-black
                // colour-key pixels with adjacent opaque pixels and cause fringe bleeding.
                if let Some(len) = base_len {
                    if data.len() > len {
                        data.truncate(len);
                    }
                }
                for px in data.chunks_exact_mut(4) {
                    if px[0] == 0 && px[1] == 0 && px[2] == 0 {
                        px[3] = 0;
                        zeroed_px += 1;
                    }
                }
            }
            img.texture_descriptor.mip_level_count = 1;
            img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
                address_mode_u: ImageAddressMode::Repeat,
                address_mode_v: ImageAddressMode::Repeat,
                mag_filter: ImageFilterMode::Nearest,
                min_filter: ImageFilterMode::Nearest,
                mipmap_filter: ImageFilterMode::Nearest,
                ..default()
            });
            *cache = Some(images.add(img));
        }
    }
    if let Some(cut) = cache {
        mat.texture = Some(cut.clone());
    }
    mat.settings.cutout = 1;
    // models-and-textures.md 0x1000: colour key forces lighting to none.
    mat.settings.lighting = 0;
    zeroed_px
}

/// An animated copy of `material` (step 4).
pub fn animated(material: &ObjectMaterial) -> ObjectMaterial {
    ObjectMaterial { animated: true, ..material.clone() }
}

#[cfg(feature = "path-tracing")]
impl ObjectMaterial {
    pub fn casts_prop_shadow(&self) -> bool {
        self.solid_texture && self.settings.cutout == 0 && self.settings.lighting != 0
            && self.settings.haze_from.w == 0. && self.settings.base_colour.w >= 1.
            && self.alpha_mode == AlphaMode::Opaque
    }
}

impl Material for ObjectMaterial {
    fn vertex_shader() -> ShaderRef {
        SHADER.into()
    }

    fn fragment_shader() -> ShaderRef {
        SHADER.into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        self.alpha_mode
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }

    /// Position, normal, texture place and the part's ball (rule 24); an
    /// animated material (step 4): texture place and the corner's point
    /// numbers, the rest from the animation buffers.
    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let animated = key.bind_group_data.animated;
        let packed = !animated && layout.0.contains(ATTRIBUTE_RECEIVER);
        descriptor.vertex.shader_defs.push(ShaderDefVal::Bool("PACKED_PROP".into(), packed));
        if let Some(f) = descriptor.fragment.as_mut() {
            f.shader_defs.push(ShaderDefVal::Bool("PACKED_PROP".into(), packed));
        }
        let vertex_layout = if animated {
            layout.0.get_layout(&[Mesh::ATTRIBUTE_UV_0.at_shader_location(2), crate::anim_gpu::ATTRIBUTE_ANIM_CORNER.at_shader_location(9)])?
        } else {
            let mut attributes = vec![
                Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
                Mesh::ATTRIBUTE_NORMAL.at_shader_location(1),
                Mesh::ATTRIBUTE_UV_0.at_shader_location(2),
                ATTRIBUTE_PART_BALL.at_shader_location(8),
            ];
            if packed { attributes.push(ATTRIBUTE_RECEIVER.at_shader_location(10)); }
            layout.0.get_layout(&attributes)?
        };
        descriptor.vertex.buffers = vec![vertex_layout];
        let def = ShaderDefVal::Bool("ANIMATED".into(), animated);
        let plate = ShaderDefVal::Bool("PLATE".into(), key.bind_group_data.plate);
        descriptor.vertex.shader_defs.push(plate.clone());
        descriptor.vertex.shader_defs.push(def.clone());
        if let Some(f) = descriptor.fragment.as_mut() {
            f.shader_defs.push(plate);
            f.shader_defs.push(def);
        }
        // objects.md "See-through objects (Q14)" rule 5, crystal-dragon.md rule 14 (Q222):
        // both Glide and Direct3D keep depth-buffer writes enabled for translucent
        // (translucency < 256) 3D models so closer parts occlude back parts.
        if let Some(ds) = descriptor.depth_stencil.as_mut() {
            ds.depth_write_enabled = Some(true);
        }
        Ok(())
    }
}

/// Scales a screen (sRGB 0..1) colour by the brightness factor while
/// preserving hue when any channel exceeds 1.0 (`object-lighting.md` rule 17).
pub fn scale_screen_colour(c: [f32; 3], factor: f32) -> [f32; 3] {
    if (factor - 1.0).abs() < 1e-4 {
        return c;
    }
    let mut s = [c[0].max(0.0) * factor, c[1].max(0.0) * factor, c[2].max(0.0) * factor];
    let peak = s[0].max(s[1]).max(s[2]);
    if peak > 1.0 {
        s[0] /= peak;
        s[1] /= peak;
        s[2] /= peak;
    }
    s
}

/// Per-world atmospheric fog tuning for Enhanced mode.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AtmosphereProfile {
    pub curve_power: f32,
    pub height_fog: f32,
    pub scenery_end_scale: f32,
    pub scenery_limit_scale: f32,
}

impl Default for AtmosphereProfile {
    fn default() -> Self {
        Self::DAVENTRY
    }
}

impl AtmosphereProfile {
    const DAVENTRY: Self = Self {
        curve_power: 1.25,
        height_fog: 0.48,
        scenery_end_scale: 1.25,
        scenery_limit_scale: 1.30,
    };

    pub fn for_world(world_name: &str) -> Self {
        match world_name.to_ascii_lowercase().as_str() {
            "daventry" | "castled" => Self::DAVENTRY,
            "swamp" => Self {
                curve_power: 0.85,
                height_fog: 0.68,
                scenery_end_scale: 1.25,
                scenery_limit_scale: 1.30,
            },
            "deadcity" => Self {
                curve_power: 1.0,
                height_fog: 0.42,
                scenery_end_scale: 1.25,
                scenery_limit_scale: 1.30,
            },
            "barren" => Self {
                curve_power: 1.10,
                height_fog: 0.38,
                scenery_end_scale: 1.25,
                scenery_limit_scale: 1.30,
            },
            "iceworld" | "snowexit" => Self {
                curve_power: 1.20,
                height_fog: 0.42,
                scenery_end_scale: 1.25,
                scenery_limit_scale: 1.30,
            },
            "gnome" | "temple1" | "temple2" | "temple3" | "temple4" => Self {
                curve_power: 1.0,
                height_fog: 0.0,
                scenery_end_scale: 0.85,
                scenery_limit_scale: 1.0,
            },
            _ => Self::DAVENTRY,
        }
    }
}

/// Only scenery uses this camera range. Keep the live script-controlled
/// distances intact for activity, sounds, items, characters and effects.
pub fn scenery_limit_for(haze: &Haze, profile: AtmosphereProfile, fog: FogOptions) -> f32 {
    if fog.atmospheric_fog != AtmosphericFog::Enhanced || profile.scenery_limit_scale <= 1.0 {
        haze.visible
    } else {
        haze.visible * fog.draw_distance.limit_scale()
    }
}

pub fn model_end_for(haze: &Haze, profile: AtmosphereProfile, fog: FogOptions) -> f32 {
    if fog.atmospheric_fog != AtmosphericFog::Enhanced || profile.scenery_limit_scale <= 1.0 {
        haze.end
    } else {
        (haze.visible * 0.96).max(haze.end)
    }
}

pub fn scenery_end_for(haze: &Haze, profile: AtmosphereProfile, fog: FogOptions) -> f32 {
    if fog.atmospheric_fog != AtmosphericFog::Enhanced || profile.scenery_limit_scale <= 1.0 {
        haze.end
    } else {
        (haze.visible * fog.draw_distance.end_scale()).max(haze.end)
    }
}

/// Live Enhanced fog preferences stored on [`HazeBuffer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FogOptions {
    pub atmospheric_fog: AtmosphericFog,
    pub draw_distance: DrawDistance,
    pub height_fog: bool,
}

impl Default for FogOptions {
    fn default() -> Self {
        Self {
            atmospheric_fog: AtmosphericFog::Enhanced,
            draw_distance: DrawDistance::P130,
            height_fog: true,
        }
    }
}

#[cfg(test)]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
fn atmospheric_haze_amount(d: f32, haze_start: f32, haze_end: f32, dy: f32, profile: AtmosphereProfile) -> f32 {
    let slope = 1.0 / (haze_end - haze_start).max(0.001);
    let t = ((d - haze_start) * slope).clamp(0.0, 1.0);
    let curve = profile.curve_power.max(0.01);
    let p = if t > 0.0 { t.powf(curve) } else { 0.0 };
    let base_h = smoothstep(0.0, 1.0, p);
    let hf = profile.height_fog;
    let mist_start = haze_start * 0.35;
    let mist_end = (haze_start * 1.05).max(mist_start + 1.0);
    let mist_dist = smoothstep(mist_start, mist_end, d);
    let ground_mask = 1.0 - smoothstep(-1800.0, -100.0, dy);
    let roof_mask = smoothstep(-400.0, 1400.0, dy);
    let mid_bell = base_h * (1.0 - base_h) * 4.0;
    let h_cleared = (base_h - roof_mask * (hf * 0.65) * mid_bell).clamp(0.0, 1.0);
    let early_mist = mist_dist * ground_mask * (hf * 0.55).min(0.50);
    (h_cleared + early_mist * (1.0 - h_cleared)).clamp(0.0, 1.0)
}

/// Shared 80-byte GPU buffer holding the live haze distances, colour, F8
/// toggle, brightness factor, sky colour, and per-world atmosphere tuning for
/// every object, ground, and building material so `KQHazer` ramps, `setHaze`,
/// and the Graphics brightness slider update in O(1).
#[derive(Resource, Clone, Default)]
pub struct HazeBuffer {
    pub handle: Handle<ShaderBuffer>,
    // Travel, reloads, brightness changes and scripted haze reuse this launch mode.
    mode: GameMode,
    atmosphere: AtmosphereProfile,
    fog: FogOptions,
    volume_active: bool,
}

impl HazeBuffer {
    pub fn is_enhanced_launch(&self) -> bool {
        self.mode.is_enhanced()
    }

    pub fn per_pixel(&self) -> bool {
        self.mode.is_enhanced() && self.fog.atmospheric_fog == AtmosphericFog::Enhanced
    }

    pub fn atmosphere(&self) -> AtmosphereProfile {
        self.atmosphere
    }

    pub fn fog_options(&self) -> FogOptions {
        self.fog
    }

    pub fn set_world(&mut self, world_name: &str) {
        self.atmosphere = AtmosphereProfile::for_world(world_name);
    }

    /// Applies the user's Enhanced fog settings. In Original mode all three
    /// controls stay disabled for the entire session and this returns `false`.
    pub fn apply_settings(&mut self, settings: &Kq8rSettings) -> bool {
        if !self.mode.is_enhanced() {
            self.fog = FogOptions {
                atmospheric_fog: AtmosphericFog::Original,
                draw_distance: DrawDistance::P100,
                height_fog: false,
            };
            return false;
        }
        let next = FogOptions {
            atmospheric_fog: settings.atmospheric_fog,
            draw_distance: settings.draw_distance,
            height_fog: settings.height_fog,
        };
        if self.fog == next {
            return false;
        }
        self.fog = next;
        true
    }

    pub fn scenery_limit(&self, haze: &Haze) -> f32 {
        scenery_limit_for(haze, self.atmosphere, self.fog)
    }

    pub fn model_end(&self, haze: &Haze) -> f32 {
        model_end_for(haze, self.atmosphere, self.fog)
    }

    pub fn scenery_end(&self, haze: &Haze) -> f32 {
        scenery_end_for(haze, self.atmosphere, self.fog)
    }
}

/// All three materials share the object fog interval in Enhanced. Outdoor
/// worlds extend non-scenery objects toward the visibility limit (`0.96 * visible`)
/// so small props do not turn hazy far earlier than surrounding terrain and buildings.
/// Zero selects the original material-specific calculations in the shaders.
fn pixel_slope(haze: &Haze, active: bool, profile: AtmosphereProfile, fog: FogOptions) -> f32 {
    if active {
        1.0 / (model_end_for(haze, profile, fog) - haze.start).max(0.001)
    } else {
        0.0
    }
}

/// The first two rows retain the original world settings. The third holds
/// brightness, ordinary slope, scenery slope and scenery limit. The fourth
/// row lets the last part of the fade meet a differently coloured sky. The
/// fifth row carries the Enhanced curve power, height-fog strength and live volume flag.
fn haze_buffer_data(
    mode: GameMode,
    haze: &Haze,
    haze_on: bool,
    brightness: f32,
    profile: AtmosphereProfile,
    fog: FogOptions,
    volume_active: bool,
) -> Vec<[f32; 4]> {
    let active = mode.is_enhanced() && fog.atmospheric_fog == AtmosphericFog::Enhanced;
    let (slope, limit, atmosphere) = if active {
        let hf = if fog.height_fog { profile.height_fog } else { 0.0 };
        let volume = if volume_active && haze_on && hf > 0.0 { 1.0 } else { 0.0 };
        (
            1.0 / (scenery_end_for(haze, profile, fog) - haze.start).max(0.001),
            scenery_limit_for(haze, profile, fog),
            [profile.curve_power, hf, volume, 0.0],
        )
    } else {
        (0.0, 0.0, [1.0, 0.0, 0.0, 0.0])
    };
    vec![
        [haze.start, haze.end, haze.ground_start(), haze.visible],
        [haze.colour[0], haze.colour[1], haze.colour[2], if haze_on { 1.0 } else { 0.0 }],
        [brightness, pixel_slope(haze, active, profile, fog), slope, limit],
        [haze.background[0], haze.background[1], haze.background[2], 0.0],
        atmosphere,
    ]
}

/// Builds a [`ShaderBuffer`] from the current haze, brightness, and atmosphere state.
fn haze_buffer(
    buffer: &HazeBuffer,
    haze: &Haze,
    haze_on: bool,
    brightness: f32,
) -> ShaderBuffer {
    ShaderBuffer::new(
        haze_buffer_data(buffer.mode, haze, haze_on, brightness, buffer.atmosphere, buffer.fog, buffer.volume_active),
        RenderAssetUsages::default(),
    )
}

/// Rewrites the shared GPU [`HazeBuffer`] in O(1) without touching materials.
pub fn write_haze_buffer(buffers: &mut Assets<ShaderBuffer>, buffer: &HazeBuffer, haze: &Haze, haze_on: bool, brightness: f32) {
    if let Some(mut b) = buffers.get_mut(&buffer.handle) {
        *b = haze_buffer(buffer, haze, haze_on, brightness);
    }
}

/// Live-syncs the Enhancements fog controls (`atmospheric_fog`, `draw_distance`,
/// `height_fog`) into `HazeBuffer`, `ObjectLight`, and each 3D camera's far plane.
/// No-op in `--original` mode.
pub fn sync_fog_settings(
    menu: Option<Res<crate::menu_view::MenuView>>,
    mut haze_res: ResMut<HazeBuffer>,
    light: Option<ResMut<ObjectLight>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut cameras: Query<&mut Projection, With<Camera3d>>,
    shared: Res<Shared>,
) {
    if !haze_res.is_enhanced_launch() {
        return;
    }
    let Some(mut light) = light else { return };
    let settings_changed = menu.is_some_and(|menu| haze_res.apply_settings(&menu.kq8r_settings));
    let volume_active = light.surface_view == Some(4) && light.fog_volume.is_some();
    if !settings_changed && haze_res.volume_active == volume_active {
        return;
    }
    haze_res.volume_active = volume_active;
    let haze_buf = haze_res.clone();
    light.haze_buffer = haze_buf.clone();
    write_haze_buffer(&mut buffers, &haze_buf, &light.haze, light.haze_on, light.brightness);
    if !settings_changed {
        return;
    }
    let min_far = haze_buf.scenery_limit(&light.haze) / UNITS_PER_METRE + 1.0;
    for mut proj in &mut cameras {
        if let Projection::Perspective(p) = proj.as_mut() {
            if p.far < min_far {
                p.far = min_far;
            }
        }
    }
    let fog = haze_buf.fog_options();
    shared.log.lock().unwrap().summary(format!(
        "fog settings: mode={}, draw_distance={}, height_fog={}, scenery full {:.0}, scenery limit {:.0}",
        fog.atmospheric_fog.label(),
        fog.draw_distance.label(),
        if fog.height_fog { "On" } else { "Off" },
        haze_buf.scenery_end(&light.haze),
        haze_buf.scenery_limit(&light.haze),
    ));
}

/// Registers the shader and the material, and the scene's light list
/// (M1 7c) plus shared haze buffer (`HazeBuffer`) that materials share.
pub fn add(app: &mut App, mode: GameMode) {
    bevy::shader::load_shader_library!(app, "pt_reconstruction.wesl");
    embedded_asset!(app, "object_light.wesl");
    app.add_plugins(MaterialPlugin::<ObjectMaterial>::default());
    let (haze, haze_on, brightness) = {
        let light = app.world().resource::<ObjectLight>();
        (light.haze, light.haze_on, light.brightness)
    };
    let mut buffers = app.world_mut().resource_mut::<Assets<ShaderBuffer>>();
    let buffer = buffers.add(crate::scene_lights::empty_buffer());
    let atmosphere = AtmosphereProfile::default();
    let fog = if mode.is_enhanced() {
        FogOptions::default()
    } else {
        FogOptions {
            atmospheric_fog: AtmosphericFog::Original,
            draw_distance: DrawDistance::P100,
            height_fog: false,
        }
    };
    let mut haze_buf = HazeBuffer {
        handle: Handle::default(),
        mode,
        atmosphere,
        fog,
        volume_active: false,
    };
    haze_buf.handle = buffers.add(haze_buffer(&haze_buf, &haze, haze_on, brightness));
    let anim = crate::anim_gpu::AnimBuffers::new(&mut buffers);
    {
        let mut light = app.world_mut().resource_mut::<ObjectLight>();
        light.scene_lights = buffer.clone();
        light.haze_buffer = haze_buf.clone();
        light.anim = Some(anim.clone());
    }
    app.insert_resource(haze_buf);
    app.insert_resource(anim);
    app.insert_resource(crate::scene_lights::SceneLights::new(buffer))
        .init_resource::<crate::scene_lights::LightsGroup>()
        .init_resource::<crate::scene_lights::GroundLights>();
}

fn mode_code(mode: LightMode) -> u32 {
    match mode {
        LightMode::X1 => 0,
        LightMode::X2 => 1,
        LightMode::Off => 2,
    }
}

fn lighting_code(lighting: Lighting) -> u32 {
    match lighting {
        Lighting::None => 0,
        Lighting::Flat => 1,
        Lighting::Smooth => 2,
    }
}

/// Game direction (Z up) -> Bevy direction (Y up), length kept.
fn direction_to_bevy(v: [f32; 3]) -> Vec3 {
    Vec3::new(v[0], v[2], -v[1])
}

/// The world's lights, haze, and the current modes.
#[derive(Resource)]
pub struct ObjectLight {
    pub lights: Lights,
    pub mode: LightMode,
    pub haze: Haze,
    /// F8 / `--haze`.
    pub haze_on: bool,
    /// Screen brightness factor (`0.3..=1.7`, default `1.0` for `setBrightness 50`).
    pub brightness: f32,
    /// None outside diagnostics. Zero compares with normal lighting.
    pub surface_view: Option<u32>,
    /// Weight of the authored wall lighting in live traced mode.
    pub baked_wall_weight: f32,
    pub sun_image: Option<Handle<Image>>,
    pub sun_geometry: Option<Handle<Image>>,
    pub fog_volume: Option<Handle<Image>>,
    pub model_light: Option<Handle<Image>>,
    /// The scene's light list (M1 7c), set by `add`.
    pub scene_lights: Handle<ShaderBuffer>,
    /// Shared sun depth image and projection for ground and buildings.
    pub shadows: crate::shadow_map::Bindings,
    /// Shared GPU haze parameters (`HazeBuffer`), set by `add`.
    pub haze_buffer: HazeBuffer,
    /// The animation buffers (step 4), set by `add`.
    pub anim: Option<crate::anim_gpu::AnimBuffers>,
    /// One image per texture (name and size) for this world's object
    /// materials (Daventry: 264 textures, not 3,020 images; 2026-10-23).
    images: std::sync::Mutex<std::collections::HashMap<(String, u32, u32), Handle<Image>>>,
}

impl ObjectLight {
    pub fn new(lights: Lights, mode: LightMode, haze: Haze, haze_on: bool) -> Self {
        ObjectLight {
            lights,
            mode,
            haze,
            haze_on,
            brightness: 1.0,
            surface_view: None,
            baked_wall_weight: 0.,
            sun_image: None,
            sun_geometry: None,
            fog_volume: None,
            model_light: None,
            scene_lights: Handle::default(),
            shadows: default(),
            haze_buffer: HazeBuffer::default(),
            anim: None,
            images: Default::default(),
        }
    }

    fn settings(&self, base_colour: Vec4, shading: Shading, textured: bool) -> Settings {
        let mut sun_colour = [Vec4::ZERO; MAX_SUNS];
        let mut sun_aim = [Vec4::ZERO; MAX_SUNS];
        for (k, sun) in self.lights.suns.iter().take(MAX_SUNS).enumerate() {
            sun_colour[k] = Vec3::from(sun.colour).extend(0.0);
            sun_aim[k] = direction_to_bevy(sun.aim).extend(0.0);
        }
        Settings {
            base_colour,
            ambient: Vec3::from(self.lights.ambient).extend(0.0),
            sun_colour,
            sun_aim,
            sun_count: self.lights.suns.len().min(MAX_SUNS) as u32,
            lighting: lighting_code(shading.lighting),
            mode: mode_code(self.mode),
            textured: u32::from(textured),
            haze_halved: u32::from(shading.haze_halved),
            haze_solid: 0,
            haze_multiplier: 1.0,
            game_units: UNITS_PER_METRE,
            haze_from: Vec4::ZERO,
            cutout: 0,
            scenery: 0,
            model_row: 0,
            metal: Vec2::ZERO,
            plate_tuning: Vec4::ONE,
        }
    }

    /// The light the shader gives a corner with this **unit** normal in
    /// Bevy's world space, before the mode (for the log and tests; same
    /// rules as the shader).
    pub fn corner_light(&self, bevy_normal: Vec3) -> [f32; 3] {
        // Back to game space: Bevy (x, y, z) = game (x, z, -y).
        self.lights.corner_light([bevy_normal.x, -bevy_normal.z, bevy_normal.y])
    }
}

/// For the log ("How to check"): minimum, mean and maximum light (red
/// channel, mode left out) over smooth corners whose normals (Bevy model
/// space) are turned by the object's `rotation`; the shader's rules,
/// worked out on the CPU.
pub fn light_stats(light: &ObjectLight, normals: &[Vec3], rotation: Quat) -> Option<String> {
    let values: Vec<f32> = normals
        .iter()
        .filter(|n| n.length_squared() > 0.0)
        .map(|n| light.corner_light((rotation * *n).normalize())[0])
        .collect();
    let (min, max) = values.iter().fold((f32::MAX, f32::MIN), |(a, b), &v| (a.min(v), b.max(v)));
    (!values.is_empty()).then(|| {
        format!("min {min:.3} mean {:.3} max {max:.3} over {} smooth corners", values.iter().sum::<f32>() / values.len() as f32, values.len())
    })
}

/// Bevy-space normals of a group's corners when it is lit smooth (else
/// none), for `light_stats`.
pub fn smooth_normals(triangles: &[kq8_data::shape::Triangle], lighting: Lighting) -> Vec<Vec3> {
    if lighting != Lighting::Smooth {
        return Vec::new();
    }
    triangles.iter().flat_map(|t| t.normals).map(direction_to_bevy).collect()
}

fn srgb_to_linear_lut() -> &'static [f32; 256] {
    static LUT: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    LUT.get_or_init(|| {
        std::array::from_fn(|i| {
            let c = i as f32 / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        })
    })
}

fn linear_to_srgb_u8(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Computes the `(width, height)` dimensions of every mip level from level 0 down to `1x1`,
/// matching wgpu's `max(w / 2, 1)` / `max(h / 2, 1)` rule.
pub(crate) fn mip_chain_dimensions(width: u32, height: u32) -> Vec<(u32, u32)> {
    if width == 0 || height == 0 {
        return Vec::new();
    }
    let mut dims = vec![(width, height)];
    let (mut w, mut h) = (width, height);
    while w > 1 || h > 1 {
        w = (w / 2).max(1);
        h = (h / 2).max(1);
        dims.push((w, h));
    }
    dims
}

/// Generates a full tightly-packed RGBA8 sRGB mipmap chain down to `1x1`.
/// RGB channels are box-averaged in linear light; alpha is averaged linearly.
/// Odd dimensions > 1 fold the trailing row/column into the last destination texel
/// so no edge pixels are dropped.
fn generate_rgba8_srgb_mipmaps(width: u32, height: u32, mut data: Vec<u8>) -> (Vec<u8>, u32) {
    let base_len = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4));
    if width == 0 || height == 0 || base_len != Some(data.len()) || (width == 1 && height == 1) {
        return (data, 1);
    }

    let dims = mip_chain_dimensions(width, height);
    let total_bytes: usize = dims
        .iter()
        .map(|&(w, h)| (w as usize) * (h as usize) * 4)
        .sum();
    data.reserve(total_bytes - data.len());

    let lut = srgb_to_linear_lut();
    let mut prev_offset = 0usize;
    let mut prev_w = width;
    let mut prev_h = height;

    for &(nw, nh) in &dims[1..] {
        let prev_len = (prev_w as usize) * (prev_h as usize) * 4;
        let next_len = (nw as usize) * (nh as usize) * 4;
        let next_offset = data.len();
        data.resize(next_offset + next_len, 0);

        let (src_region, dst_region) = data.split_at_mut(next_offset);
        let src = &src_region[prev_offset..prev_offset + prev_len];
        let dst = &mut dst_region[..next_len];

        let pw = prev_w as usize;
        let ph = prev_h as usize;
        let odd_w = pw > 1 && pw % 2 == 1;
        let odd_h = ph > 1 && ph % 2 == 1;

        for dy in 0..(nh as usize) {
            let y0 = dy * 2;
            let y1 = if odd_h && dy + 1 == nh as usize { ph } else { (y0 + 2).min(ph) };
            for dx in 0..(nw as usize) {
                let x0 = dx * 2;
                let x1 = if odd_w && dx + 1 == nw as usize { pw } else { (x0 + 2).min(pw) };

                let mut sr = 0.0f32;
                let mut sg = 0.0f32;
                let mut sb = 0.0f32;
                let mut sa = 0.0f32;
                let mut count = 0u32;

                for sy in y0..y1 {
                    let row = sy * pw;
                    for sx in x0..x1 {
                        let i = (row + sx) * 4;
                        sr += lut[src[i] as usize];
                        sg += lut[src[i + 1] as usize];
                        sb += lut[src[i + 2] as usize];
                        sa += src[i + 3] as f32;
                        count += 1;
                    }
                }

                let inv = 1.0 / count as f32;
                let di = (dy * nw as usize + dx) * 4;
                dst[di] = linear_to_srgb_u8(sr * inv);
                dst[di + 1] = linear_to_srgb_u8(sg * inv);
                dst[di + 2] = linear_to_srgb_u8(sb * inv);
                dst[di + 3] = (sa * inv).round().clamp(0.0, 255.0) as u8;
            }
        }

        prev_offset = next_offset;
        prev_w = nw;
        prev_h = nh;
    }

    (data, dims.len() as u32)
}

/// An image for a model texture; `address` repeats or clamps it.
/// Generates a full RGBA8 sRGB mipmap chain down to `1x1` so trilinear and
/// anisotropic filtering work properly on wgpu. The default sampler is
/// classic (AGENTS.md rule 8): `lod_max_clamp = 0` keeps sampling on level 0
/// only, exactly as the old single-level image did, so `--original` is
/// unchanged. `anisotropic::sync` (Enhanced only) lifts the clamp for 4x/8x/16x.
pub fn texture_image(width: u32, height: u32, rgba: Vec<u8>, address: ImageAddressMode) -> Image {
    let (data, mip_level_count) = generate_rgba8_srgb_mipmaps(width, height, rgba);
    let expected_bytes: usize = mip_chain_dimensions(width, height)
        .into_iter()
        .take(mip_level_count as usize)
        .map(|(w, h)| (w as usize) * (h as usize) * 4)
        .sum();
    debug_assert_eq!(
        data.len(),
        expected_bytes,
        "Mipmapped RGBA8 pixel data length must match full mip chain byte count"
    );
    // Use `Image::new_uninit` rather than `Image::new`: Bevy's `Image::new`
    // debug-asserts single-mip byte length (`width * height * 4 == data.len()`)
    // before `mip_level_count` can be set, which panics in debug builds/tests.
    let mut image = Image::new_uninit(
        Extent3d { width, height, depth_or_array_layers: 1 },
        TextureDimension::D2,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    image.texture_descriptor.mip_level_count = mip_level_count;
    image.data = Some(data);
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: address,
        address_mode_v: address,
        mipmap_filter: ImageFilterMode::Nearest,
        lod_min_clamp: 0.0,
        lod_max_clamp: 0.0,
        ..ImageSamplerDescriptor::linear()
    });
    image
}

/// Generates a full tightly-packed linear `Rgba8Unorm` mipmap chain down to `1x1`
/// (linear box-average on all 4 channels so normal slopes centered at `128`,
/// coverage masks, and roughness values preserve zero bias across mip levels).
#[cfg(feature = "path-tracing")]
fn generate_rgba8_unorm_mipmaps(width: u32, height: u32, mut data: Vec<u8>) -> (Vec<u8>, u32) {
    let base_len = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4));
    if width == 0 || height == 0 || base_len != Some(data.len()) || (width == 1 && height == 1) {
        return (data, 1);
    }
    let dims = mip_chain_dimensions(width, height);
    let total_bytes: usize = dims.iter().map(|&(w, h)| (w as usize) * (h as usize) * 4).sum();
    data.reserve(total_bytes - data.len());

    let mut prev_offset = 0usize;
    let mut prev_w = width;
    let mut prev_h = height;

    for &(nw, nh) in &dims[1..] {
        let prev_len = (prev_w as usize) * (prev_h as usize) * 4;
        let next_len = (nw as usize) * (nh as usize) * 4;
        let next_offset = data.len();
        data.resize(next_offset + next_len, 0);

        let (src_region, dst_region) = data.split_at_mut(next_offset);
        let src = &src_region[prev_offset..prev_offset + prev_len];
        let dst = &mut dst_region[..next_len];

        let pw = prev_w as usize;
        let ph = prev_h as usize;
        let odd_w = pw > 1 && pw % 2 == 1;
        let odd_h = ph > 1 && ph % 2 == 1;

        for dy in 0..(nh as usize) {
            let y0 = dy * 2;
            let y1 = if odd_h && dy + 1 == nh as usize { ph } else { (y0 + 2).min(ph) };
            for dx in 0..(nw as usize) {
                let x0 = dx * 2;
                let x1 = if odd_w && dx + 1 == nw as usize { pw } else { (x0 + 2).min(pw) };

                let mut sums = [0u32; 4];
                let mut count = 0u32;
                for sy in y0..y1 {
                    let row = sy * pw;
                    for sx in x0..x1 {
                        let i = (row + sx) * 4;
                        for k in 0..4 {
                            sums[k] += u32::from(src[i + k]);
                        }
                        count += 1;
                    }
                }
                let di = (dy * nw as usize + dx) * 4;
                for k in 0..4 {
                    dst[di + k] = ((sums[k] + count / 2) / count).min(255) as u8;
                }
            }
        }
        prev_offset = next_offset;
        prev_w = nw;
        prev_h = nh;
    }
    (data, dims.len() as u32)
}

/// Linear `Rgba8Unorm` data texture (procedural PBR normal/coverage/roughness maps)
/// with linear-averaged mipmaps so `colour_sampler` trilinear/anisotropic filtering
/// never introduces sRGB normal bias.
#[cfg(feature = "path-tracing")]
pub fn linear_texture_image(width: u32, height: u32, rgba: Vec<u8>, address: ImageAddressMode) -> Image {
    let (data, mip_level_count) = generate_rgba8_unorm_mipmaps(width, height, rgba);
    let expected_bytes: usize = mip_chain_dimensions(width, height)
        .into_iter()
        .take(mip_level_count as usize)
        .map(|(w, h)| (w as usize) * (h as usize) * 4)
        .sum();
    debug_assert_eq!(data.len(), expected_bytes);
    let mut image = Image::new_uninit(
        Extent3d { width, height, depth_or_array_layers: 1 },
        TextureDimension::D2,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::default(),
    );
    image.texture_descriptor.mip_level_count = mip_level_count;
    image.data = Some(data);
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: address,
        address_mode_v: address,
        mipmap_filter: ImageFilterMode::Nearest,
        lod_min_clamp: 0.0,
        lod_max_clamp: 0.0,
        ..ImageSamplerDescriptor::linear()
    });
    image
}

/// A model material for a texture, colour or missing material (magenta,
/// never lit, so it stays visible).
pub fn object_material(look: Look, shading: Shading, light: &ObjectLight, images: &mut Assets<Image>) -> ObjectMaterial {
    #[cfg(feature = "path-tracing")]
    let solid_texture = match &look {
        Look::Texture { rgba, .. } => rgba.chunks_exact(4).all(|p| p[3] == 255),
        Look::Color(_) => true,
        Look::Missing(_) => false,
    };
    let (base, texture, shading) = match look {
        Look::Texture { name, width, height, rgba } => {
            let image = light
                .images
                .lock()
                .unwrap()
                .entry((name.to_ascii_lowercase(), width, height))
                .or_insert_with(|| images.add(texture_image(width, height, rgba, ImageAddressMode::Repeat)))
                .clone();
            (Vec4::ONE, Some(image), shading)
        }
        Look::Color([r, g, b]) => (LinearRgba::from(Color::srgb_u8(r, g, b)).to_vec4(), None, shading),
        Look::Missing(_) => (LinearRgba::from(Color::srgb(1.0, 0.0, 1.0)).to_vec4(), None, Shading { lighting: Lighting::None, ..shading }),
    };
    let textured = texture.is_some();
    let anim = |f: fn(&crate::anim_gpu::AnimBuffers) -> &Handle<ShaderBuffer>| light.anim.as_ref().map_or(light.scene_lights.clone(), |a| f(a).clone());
    ObjectMaterial {
        #[cfg(feature = "path-tracing")]
        solid_texture,
        settings: light.settings(base, shading, textured),
        texture,
        scene_lights: light.scene_lights.clone(),
        alpha_mode: AlphaMode::Opaque,
        anim_points: anim(|a| &a.points),
        anim_normals: anim(|a| &a.normals),
        anim_nodes: anim(|a| &a.nodes),
        anim_joins: anim(|a| &a.joins),
        haze_params: light.haze_buffer.handle.clone(),
        model_light: None,
        plate_map: None,
        fog_volume: light.fog_volume.clone(),
        animated: false,
    }
}

/// A copy of `material` drawn at `opacity` (0..1): an object's
/// `translucency` (objects.md "See-through objects", Q14).
pub fn with_opacity(material: &ObjectMaterial, opacity: f32) -> ObjectMaterial {
    let mut m = material.clone();
    m.settings.base_colour.w *= opacity;
    m.alpha_mode = AlphaMode::Blend;
    m
}

/// `material` as it is (opacity 1), or a see-through copy of it.
pub fn see_through(materials: &mut Assets<ObjectMaterial>, material: &Handle<ObjectMaterial>, opacity: f32) -> Handle<ObjectMaterial> {
    for_object(materials, material, opacity, false, 1.0)
}

/// `material` as it is, or a copy for one object that is drawn
/// differently: see-through (`translucency`, objects.md Q14), `b_hazeSolid`
/// (rule 21) or a `hazeMultiplier` other than 1 (rule 22).
pub fn for_object(
    materials: &mut Assets<ObjectMaterial>,
    material: &Handle<ObjectMaterial>,
    opacity: f32,
    haze_solid: bool,
    haze_multiplier: f32,
) -> Handle<ObjectMaterial> {
    if opacity >= 1.0 && !haze_solid && haze_multiplier == 1.0 {
        return material.clone();
    }
    let Some(mut m) = materials.get(material).cloned() else { return material.clone() };
    if opacity < 1.0 {
        m = with_opacity(&m, opacity);
    }
    m.settings.haze_solid = u32::from(haze_solid);
    m.settings.haze_multiplier = haze_multiplier;
    materials.add(m)
}

/// Logs the lights at start.
pub fn report_lights(light: Res<ObjectLight>, materials: Res<Assets<ObjectMaterial>>, shared: Res<Shared>) {
    let mut log = shared.log.lock().unwrap();
    let l = &light.lights;
    log.summary(format!(
        "object light: ambient ({:.3}, {:.3}, {:.3}) from {} light(s); {} sun(s){}; mode {} at start",
        l.ambient[0],
        l.ambient[1],
        l.ambient[2],
        l.ambient_count,
        l.suns.len(),
        if l.suns.len() > MAX_SUNS { format!(" (only the first {MAX_SUNS} drawn)") } else { String::new() },
        light.mode.name()
    ));
    for s in &l.suns {
        log.summary(format!(
            "  sun colour ({:.3}, {:.3}, {:.3}) aim ({}, {}, {})",
            s.colour[0], s.colour[1], s.colour[2], s.aim[0], s.aim[1], s.aim[2]
        ));
    }
    let mut kinds = [0usize; 3];
    for (_, m) in materials.iter() {
        kinds[m.settings.lighting as usize] += 1;
    }
    log.summary(format!(
        "object materials: {} smooth, {} flat, {} none (incl. missing ones)",
        kinds[2], kinds[1], kinds[0]
    ));
    let h = &light.haze;
    log.summary(format!(
        "haze: {} at start (F8); starts at {:.0}, full at {:.0} game units from the camera; objects off at {:.0} (visibleDistance) from Connor; colour ({:.0}, {:.0}, {:.0}) of 255; {} materials flagged for half haze, {} solid, {} with a multiplier (classic rules)",
        if light.haze_on { "on" } else { "off" },
        h.start,
        h.end,
        h.visible,
        h.colour[0] * 255.0,
        h.colour[1] * 255.0,
        h.colour[2] * 255.0,
        materials.iter().filter(|(_, m)| m.settings.haze_halved == 1).count(),
        materials.iter().filter(|(_, m)| m.settings.haze_solid == 1).count(),
        materials.iter().filter(|(_, m)| m.settings.haze_multiplier != 1.0).count()
    ));
}

#[derive(Component)]
pub struct HazeLabel;

pub fn haze_label_text(on: bool) -> String {
    format!("Haze: {} (F10)", if on { "on" } else { "off" })
}

/// The on-screen line under the F7 line.
pub fn setup_haze_label(mut commands: Commands, light: Res<ObjectLight>, hud: Res<crate::terrain_view::DebugHudShown>) {
    commands.spawn((
        Text::new(haze_label_text(light.haze_on)),
        TextFont { font_size: FontSize::Px(16.0), ..default() },
        TextColor(Color::WHITE),
        Node { position_type: PositionType::Absolute, top: Val::Px(74.0), left: Val::Px(10.0), ..default() },
        if hud.0 { Visibility::Inherited } else { Visibility::Hidden },
        crate::terrain_view::DebugHudText,
        HazeLabel,
    ));
}

/// Switches haze on or off via the shared GPU haze buffer (toggled from F10 debug menu).
pub fn set_haze_on(
    on: bool,
    light: &mut ObjectLight,
    buffers: &mut Assets<ShaderBuffer>,
    shared: &Shared,
    why: &str,
) {
    light.haze_on = on;
    write_haze_buffer(buffers, &light.haze_buffer, &light.haze, light.haze_on, light.brightness);
    shared.log.lock().unwrap().summary(format!(
        "{why}: haze {} (shared haze buffer)",
        if light.haze_on { "on" } else { "off" }
    ));
}

/// The scripts' `setHaze` numbers waiting to be applied: `(haze, at, quiet)`
/// ([`apply_set_haze`]). Continuous `KQHazer` ramp updates use `quiet = true`.
#[derive(Resource, Default)]
pub struct SetHaze(pub Vec<(f32, String, bool)>);

/// `setHaze <n>` (`object-lighting.md` rule 33a, Q161): `hazeDistance` =
/// n, `visibleDistance` = 1.5 n (the far limit the same), at once: writes the
/// shared GPU [`HazeBuffer`] in O(1) for every object, building, and ground
/// material; the objects' switch-off distance reads `light.haze` every frame.
/// **Ours:** our camera's projection keeps its own far plane (twice the
/// terrain's size, as at load); the ground ends at `visibleDistance` in its
/// shader and objects switch off there, as before.
pub fn apply_set_haze(
    mut queue: ResMut<SetHaze>,
    light: Option<ResMut<ObjectLight>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    shared: Res<Shared>,
) {
    if queue.0.is_empty() {
        return;
    }
    let mut log = shared.log.lock().unwrap();
    let Some(mut light) = light else {
        for (_, at, _) in queue.0.drain(..) {
            log.summary(format!("{at}: setHaze:  could not find environment manager (no terrain); nothing changes"));
        }
        return;
    };
    let mut any_loud = false;
    for (n, at, quiet) in queue.0.drain(..) {
        let background = light.haze.background;
        let mut haze = Haze::new(n, 1.5 * n, light.haze.colour);
        haze.background = background;
        let msg = format!(
            "{at}: setHaze {n}: Perspective = (unchanged, not kept by us); Haze = {:.0}; Visible = {:.0}; FarPlane = {:.0} (object-lighting.md rule 33a); was haze {:.0}, visible {:.0}",
            haze.start, haze.visible, haze.visible, light.haze.start, light.haze.visible
        );
        if quiet {
            log.detail(msg);
        } else {
            any_loud = true;
            log.summary(msg);
        }
        light.haze = haze;
    }
    let h = light.haze;
    write_haze_buffer(&mut buffers, &light.haze_buffer, &h, light.haze_on, light.brightness);
    let summary_msg = format!(
        "setHaze: haze starts at {:.0}, full at {:.0}; ground haze from {:.0}, ground ends at {:.0}; objects off at {:.0} from Connor; shared haze buffer updated",
        h.start,
        h.end,
        h.ground_start(),
        h.visible,
        h.visible
    );
    if any_loud {
        log.summary(summary_msg);
    } else {
        log.detail(summary_msg);
    }
}

/// The placed objects, for the haze log: name, position (game units),
/// `b_hazeSolid`; and the buildings: `b_hazeSolid` and each wall
/// surface's corners (world space, game units).
#[derive(Resource, Default)]
pub struct HazeCheck {
    objects: Vec<(String, [f32; 3], bool)>,
    walls: Vec<(bool, Vec<Vec<[f32; 3]>>)>,
    last: Option<Instant>,
}

impl HazeCheck {
    pub fn new(objects: Vec<(String, [f32; 3], bool)>, walls: Vec<(bool, Vec<Vec<[f32; 3]>>)>) -> Self {
        HazeCheck { objects, walls, last: None }
    }
}

/// The background is the world's `newSky` palette colour, with or without
/// the haze (rule 31, M1 6d). Bevy's distance fog is no longer used: the
/// ground has its own haze (`ground_haze`, M1 6e).
pub fn sync_background(light: Res<ObjectLight>, mut clear: ResMut<ClearColor>, shared: Res<Shared>) {
    let [r, g, b] = scale_screen_colour(light.haze.background, light.brightness);
    let want_clear = Color::srgb(r, g, b);
    if clear.0 != want_clear {
        clear.0 = want_clear;
        shared.log.lock().unwrap().summary(format!(
            "background colour ({:.0}, {:.0}, {:.0}) of 255 (brightness {:.2})",
            r * 255.0,
            g * 255.0,
            b * 255.0,
            light.brightness
        ));
    }
}

/// Enhanced logs the shared per-pixel curve. Original reports how many objects are at
/// full haze from the camera (left out unless `b_hazeSolid`), and the
/// nearest such distance (the note's "How to check": 22,950 in Daventry).
/// Material halving (0x10000) is not counted here. Also how many wall
/// surfaces are left out by the haze (rule 29, M1 6f).
pub fn report_haze(
    mut check: ResMut<HazeCheck>,
    light: Res<ObjectLight>,
    camera: Query<&Transform, With<Camera3d>>,
    shared: Res<Shared>,
) {
    let now = Instant::now();
    if check.last.is_some_and(|t| now.duration_since(t).as_secs_f32() < 1.0) {
        return;
    }
    check.last = Some(now);
    let Some(cam) = camera.iter().next() else { return };
    let c = cam.translation * UNITS_PER_METRE;
    let cam_game = [c.x, -c.z, c.y];
    if light.haze_buffer.per_pixel() {
        let profile = light.haze_buffer.atmosphere();
        let hf = if light.haze_buffer.fog_options().height_fog { profile.height_fog } else { 0.0 };
        shared.log.lock().unwrap().detail(format!(
            "per-pixel haze {}: camera ({:.0}, {:.0}, {:.0}); start {:.0}, models full {:.0}, scenery full {:.0}, scenery limit {:.0}, activity limit {:.0}, curve {:.2}, height_fog {:.2}",
            if light.haze_on { "on" } else { "off" },
            cam_game[0],
            cam_game[1],
            cam_game[2],
            light.haze.start,
            light.haze_buffer.model_end(&light.haze),
            light.haze_buffer.scenery_end(&light.haze),
            light.haze_buffer.scenery_limit(&light.haze),
            light.haze.visible,
            profile.curve_power,
            hf
        ));
        return;
    }
    let (mut gone, mut nearest_gone, mut fading) = (0, f32::MAX, 0);
    for (_, p, solid) in &check.objects {
        let d = ((p[0] - cam_game[0]).powi(2) + (p[1] - cam_game[1]).powi(2) + (p[2] - cam_game[2]).powi(2)).sqrt();
        let hazed = kq8_data::haze::hazed(light.haze.amount(d), false, *solid, 1.0, false);
        match hazed {
            Hazed::Hidden => {
                gone += 1;
                nearest_gone = nearest_gone.min(d);
            }
            Hazed::Blend(h) if h > 0.01 => fading += 1,
            _ => {}
        }
    }
    let (mut surfaces, mut walls_gone, mut walls_solid) = (0, 0, 0);
    for (solid, walls) in &check.walls {
        for corners in walls {
            surfaces += 1;
            match crate::building_light::surface_haze(&light.haze, corners, cam_game, *solid) {
                None => walls_gone += 1,
                Some(h) if h >= crate::building_light::WALL_MAX_HAZE => walls_solid += 1,
                Some(_) => {}
            }
        }
    }
    shared.log.lock().unwrap().detail(format!(
        "haze {}: camera ({:.0}, {:.0}, {:.0}); of {} placed objects {fading} fading, {gone} at full haze (left out){}; of {surfaces} wall surfaces {walls_gone} left out, {walls_solid} kept at 0.99 (b_hazeSolid)",
        if light.haze_on { "on" } else { "off" },
        cam_game[0],
        cam_game[1],
        cam_game[2],
        check.objects.len(),
        if gone > 0 { format!(", nearest at {nearest_gone:.0}") } else { String::new() }
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use kq8_data::kq_text;

    #[test]
    fn suns_in_bevy_space() {
        let mut lights = Lights::default();
        lights.add_sections(
            "sun",
            &kq_text::parse(
                b"[s]\nclassType=KQLight\ntsLightType=1\ntsLightAim.x=0\ntsLightAim.y=1\ntsLightAim.z=-0.66\n\
                  tsLightIntensity.red=0.1\ntsLightIntensity.green=0.1\ntsLightIntensity.blue=0.1\n",
            ),
        );
        lights.add_sections("amb", &kq_text::parse(b"[a]\nclassType=KQAmbientLight\nintensity.red=0.3\nintensity.green=0.3\nintensity.blue=0.3\n"));
        let light = ObjectLight::new(lights, LightMode::X1, Haze::new(18_000.0, 27_000.0, [0.0; 3]), true);
        let s = light.settings(Vec4::ONE, Shading { lighting: Lighting::Smooth, haze_halved: true }, true);
        // Game aim (0, 1, -0.66) -> Bevy (0, -0.66, -1), length kept.
        assert_eq!(s.sun_aim[0], Vec4::new(0.0, -0.66, -1.0, 0.0));
        assert_eq!((s.sun_count, s.lighting, s.mode, s.textured), (1, 2, 0, 1));
        assert_eq!((s.haze_halved, s.haze_solid, s.haze_multiplier), (1, 0, 1.0));
        // Facing up in Bevy (+Y) is facing up in the game: 0.366.
        assert!((light.corner_light(Vec3::Y)[0] - 0.366).abs() < 1e-5);
        // Bevy's -Z is the game's +Y: facing away from the sun's y part.
        let away = Vec3::new(0.0, -0.66, -1.0).normalize();
        assert!((light.corner_light(away)[0] - 0.3).abs() < 1e-5);
        assert!((light.corner_light(-away)[0] - (0.3 + 0.1 * (1.0f32 + 0.66 * 0.66).sqrt())).abs() < 1e-5);
    }

    #[test]
    fn enhanced_haze_uses_one_continuous_interval_without_changing_visibility() {
        let haze = Haze::new(18_000.0, 27_000.0, [0.0; 3]);
        let daventry = AtmosphereProfile::for_world("Daventry");
        let gnome = AtmosphereProfile::for_world("Gnome");
        let fog = FogOptions::default();
        let fog_off = FogOptions { atmospheric_fog: AtmosphericFog::Original, ..fog };
        let fog_no_hf = FogOptions { height_fog: false, ..fog };
        let fog_200 = FogOptions { draw_distance: DrawDistance::P200, ..fog };
        let expected_model_end = 25_920.0; // 0.96 * 27_000
        for on in [true, false] {
            let original = haze_buffer_data(GameMode::Original, &haze, on, 1.4, daventry, fog, false);
            let enhanced = haze_buffer_data(GameMode::Enhanced, &haze, on, 1.4, daventry, fog, false);
            let switched_off = haze_buffer_data(GameMode::Enhanced, &haze, on, 1.4, daventry, fog_off, false);
            let no_hf = haze_buffer_data(GameMode::Enhanced, &haze, on, 1.4, daventry, fog_no_hf, false);
            let far_200 = haze_buffer_data(GameMode::Enhanced, &haze, on, 1.4, daventry, fog_200, false);
            let enclosed = haze_buffer_data(GameMode::Enhanced, &haze, on, 1.4, gnome, fog_200, false);
            let volume = haze_buffer_data(GameMode::Enhanced, &haze, on, 1.4, daventry, fog, true);
            assert_eq!(volume[4][2], if on { 1.0 } else { 0.0 });
            assert_eq!(haze_buffer_data(GameMode::Original, &haze, on, 1.4, daventry, fog, true), original);
            assert_eq!(haze_buffer_data(GameMode::Enhanced, &haze, on, 1.4, daventry, fog_off, true), switched_off);
            assert_eq!(haze_buffer_data(GameMode::Enhanced, &haze, on, 1.4, daventry, fog_no_hf, true), no_hf);
            assert_eq!(original.len(), 5);
            assert_eq!(enhanced.len(), 5);
            assert_eq!(enhanced[..2], original[..2]);
            assert_eq!(original[2][1..], [0.0; 3]);
            assert_eq!(original[4], [1.0, 0.0, 0.0, 0.0]);
            assert_eq!(switched_off, original);
            assert_eq!(no_hf[4], [daventry.curve_power, 0.0, 0.0, 0.0]);
            assert_eq!(model_end_for(&haze, daventry, fog), expected_model_end);
            assert_eq!(model_end_for(&haze, gnome, fog), haze.end);
            assert_eq!(enhanced[2][3], 35_100.0);
            assert_eq!(far_200[2][3], 54_000.0);
            assert_eq!(enclosed[2][3], haze.visible);
            assert_eq!(enhanced[4], [daventry.curve_power, daventry.height_fog, 0.0, 0.0]);
            assert!(((33_750.0 - haze.start) * enhanced[2][2] - 1.0).abs() < 1e-6);
            assert!(((haze.end - haze.start) * enclosed[2][1] - 1.0).abs() < 1e-6);
            assert!(scenery_end_for(&haze, daventry, fog) < enhanced[2][3]);
            let t = |d: f32| ((d - enhanced[0][0]) * enhanced[2][1]).clamp(0.0, 1.0);
            for (d, expected) in [(0.0, 0.0), (18_000.0, 0.0), (21_960.0, 0.5), (expected_model_end, 1.0), (27_000.0, 1.0)] {
                assert!((t(d) - expected).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn haze_buffer_packs_distances_colour_and_flag() {
        let haze = Haze::new(18_000.0, 27_000.0, [0.1, 0.2, 0.3]);
        let profile = AtmosphereProfile::for_world("Daventry");
        let fog = FogOptions::default();
        assert_eq!(
            haze_buffer_data(GameMode::Original, &haze, true, 1.0, profile, fog, false),
            vec![
                [18_000.0, 22_950.0, haze.ground_start(), 27_000.0],
                [0.1, 0.2, 0.3, 1.0],
                [1.0, 0.0, 0.0, 0.0],
                [0.0; 4],
                [1.0, 0.0, 0.0, 0.0],
            ]
        );
        assert_eq!(
            haze_buffer_data(GameMode::Original, &haze, false, 1.4, profile, fog, false),
            vec![
                [18_000.0, 22_950.0, haze.ground_start(), 27_000.0],
                [0.1, 0.2, 0.3, 0.0],
                [1.4, 0.0, 0.0, 0.0],
                [0.0; 4],
                [1.0, 0.0, 0.0, 0.0],
            ]
        );
    }

    #[test]
    fn original_mode_ignores_fog_settings_updates() {
        let mut buf = HazeBuffer { mode: GameMode::Original, ..Default::default() };
        let settings = Kq8rSettings {
            atmospheric_fog: AtmosphericFog::Enhanced,
            draw_distance: DrawDistance::P200,
            height_fog: true,
            ..Default::default()
        };
        assert!(!buf.apply_settings(&settings));
        assert!(!buf.is_enhanced_launch());
        assert!(!buf.per_pixel());
        assert_eq!(buf.fog_options().atmospheric_fog, AtmosphericFog::Original);
        assert_eq!(buf.fog_options().draw_distance, DrawDistance::P100);
        assert!(!buf.fog_options().height_fog);
    }

    #[test]
    fn per_world_atmosphere_profiles_match_design() {
        let haze = Haze::new(18_000.0, 27_000.0, [0.1, 0.2, 0.3]);
        let fog = FogOptions::default();
        let daventry = AtmosphereProfile::for_world("Daventry");
        let swamp = AtmosphereProfile::for_world("SWAMP");
        let deadcity = AtmosphereProfile::for_world("deadcity");
        let barren = AtmosphereProfile::for_world("Barren");
        let ice = AtmosphereProfile::for_world("IceWorld");
        let snowexit = AtmosphereProfile::for_world("Snowexit");
        let fallback = AtmosphereProfile::for_world("UnknownWorld");

        assert_eq!(daventry, AtmosphereProfile::for_world("CastleD"));
        assert_eq!(fallback, daventry);
        assert_eq!(ice, snowexit);
        assert!(swamp.curve_power < daventry.curve_power);
        assert!(swamp.height_fog > daventry.height_fog);
        assert_eq!((deadcity.curve_power, deadcity.height_fog), (1.0, 0.42));
        assert_eq!((barren.curve_power, barren.height_fog), (1.10, 0.38));
        assert_eq!((ice.curve_power, ice.height_fog), (1.20, 0.42));
        assert_eq!((daventry.curve_power, daventry.height_fog), (1.25, 0.48));
        assert_eq!((swamp.curve_power, swamp.height_fog), (0.85, 0.68));
        assert_eq!(scenery_end_for(&haze, daventry, fog), 33_750.0);
        assert_eq!(scenery_limit_for(&haze, daventry, fog), 35_100.0);

        for enclosed in ["Gnome", "temple1", "temple2", "temple3", "temple4"] {
            let p = AtmosphereProfile::for_world(enclosed);
            assert_eq!(p.height_fog, 0.0, "{enclosed} should disable ground mist");
            assert_eq!(p.scenery_limit_scale, 1.0, "{enclosed} should not extend scenery limit");
            assert_eq!(scenery_end_for(&haze, p, fog), haze.end, "{enclosed} should keep classic haze end");
            assert_eq!(scenery_limit_for(&haze, p, fog), haze.visible, "{enclosed} should keep classic visible limit");
        }
    }

    #[test]
    fn fog_curve_and_height_fog_behave_as_designed() {
        let daventry = AtmosphereProfile::for_world("Daventry");
        let swamp = AtmosphereProfile::for_world("Swamp");
        let gnome = AtmosphereProfile::for_world("Gnome");
        let (start, end) = (18_000.0, 33_750.0);
        let at_t = |t: f32| start + t * (end - start);

        // Near Connor (d <= mist_start = 6,300) fog is zero, and at full fog (d == end) fog is 1.0 at every height.
        for profile in [daventry, swamp, gnome] {
            for dy in [-3_000.0, -1_800.0, 0.0, 1_400.0, 4_000.0] {
                assert_eq!(atmospheric_haze_amount(0.0, start, end, dy, profile), 0.0);
                assert_eq!(atmospheric_haze_amount(start * 0.35, start, end, dy, profile), 0.0);
                assert_eq!(atmospheric_haze_amount(end, start, end, dy, profile), 1.0);
            }
        }

        // Before haze_start (e.g. 14,000), ground mist at flat ground (dy = -1,800) is visible while roofs stay clear.
        let early_ground = atmospheric_haze_amount(14_000.0, start, end, -1_800.0, daventry);
        let early_roof = atmospheric_haze_amount(14_000.0, start, end, 1_400.0, daventry);
        assert!(early_ground > 0.10, "expected visible early ground mist, got {early_ground}");
        assert_eq!(early_roof, 0.0, "expected roofs clear before haze_start, got {early_roof}");

        // At mid-distance (t = 0.5), flat ground mist is noticeably denser than cleared rooftops.
        let mid_ground = atmospheric_haze_amount(at_t(0.5), start, end, -1_800.0, daventry);
        let mid_roof = atmospheric_haze_amount(at_t(0.5), start, end, 1_400.0, daventry);
        assert!(
            mid_ground - mid_roof > 0.35,
            "expected clear ground-vs-roof separation at mid-distance: ground {mid_ground}, roof {mid_roof}"
        );

        // When height_fog == 0.0 (enclosed worlds), height has no effect and h equals base_h.
        let gnome_ground = atmospheric_haze_amount(at_t(0.5), start, end, -1_800.0, gnome);
        let gnome_roof = atmospheric_haze_amount(at_t(0.5), start, end, 1_400.0, gnome);
        assert_eq!(gnome_ground, gnome_roof);
        assert!((gnome_ground - 0.5).abs() < 1e-6);

        // Swamp mist is even denser than Daventry at flat ground height.
        let swamp_ground = atmospheric_haze_amount(14_000.0, start, end, -1_800.0, swamp);
        assert!(swamp_ground > early_ground, "expected swamp ({swamp_ground}) > daventry ({early_ground})");
    }

    #[test]
    fn scale_screen_colour_preserves_hue_and_identity_at_one() {
        let c = [0.2, 0.4, 0.8];
        assert_eq!(scale_screen_colour(c, 1.0), c);
        let dark = scale_screen_colour(c, 0.5);
        assert!((dark[0] - 0.1).abs() < 1e-6 && (dark[1] - 0.2).abs() < 1e-6 && (dark[2] - 0.4).abs() < 1e-6);
        let bright = scale_screen_colour(c, 1.7);
        // Peak 0.8 * 1.7 = 1.36 -> divided by 1.36, keeping 1:2:4 channel ratios.
        assert!((bright[0] - 0.25).abs() < 1e-6 && (bright[1] - 0.5).abs() < 1e-6 && (bright[2] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn texture_image_generates_full_pow2_mipmap_chain() {
        // 4x4 texture: top-left 2x2 red, top-right 2x2 green, bottom-left 2x2 blue, bottom-right 2x2 white.
        let mut rgba = Vec::with_capacity(4 * 4 * 4);
        for y in 0..4 {
            for x in 0..4 {
                let px = match (x < 2, y < 2) {
                    (true, true) => [255, 0, 0, 255],
                    (false, true) => [0, 255, 0, 255],
                    (true, false) => [0, 0, 255, 255],
                    (false, false) => [255, 255, 255, 128],
                };
                rgba.extend_from_slice(&px);
            }
        }
        let img = texture_image(4, 4, rgba.clone(), ImageAddressMode::Repeat);
        assert_eq!(img.texture_descriptor.mip_level_count, 3); // 4x4, 2x2, 1x1
        let data = img.data.as_ref().expect("mip data");
        assert_eq!(data.len(), (4 * 4 + 2 * 2 + 1) * 4);
        assert_eq!(&data[..64], &rgba[..]);
        // Level 1 (2x2): exact solid quadrants.
        let mip1 = &data[64..80];
        assert_eq!(&mip1[0..4], &[255, 0, 0, 255]);
        assert_eq!(&mip1[4..8], &[0, 255, 0, 255]);
        assert_eq!(&mip1[8..12], &[0, 0, 255, 255]);
        assert_eq!(&mip1[12..16], &[255, 255, 255, 128]);
        // Level 2 (1x1): average in linear light -> (0.5, 0.5, 0.5) linear = ~188 sRGB; alpha = round((255*3+128)/4)=223.
        let mip2 = &data[80..84];
        assert_eq!(mip2[0], linear_to_srgb_u8(0.5));
        assert_eq!(mip2[1], linear_to_srgb_u8(0.5));
        assert_eq!(mip2[2], linear_to_srgb_u8(0.5));
        assert_eq!(mip2[3], 223);
        let ImageSampler::Descriptor(desc) = img.sampler else { panic!("expected descriptor") };
        assert_eq!(desc.mag_filter, ImageFilterMode::Linear);
        assert_eq!(desc.min_filter, ImageFilterMode::Linear);
        // Classic default: mips exist but are never sampled (lod clamp 0) until Enhanced anisotropic lifts it.
        assert_eq!(desc.mipmap_filter, ImageFilterMode::Nearest);
        assert_eq!(desc.lod_max_clamp, 0.0);
        assert_eq!(desc.anisotropy_clamp, 1);
    }

    #[test]
    fn texture_image_handles_non_power_of_two_and_degenerate_sizes() {
        // 5x3 -> 2x1 -> 1x1 (3 levels).
        assert_eq!(mip_chain_dimensions(5, 3), vec![(5, 3), (2, 1), (1, 1)]);
        // Uniform colour must stay exact across odd mip reductions.
        let uniform_px = [173u8, 92, 41, 200];
        let npot = uniform_px.repeat(5 * 3);
        let img = texture_image(5, 3, npot.clone(), ImageAddressMode::ClampToEdge);
        assert_eq!(img.texture_descriptor.mip_level_count, 3);
        let data = img.data.as_ref().unwrap();
        assert_eq!(data.len(), (5 * 3 + 2 * 1 + 1) * 4);
        assert_eq!(&data[..60], &npot[..]);
        assert_eq!(&data[60..64], &uniform_px);
        assert_eq!(&data[64..68], &uniform_px);
        assert_eq!(&data[68..72], &uniform_px);

        // Odd edge pixel must influence the last texel instead of being dropped.
        let mut edge = vec![0u8; 3 * 2 * 4];
        // Set bottom-right pixel (x=2, y=1) to pure white; all others black.
        let last = (1 * 3 + 2) * 4;
        edge[last..last + 4].copy_from_slice(&[255, 255, 255, 255]);
        let edge_img = texture_image(3, 2, edge, ImageAddressMode::Repeat);
        assert_eq!(edge_img.texture_descriptor.mip_level_count, 2); // 3x2 -> 1x1
        let edge_data = edge_img.data.as_ref().unwrap();
        assert_eq!(edge_data.len(), (3 * 2 + 1) * 4);
        let mip1 = &edge_data[24..28];
        let expected_rgb = linear_to_srgb_u8(1.0 / 6.0);
        assert_eq!(&mip1[..3], &[expected_rgb, expected_rgb, expected_rgb]);
        assert_eq!(mip1[3], (255.0f32 / 6.0).round() as u8);

        // 8x2 -> 4x1 -> 2x1 -> 1x1 (4 levels).
        assert_eq!(mip_chain_dimensions(8, 2), vec![(8, 2), (4, 1), (2, 1), (1, 1)]);
        // 1x4 -> 1x2 -> 1x1 (3 levels).
        assert_eq!(mip_chain_dimensions(1, 4), vec![(1, 4), (1, 2), (1, 1)]);
        // 1x1 stays 1 level.
        let one = texture_image(1, 1, vec![10, 20, 30, 255], ImageAddressMode::Repeat);
        assert_eq!(one.texture_descriptor.mip_level_count, 1);
        assert_eq!(one.data.as_ref().unwrap().len(), 4);
    }

    #[test]
    fn apply_black_cutout_strips_mipmaps_and_keeps_nearest() {
        let mut images = Assets::<Image>::default();
        // 4x4 with a pure-black (0,0,0) pixel beside a white pixel.
        let mut rgba = vec![255u8; 4 * 4 * 4];
        rgba[0..4].copy_from_slice(&[0, 0, 0, 255]);
        let src = images.add(texture_image(4, 4, rgba, ImageAddressMode::Repeat));
        assert_eq!(images.get(&src).unwrap().texture_descriptor.mip_level_count, 3);

        let mut lights = Lights::default();
        lights.add_sections("amb", &kq_text::parse(b"[a]\nclassType=KQAmbientLight\nintensity.red=1\nintensity.green=1\nintensity.blue=1\n"));
        let mut mat = ObjectMaterial {
            #[cfg(feature = "path-tracing")]
            solid_texture: true,
            settings: ObjectLight::new(lights, LightMode::X1, Haze::new(100.0, 200.0, [0.0; 3]), true)
                .settings(Vec4::ONE, Shading { lighting: Lighting::Smooth, haze_halved: false }, true),
            texture: Some(src.clone()),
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
        };
        let mut cache = None;
        let zeroed = apply_black_cutout(&mut mat, &mut images, &mut cache);
        assert_eq!(zeroed, 1);
        assert_eq!(mat.settings.cutout, 1);
        assert_eq!(mat.settings.lighting, 0);
        let cut_handle = mat.texture.as_ref().expect("cutout handle");
        assert_ne!(cut_handle.id(), src.id());
        let cut = images.get(cut_handle).unwrap();
        assert_eq!(cut.texture_descriptor.mip_level_count, 1);
        assert_eq!(cut.data.as_ref().unwrap().len(), 4 * 4 * 4);
        assert_eq!(cut.data.as_ref().unwrap()[3], 0);
        assert_eq!(cut.data.as_ref().unwrap()[7], 255);
        let ImageSampler::Descriptor(ref desc) = cut.sampler else { panic!("expected descriptor") };
        assert_eq!(desc.mag_filter, ImageFilterMode::Nearest);
        assert_eq!(desc.min_filter, ImageFilterMode::Nearest);
        assert_eq!(desc.mipmap_filter, ImageFilterMode::Nearest);
        assert_eq!(desc.anisotropy_clamp, 1);
        // Original image must remain intact with its mip chain.
        assert_eq!(images.get(&src).unwrap().texture_descriptor.mip_level_count, 3);
    }

    #[cfg(feature = "path-tracing")]
    #[test]
    fn linear_texture_image_averages_normals_without_srgb_bias() {
        // Symmetric normal slopes (64 and 192 around flat 128) must average to 128 in linear
        // mipmaps (whereas sRGB mipmap averaging would bias them to ~146).
        let rgba = vec![
            64, 128, 255, 80,
            192, 128, 255, 160,
            64, 96, 0, 80,
            192, 160, 0, 160,
        ];
        let img = linear_texture_image(2, 2, rgba, ImageAddressMode::Repeat);
        assert_eq!(img.texture_descriptor.format, TextureFormat::Rgba8Unorm);
        assert_eq!(img.texture_descriptor.mip_level_count, 2);
        let data = img.data.as_ref().unwrap();
        assert_eq!(data.len(), 20);
        assert_eq!(&data[16..20], &[128, 128, 128, 120]);
    }
}
