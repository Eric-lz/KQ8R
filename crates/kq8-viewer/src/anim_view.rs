//! Animated objects playing their movements in the ground view (M3 steps
//! 3c and 3i-4, docs/DESIGN.md; rules: docs/behaviour/objects.md
//! "Animated objects at load", docs/behaviour/anim-scripts.md).
//!
//! - Since 3i-4 the movements are played by `kq8_core` (`Active`'s
//!   `anims`, the same player as doors and chests), so scripts reach them
//!   (`KQAnimPlayEvent`, `pauseAnim`, `deleteObject`, `EndLoop`). This
//!   file only draws what core says. Unused objects (shown only with H)
//!   are not in the world's scripts: they keep a player of their own here.
//! - Each object is a body entity at its placement with one child per
//!   frame of every movement; only the shown frame is visible (as doors).
//!   If the shown movement has whole-object steps (frame transforms), the
//!   body is moved by the shown frame's chained steps, as doors are
//!   turned. The original adds the steps up and the data's cue puts the
//!   object back at each wrap; for Gnome's rolling rocks both give the
//!   same picture, so this stays (objects.md Q51 rules 1–7, checked by the
//!   user). Such an object's collider is moved to the same pose every
//!   update (Q51 rule 5, M3 step 3r-4).
//! - Hidden and unused objects keep their H-key visibility; see-through
//!   objects keep their opacity.
//!
//! Log: `kq8-artifacts/logs/anim.log`.

use bevy::prelude::*;
use kq8_core::world::AnimObject;
use kq8_core::anim::pose_at_frame;
use kq8_core::collide::Placement;
use kq8_core::door::{Cue, DoorMovement};
use kq8_core::emitter::Rng;
use kq8_core::named_anim::NamedAnimPlayer;
use kq8_data::shape::Transform as GameTransform;

use crate::door_view::DoorSim;
use crate::load::{AnimatedAssets, Animation};
use crate::log::Log;
use crate::object_light::{object_material, ObjectLight, ObjectMaterial};
use crate::terrain_view::{bevy_transform_from, ObjectColliders, ShownWithH};

/// Seed for the `flags` bit 8 random starts and speeds.
const SEED: u64 = 0x0A11_3C00_5EED_0001;

/// Objects whose phase and frame are logged every update (for a while).
const TRACKED: [&str; 4] = ["wellwatr", "windprop", "millwheel", "Davtorch.01"];
const TRACK_UPDATES: u64 = 120;

/// Who plays an object's movements.
enum Source {
    /// `Active`'s `anims[i]` (the world's scripts reach it).
    Core(usize),
    /// Its own player (unused objects, shown only with H).
    Own(Box<NamedAnimPlayer>),
}

/// One movement as drawn: its number of frames and whole-object steps
/// (empty when no frame has one).
#[derive(Clone)]
struct DrawnMovement {
    frames: usize,
    steps: Vec<GameTransform>,
}

struct Playing {
    name: String,
    source: Source,
    /// `script=` (for a copy brought in by `loadKQ`, M3 3k-4).
    script: Option<String>,
    /// The object's placement (rotation, position).
    rotation: [[f32; 3]; 3],
    position: [f32; 3],
    /// Smooth animation (S-5): its place between the last two updates.
    glide: crate::smooth_view::Glide,
    /// T-2c check: drawn frames still to log after a play-once movement.
    drawn_once_trace: u8,
    movements: Vec<DrawnMovement>,
    body: Entity,
    /// (movement, frame) shown.
    shown: Option<(usize, usize)>,
    tracked: bool,
    sync_base_collider: bool,
    /// Its entry in `ObjectColliders` (only for objects with steps):
    /// `None` = not looked up yet, `Some(None)` = it has none.
    collider: Option<Option<usize>>,
    /// A character prepared for a script's `loadKQ` (M4 4d-3): its states
    /// and its draw-distance test, handed over when it comes in.
    character: Option<Box<kq8_core::character::Character>>,
    test: Option<crate::draw_distance::DistanceTest>,
    /// Its own copies of the materials showing its face texture, the
    /// image of each mouth shape, and the shape drawn (M4 4d-5, rule 25).
    face: Vec<Handle<ObjectMaterial>>,
    face_name: Option<String>,
    lip_images: Vec<Option<Handle<Image>>>,
    mouth_shown: u16,
    /// Its drawn parts (for `makeTranslucent`, rule 22), the opacity drawn
    /// now, and its own material copies with their opacity at 1 (the
    /// alpha of the colour before any see-through).
    parts: Vec<Entity>,
    opacity_shown: f32,
    own: std::collections::HashMap<AssetId<ObjectMaterial>, (Handle<ObjectMaterial>, f32)>,
    /// A character that casts a shadow (rule 36), and its shadow mesh once
    /// made (M4 4d-7b-2). `shadow_mask` and `translucency` allow live
    /// updates from `Graphics.gui` (`ShadowWorld.mask`).
    casts: bool,
    shadow_mask: u32,
    translucency: f32,
    haze_solid: bool,
    haze_multiplier: f32,
    shadow: Option<crate::shadow_view::ShadowSlot>,
    /// A character: whether its body is shown now (underground,
    /// `character-movement.md` rules 28, 30, M5 5a-8; or hidden at the end
    /// of the tower skeleton's fall, U-1).
    birth_shown: Option<bool>,
    /// Its drawing (Animation memory step 4); `None` if its animations
    /// couldn't be packed.
    new_draw: Option<crate::anim_gpu::Slots>,
    #[cfg(feature = "path-tracing")]
    lighting: Option<(u32, Handle<Image>)>,
    /// `changeBmp` (batch 2 D-6, `characters.md` rule 4a; Batch 3 B3-2 multi-pair):
    /// its materials' original texture names, the pair(s) drawn now, and the
    /// pictures replaced (put back when it changes).
    texture_names: Vec<((usize, i32), String)>,
    bmp_shown: Option<Vec<(String, String)>>,
    bmp_saved: Vec<(Handle<ObjectMaterial>, Option<Handle<Image>>)>,
    /// An unused object's player as built at load: what a script's
    /// `loadKQ` brings in, so its movement starts as at the start
    /// (`objects.md` rule 6; G-4). Its own player keeps playing for H.
    at_load: Option<Box<NamedAnimPlayer>>,
    /// The character's own drawn set, saved so `AnimListOff` / end of
    /// `State::Special` restores its original `Slots` (`characters.md` rule 22).
    own_set: Option<AltAnmSet>,
    /// The alternate `.anm` key currently swapped onto `new_draw` (if any).
    shown_anim_list: Option<String>,
}

/// What a new copy of an unused object needs (M5 5d-4): each movement's
/// frames as (mesh, material) lists, its whole-object steps, its script.
#[derive(Clone)]
struct Recipe {
    /// Per movement: its frames and whole-object steps.
    movements: Vec<(usize, Vec<GameTransform>)>,
    script: Option<String>,
    /// What `Slots::spawn` needs for a copy drawn the new way (step 4e):
    /// per movement its animation, model and ball; its materials.
    slots: (Vec<SlotMovement>, SlotMaterials),
    /// Its materials' original texture names (batch 2 D-6).
    textures: Vec<((usize, i32), String)>,
    /// Carried lights per movement, `turnOffDynLighting`, and draw-distance template (T4-4).
    lights: Vec<std::sync::Arc<Vec<Vec<kq8_data::shape::ModelLight>>>>,
    turn_off_dyn_lighting: bool,
    distance_test: Option<crate::draw_distance::DistanceTest>,
}

/// A copy's materials for `Slots::spawn`: (animation, material index).
type SlotMaterials = Vec<((usize, i32), Handle<ObjectMaterial>)>;

/// A movement for `Slots::spawn`: its animation's index, model and ball.
type SlotMovement = (usize, Option<crate::load::FrameShape>, crate::shadow_view::ModelBall);

/// Preloaded alternate `.anm` movement set for `KQMonster::changeAnmFile` (T4-7).
#[derive(Clone)]
struct AltAnmSet {
    core_movements: Vec<kq8_core::door::DoorMovement>,
    drawn_movements: Vec<DrawnMovement>,
    slots: (Vec<SlotMovement>, SlotMaterials),
    textures: Vec<((usize, i32), String)>,
}

#[derive(Resource)]
pub struct AnimSim {
    #[cfg(feature = "path-tracing")]
    lighting_rows: LightingRows,
    playing: Vec<Playing>,
    /// The unused objects' recipes, by lower-case name (M5 5d-4).
    recipes: std::collections::BTreeMap<String, Recipe>,
    /// Preloaded `KQMonster::changeAnmFile` sets, by lower-case `.anm` filename (T4-7).
    alt_anms: std::collections::BTreeMap<String, AltAnmSet>,
    /// The pictures `changeBmp` swaps in, by lower-case name (batch 2 D-6).
    swap_images: std::collections::BTreeMap<String, Handle<Image>>,
    updates: u64,
    log: Log,
    /// `characters.log` (M4 4d), if it could be made.
    characters: Option<Log>,
    /// `fight.log` (M5 5c), if it could be made.
    fight: Option<Log>,
}

// Each animated object gets private animated material copies at Slots::spawn.
// Bind those copies only. The template and its peers remain untouched.
#[cfg(feature = "path-tracing")]
struct LightingRows {
    image: Option<Handle<Image>>,
    next: u32,
}

#[cfg(feature = "path-tracing")]
impl LightingRows {
    fn allocate(&mut self) -> Option<(u32, Handle<Image>)> {
        let image = self.image.as_ref()?;
        if self.next >= kq8_pt_lab::sunlight::DOOR_START { return None; }
        let index = self.next;
        self.next += 1;
        Some((index, image.clone()))
    }
}

#[cfg(feature = "path-tracing")]
impl Playing {
    fn bind_lighting(&self, materials: &mut Assets<ObjectMaterial>) {
        let (Some((row, image)), Some(slots)) = (&self.lighting, &self.new_draw) else { return };
        slots.bind_lighting(materials, image, *row);
    }
}

#[cfg(feature = "path-tracing")]
pub enum ModelCaster {
    Character,
    Prop,
    None,
}

impl AnimSim {
    /// A shadow category controls casting only. A solid character still
    /// receives light when its own shadow has been switched off.
    #[cfg(feature = "path-tracing")]
    pub fn traced_models<'a>(&'a self, doors: &'a DoorSim, mask: u32)
        -> impl Iterator<Item = (&'a str, &'a crate::anim_gpu::Slots, ModelCaster, Option<u32>)> + 'a
    {
        let world = &doors.active.world;
        self.playing.iter().filter_map(move |p| {
            if p.shown.is_none() || p.birth_shown == Some(false) {
                return None;
            }
            let row = p.lighting.as_ref().map(|(index, _)| *index);
            let (opacity, character) = match p.source {
                Source::Core(i) => {
                    let a = world.anims.get(i)?;
                    if a.gone || (a.character.is_some() && !world.characters_in_range.contains(&p.name.to_ascii_lowercase())) {
                        return None;
                    }
                    (a.translucency.unwrap_or(p.translucency), a.character.is_some())
                }
                Source::Own(_) if p.birth_shown.is_some() => return None,
                Source::Own(_) => (p.translucency, false),
            };
            if opacity < 256.0 {
                return None;
            }
            let cast = if !character {
                ModelCaster::Prop
            } else if kq8_data::characters::casts_shadow(mask, p.shadow_mask, true, opacity) {
                ModelCaster::Character
            } else {
                ModelCaster::None
            };
            Some((p.name.as_str(), p.new_draw.as_ref()?, cast, row))
        })
    }

    /// Looks up a preloaded `swap_looks` texture by name (`characters.md` rule 4a / `KQSwampTile` Reveal).
    pub fn swap_image(&self, name: &str) -> Option<&Handle<Image>> {
        self.swap_images.get(&name.to_ascii_lowercase())
    }
}

/// A step that does nothing (no move, no turn), within rounding.
fn is_still(t: &GameTransform) -> bool {
    let id = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    t.p.iter().all(|v| v.abs() < 0.001) && (0..3).all(|i| (0..3).all(|j| (t.m[i][j] - id[i][j]).abs() < 1e-5))
}

/// The pose `pose` (own space) followed by the placement: m = pose.m × R,
/// p = pose.p × R + position (row vectors).
fn combine(pose: &GameTransform, r: &[[f32; 3]; 3], position: [f32; 3]) -> ([[f32; 3]; 3], [f32; 3]) {
    let m = std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| pose.m[i][k] * r[k][j]).sum()));
    let p = std::array::from_fn(|j| (0..3).map(|k| pose.p[k] * r[k][j]).sum::<f32>() + position[j]);
    (m, p)
}

impl AnimSim {
    /// A copy prepared for a script's `loadKQ` comes into the world (M3
    /// 3k-4): its player goes to `active`, which plays it from now on.
    /// `false` if no unused copy by that name plays here.
    pub fn bring_in(&mut self, name: &str, active: &mut kq8_core::world::Active) -> bool {
        let Some(p) = self.playing.iter_mut().find(|p| {
            p.name.eq_ignore_ascii_case(name)
                && (matches!(p.source, Source::Own(_))
                    || matches!(p.source, Source::Core(old) if active.world.anims.get(old).is_none_or(|a| a.gone)))
        }) else {
            return false;
        };
        if let Some(index) = active.world.anim_index(name).filter(|&idx| !active.world.anims[idx].gone) {
            p.source = Source::Core(index);
            p.shown = None;
            return true;
        }
        let index = active.world.anims.len();
        let Source::Own(player) = std::mem::replace(&mut p.source, Source::Core(index)) else {
            return false;
        };
        let player = p.at_load.take().unwrap_or(player);
        active.add_anims([AnimObject { player: *player, script: p.script.clone(), gone: false, character: p.character.take(), translucency: None, boulder: None, lava_tile: None, push_tile: None }]);
        true
    }

    /// K-2: a copy of the `KQMonster::add` prototype `prototype` (its
    /// player as loaded and its character), named `name`, for core's
    /// `anims`. `None` if no prototype by that name is kept here.
    pub fn copy_prototype(&self, prototype: &str, name: &str) -> Option<AnimObject> {
        let p = self.playing.iter().find(|p| p.name.eq_ignore_ascii_case(prototype))?;
        let Source::Own(player) = &p.source else { return None };
        let mut player = p.at_load.clone().unwrap_or_else(|| player.clone());
        player.name = name.to_string();
        Some(AnimObject { player: *player, script: p.script.clone(), gone: false, character: p.character.clone(), translucency: None, boulder: None, lava_tile: None, push_tile: None })
    }

    /// K-3: a new character copied from a `KQMonster::add` prototype (core
    /// made it at `index`): drawn as [`Self::spawn_copy`], and its body gets
    /// the prototype's draw-distance test under its own name, so it counts
    /// as near or far and its rules run. Not copied: its mouth pictures and
    /// shadow (none of these creatures speak; ours).
    pub fn spawn_character_copy(
        &mut self,
        commands: &mut Commands,
        prototype: &str,
        name: &str,
        placement: Placement,
        index: usize,
        gpu: (Option<&crate::anim_gpu::AnimGpu>, &mut Assets<ObjectMaterial>),
    ) -> String {
        let (gpu, materials) = gpu;
        let line = self.spawn_copy(commands, prototype, name, placement, index, (gpu, materials));
        let test = self.playing.iter().find(|p| p.name.eq_ignore_ascii_case(prototype)).and_then(|p| p.test.clone());
        let Some(last) = self.playing.last_mut().filter(|p| p.name == name) else { return line };
        #[cfg(feature = "path-tracing")]
        {
            last.lighting = self.lighting_rows.allocate();
            last.bind_lighting(materials);
        }
        match test {
            Some(mut t) => {
                t.name = name.to_string();
                t.hidden = false;
                commands.entity(last.body).insert(t.clone());
                last.test = Some(t);
                format!("{line}; its draw-distance test from {prototype} (K-3)")
            }
            None => format!("{line}; {prototype} has no draw-distance test: never near (K-3)"),
        }
    }

    /// A new copy of an unused object (M5 5d-4, a script's `loadKQ` while
    /// playing): its body and frames from the template's recipe, at its
    /// place, played by core's `anims[index]`. Returns the log line.
    pub fn spawn_copy(
        &mut self,
        commands: &mut Commands,
        template: &str,
        name: &str,
        placement: Placement,
        index: usize,
        (gpu, materials): (Option<&crate::anim_gpu::AnimGpu>, &mut Assets<ObjectMaterial>),
    ) -> String {
        let Some(r) = self.recipes.get(&template.to_ascii_lowercase()) else {
            return format!("copy {name}: no recipe for {template}; not drawn");
        };
        let body = commands.spawn((bevy_transform_from(placement.rotation, placement.position), Visibility::default(), crate::terrain_view::ObjectName(name.to_string()))).id();
        if let Some(c) = crate::scene_lights::CarriedLights::new(r.lights.clone(), bevy_transform_from(placement.rotation, placement.position), r.turn_off_dyn_lighting) {
            commands.entity(body).insert(c);
        }
        let test = r.distance_test.as_ref().map(|t| {
            let mut c = t.another();
            c.name = name.to_string();
            c.hidden = false;
            commands.entity(body).insert(c.clone());
            c
        });
        // Step 4e: drawn the new way too.
        let new_draw = gpu.and_then(|gpu| crate::anim_gpu::Slots::spawn(commands, body, gpu, crate::anim_gpu::List::Objects, r.slots.0.clone(), r.slots.1.clone(), materials, &mut Default::default()));
        let movements: Vec<DrawnMovement> = r.movements.iter().map(|(frames, steps)| DrawnMovement { frames: *frames, steps: steps.clone() }).collect();
        let parts = Vec::new();
        let line = format!(
            "copy {name} of {template}: drawn, {} movement(s), {} part entities, played by the world's rules (M5 5d-4)",
            movements.len(),
            new_draw.as_ref().map_or(0, |s| s.len())
        );
        self.playing.push(Playing {
            name: name.to_string(),
            source: Source::Core(index),
            script: r.script.clone(),
            glide: Default::default(),
            drawn_once_trace: 0,
            rotation: placement.rotation,
            position: placement.position,
            movements,
            body,
            shown: None,
            tracked: false,
            sync_base_collider: false,
            // Its collider (`copies_view::add_collider`) is found by name
            // and moves with its steps (G-3; the death-hall stones).
            collider: None,
            character: None,
            test,
            face: Vec::new(),
            face_name: None,
            lip_images: Vec::new(),
            mouth_shown: 0,
            parts,
            opacity_shown: 1.0,
            own: Default::default(),
            casts: false,
            shadow_mask: 0,
            translucency: 256.0,
            haze_solid: false,
            haze_multiplier: 1.0,
            shadow: None,
            birth_shown: None,
            new_draw,
            #[cfg(feature = "path-tracing")]
            lighting: None,
            texture_names: r.textures.clone(),
            bmp_shown: None,
            bmp_saved: Vec::new(),
            at_load: None,
            own_set: None,
            shown_anim_list: None,
        });
        line
    }

    /// The draw-distance test of a character that just came in (M4 4d-3),
    /// with its body, to be put on it.
    pub fn take_test(&mut self, name: &str) -> Option<(Entity, crate::draw_distance::DistanceTest)> {
        self.playing.iter_mut().find(|p| p.name.eq_ignore_ascii_case(name) && p.test.is_some()).and_then(|p| Some((p.body, p.test.take()?)))
    }

    /// `deleteObject` (3f): its collider is no longer moved.
    pub fn forget_collider(&mut self, name: &str) {
        for p in self.playing.iter_mut().filter(|p| p.name.eq_ignore_ascii_case(name)) {
            p.collider = Some(None);
        }
    }
}

/// Replaces a `Playing` object's GPU `Slots`, movements, texture metadata, and
/// face material handles with `set` (shared by `changeAnmFile` and `Special`
/// `AnimListOn`/`AnimListOff`, `characters.md` rule 22).
fn swap_playing_set(
    commands: &mut Commands,
    p: &mut Playing,
    set: &AltAnmSet,
    gpu: Option<&crate::anim_gpu::AnimGpu>,
    materials: &mut Assets<ObjectMaterial>,
    apply_object_look: bool,
) {
    if let Some(old_nd) = p.new_draw.take() {
        commands.entity(old_nd.root()).despawn();
    }
    let slot_materials: SlotMaterials = if apply_object_look {
        set.slots
            .1
            .iter()
            .map(|(k, h)| {
                (
                    *k,
                    crate::object_light::for_object(
                        materials,
                        h,
                        p.opacity_shown,
                        p.haze_solid,
                        p.haze_multiplier,
                    ),
                )
            })
            .collect()
    } else {
        set.slots.1.clone()
    };
    p.new_draw = gpu.and_then(|g| {
        crate::anim_gpu::Slots::spawn(
            commands,
            p.body,
            g,
            crate::anim_gpu::List::Objects,
            set.slots.0.clone(),
            slot_materials,
            materials,
            &mut Default::default(),
        )
    });
    #[cfg(feature = "path-tracing")]
    p.bind_lighting(materials);
    p.movements = set.drawn_movements.clone();
    p.texture_names = set.textures.clone();
    p.shown = None;
    p.own.clear();
    p.bmp_shown = None;
    p.bmp_saved.clear();
    p.face = match (&p.new_draw, &p.face_name) {
        (Some(nd), Some(f)) => set
            .textures
            .iter()
            .filter(|(_, t)| t.eq_ignore_ascii_case(f))
            .filter_map(|(k, _)| nd.materials.get(k).cloned())
            .collect(),
        _ => Vec::new(),
    };
    p.mouth_shown = u16::MAX;
}

/// The player of `p`: in core, or its own.
fn player<'a>(p: &'a Playing, doors: Option<&'a DoorSim>) -> Option<&'a NamedAnimPlayer> {
    match &p.source {
        Source::Core(i) => doors.and_then(|d| d.active.world.anims.get(*i)).map(|a| &a.player),
        Source::Own(player) => Some(player),
    }
}

/// Builds the objects and returns the ones the world's scripts can reach,
/// in order, for `Active::add_anims` (3i-4). `placed` is
/// `Objects::placed`.
#[allow(clippy::too_many_arguments)]
pub fn spawn_animated(
    commands: &mut Commands,
    animated: Vec<AnimatedAssets>,
    animations: Vec<Animation>,
    placed: &[(kq8_data::objects::Placement, usize, bool)],
    templates: &std::collections::BTreeMap<usize, String>,
    materials: &mut Assets<ObjectMaterial>,
    light: &ObjectLight,
    images: &mut Assets<Image>,
    balls: &crate::draw_distance::ShapeBalls,
    character_lines: &[String],
    main_log: &mut Log,
    gpu: &crate::anim_gpu::AnimGpu,
    swap_looks: &[(String, crate::load::Look)],
    alt_anm_defs: std::collections::BTreeMap<String, Vec<(String, kq8_data::objects::CurrentLoop, usize)>>,
) -> (Vec<AnimObject>, Vec<AnimObject>, Vec<NamedAnimPlayer>, std::collections::BTreeMap<String, NamedAnimPlayer>, std::collections::BTreeMap<String, Vec<DoorMovement>>) {
    let mut log = match Log::create("anim") {
        Ok(l) => l,
        Err(e) => {
            main_log.summary(format!("animated objects: cannot create anim.log: {e}; not started"));
            return (Vec::new(), Vec::new(), Vec::new(), Default::default(), Default::default());
        }
    };
    // Per animation: its number of frames, the materials by index, its
    // length and steps.
    struct Built {
        frames: usize,
        materials: Vec<(i32, Handle<ObjectMaterial>)>,
        duration: f32,
        steps: Vec<GameTransform>,
        moves: bool,
        /// The loop starts at the file's first frame (Q164).
        first_in_file: bool,
        /// Each frame's lights (M1 7c, rule 26b).
        lights: std::sync::Arc<Vec<Vec<kq8_data::shape::ModelLight>>>,
        /// Each material's texture file name (for a character's face).
        textures: Vec<(i32, Option<String>)>,
        /// Its `.kqs` ball (rule 37 (2), M4 4d-7b-5b).
        ball: crate::shadow_view::ModelBall,
        /// Each frame's named parts (`ranged-weapons.md` rule 24, M5 5f-2).
        parts: Vec<kq8_data::shape::FrameParts>,
        /// Its model (step 4).
        source: Option<crate::load::FrameShape>,
    }
    let built: Vec<Built> = animations
        .into_iter()
        .map(|a| {
            let textures = a
                .looks
                .iter()
                .map(|(m, look, _)| match look {
                    crate::load::Look::Texture { name, .. } => (*m, Some(name.rsplit(['/', '\\']).next().unwrap_or(name).to_string())),
                    _ => (*m, None),
                })
                .collect();
            let materials = a.looks.into_iter().map(|(m, look, l)| (m, materials.add(object_material(look, l, light, images)))).collect();
            let frames = a.frame_count;
            let source = a.source.clone();
            let moves = a.frame_transforms.iter().skip(1).any(|t| !is_still(t));
            let ball = crate::shadow_view::ModelBall::of(a.ball);
            Built { frames, materials, duration: a.duration, steps: a.frame_transforms, moves, first_in_file: a.first_in_file, lights: std::sync::Arc::new(a.frame_lights), textures, ball, parts: a.frame_parts, source }
        })
        .collect();
    let mut rng = Rng::new(SEED);
    // Q220 (character-movement.md rule 3): per-world entropy so live play
    // gets a real 50/50 walk/run coin toss (unit tests stay deterministic).
    let world_entropy = {
        let mut z = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(SEED, |d| d.as_nanos() as u64 ^ (d.as_nanos() >> 64) as u64);
        z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    log.detail(format!("characters: per-world RNG entropy {world_entropy:#018x} (character-movement.md rule 3, Q220)"));
    let mut characters: Vec<String> = Vec::new();
    let mut playing = Vec::new();
    #[cfg(feature = "path-tracing")]
    let mut lighting_rows = LightingRows { image: light.model_light.clone(), next: 1 };
    let mut core = Vec::new();
    let mut dormant_core = Vec::new();
    // M5 5d-4: the unused objects' players and recipes (templates),
    // keyed by lower-case `.kq` filename when registered as a template so
    // files sharing a section name (e.g. `gwings.kq` / `gwings2.kq`) stay distinct.
    let mut own_players = Vec::new();
    let mut template_players: std::collections::BTreeMap<String, NamedAnimPlayer> = Default::default();
    let mut recipes = std::collections::BTreeMap::new();
    let mut moving = Vec::new();
    let mut characters_new = 0;
    let mut scenery_count = 0;
    let (mut random, mut switchable) = (0, 0);
    let mut stop_starts: Vec<String> = Vec::new();
    for a in animated {
        let (p, shape_index, unused) = &placed[a.placed];
        // F-6: a template from a start-up placement needs its recipe too.
        let template_file = templates.get(&a.placed);
        let template = template_file.is_some();
        random += usize::from(a.random);
        let opacity = p.opacity();
        let rotation = kq8_data::objects::rotation(p.angles);
        // The movements as core plays them (anim-scripts.md rules 1–10).
        let movements: Vec<DoorMovement> = a
            .movements
            .iter()
            .map(|(name, l, i)| DoorMovement {
                name: name.clone(),
                shape: l.shape.clone(),
                start: l.start,
                speed: l.speed,
                repeat: l.repeat,
                cut_short: l.unknown != 0,
                play_time: built[*i].duration,
                frame_steps: built[*i].steps.clone(),
                first_in_file: built[*i].first_in_file,
                frame_parts: built[*i].parts.clone(),
                cues: l.cues.iter().map(|(phase, action)| Cue { phase: *phase, action: action.clone() }).collect(),
                // characters.md rule 20 (M4 4d-11).
                transitions: l.transitions.clone(),
            })
            .collect();
        // ranged-weapons.md rule 24 (M5 5f-2): where a bolt would start, per
        // frame of each movement that has an `arrow` part (for the checks).
        for m in &movements {
            let arrow: Vec<String> = m
                .frame_parts
                .iter()
                .enumerate()
                .filter_map(|(k, parts)| parts.iter().find(|(n, _)| n.eq_ignore_ascii_case("arrow")).map(|(_, q)| format!("{k}: ({:.0}, {:.0}, {:.0})", q.p[0], q.p[1], q.p[2])))
                .collect();
            if !arrow.is_empty() {
                log.detail(format!("[{}] '{}' ({} frames) part arrow by frame: {}", p.name, m.name, m.frames(), arrow.join(", ")));
            }
        }
        let names = (a.anim_names.0.as_deref(), a.anim_names.1.as_deref());
        // anim-scripts.md rule 3 as corrected 2026-10-19 (M4 4d-8): both
        // names start as `Stop`, the keys replace them.
        let mut player = NamedAnimPlayer::new(&p.name, movements, a.current, Placement { rotation, position: p.position }).with_stop_names(names.0, names.1).with_anim_pos(a.anim_pos);
        // anim-scripts.md rule 11 (M5 5d-1).
        player.once = a.once;
        if player.current != a.current {
            let was = player.movements.get(a.current).map_or("none", |m| m.name.as_str()).to_string();
            stop_starts.push(format!("{} starts on '{}' (movement {}), not '{was}' (movement {}): no currAnimName, so the name Stop (anim-scripts.md rule 3 corrected)", p.name, player.movement().map_or("none", |m| m.name.as_str()), player.current, a.current));
        }
        if a.random {
            player = player.with_random_start(&mut rng);
        }
        let loops_move_base = a.character.is_some() || a.lava_tile || player.has_play_once_only_root_motion();
        player.loops_move_base = loops_move_base;
        if loops_move_base && a.character.is_none() && !a.lava_tile {
            log.detail(format!("[{}] play-once root motion accumulates on base (objects.md rule 1)", p.name));
        }
        // Q164: its walk and run speeds by `objects.md` "Loops" rule 6a.
        if a.character.is_some() {
            let speeds: Vec<String> = player
                .movements
                .iter()
                .filter(|m| m.repeat && (m.name.eq_ignore_ascii_case("walk") || m.name.eq_ignore_ascii_case("run")))
                .map(|m| format!("{} {:.0} units/s ({} frames, {:.4} s, from the file's first frame: {})", m.name, m.loop_ground_speed(m.speed), m.frames(), m.play_time, m.first_in_file))
                .collect();
            if !speeds.is_empty() {
                log.detail(format!("[{}] character speeds (objects.md \"Loops\" rule 6a): {}", p.name, speeds.join("; ")));
            }
        }
        let mut body = commands.spawn((bevy_transform_from(rotation, p.position), Visibility::default(), crate::terrain_view::ObjectName(p.name.clone())));
        // A character not born yet (characters.md rule 16): not drawn;
        // only with H, as hidden objects.
        let unborn = a.character.as_ref().is_some_and(|c| c.unborn);
        if *unused || !p.drawn() || unborn {
            body.insert((Visibility::Hidden, ShownWithH));
        }
        // Draw distance (M1 6h); unused objects are only shown with H.
        // A character's ball is its rule-9 box.
        // A character's states (M4 4d-3).
        let mut character = a.character.as_ref().map(|c| {
            let has_birth = c.keys.class != kq8_data::characters::Class::MandragorRoot && a.movements.iter().any(|(n, _, _)| n.eq_ignore_ascii_case("Birth"));
            Box::new(kq8_core::character::Character::new(
                c.keys.class == kq8_data::characters::Class::GeometryTalker,
                c.keys.flags,
                c.birth_delay,
                has_birth,
                c.keys.no_turn,
                c.keys.gravity,
                kq8_core::character::Character::seed_for(&p.name) ^ world_entropy,
            ))
        });
        let start_shape = a.movements.get(player.current).map(|(_, l, _)| l.shape.as_str());
        // characters.md rule 8 (M4 4d-6b-2): its mover.
        if let (Some(ch), Some(c)) = (character.as_deref_mut(), &a.character) {
            let k = &c.keys;
            ch.flying = k.flying;
            ch.mouth_moves = k.class == kq8_data::characters::Class::Death;
            // characters.md rule 16 (T-1b): PreBirth loops visibly in Birth.
            ch.pre_birth = a.movements.iter().any(|(n, _, _)| n.eq_ignore_ascii_case("PreBirth"));
            // fighting.md 7a (T-1): the tower skeleton's own values; it
            // enters the world at the start (game time 0).
            if k.class == kq8_data::characters::Class::TowerSkeleton {
                ch.tower = Some(kq8_core::tower_skeleton::TowerSkeleton::new(k.real_alarm, k.stun_pause, k.react_pause, 0.0));
            }
            if k.class == kq8_data::characters::Class::MandragorTree {
                ch.gravity = false;
                ch.mandragore_tree = Some(kq8_core::mandragore::MandragorTree::new(k.root_down_count, k.max_roots));
            }
            if k.class == kq8_data::characters::Class::MandragorRoot {
                ch.gravity = false;
                ch.mandragore_root = Some(kq8_core::mandragore::MandragorRoot::new(k.root_offset, k.rebirth_delay, k.too_close, k.repel_dist));
            }
            if k.class == kq8_data::characters::Class::DragonHead {
                let orig_hp = c.fight.as_ref().map_or(600, |f| f.stats[0]);
                ch.dragon_head = Some(kq8_core::dragon::DragonHead::new(k.dead_pause, k.bite_rad, k.fire_file.clone(), orig_hp));
            }
            if k.class == kq8_data::characters::Class::DragonBody {
                ch.dragon_body = true;
            }
            if k.class == kq8_data::characters::Class::Lucreto {
                ch.lucreto = Some(kq8_core::lucreto::Lucreto::new(k.change_dist, k.move_time, a.initially_hidden));
            }
            ch.hits_buildings = k.collider_mask & 0x8 != 0;
            // M4 4d-12-3: what Connor's scene needs to make it solid.
            (ch.collision_type, ch.collision_mask) = (k.collider_type, k.collider_mask);
            ch.collision_shape = k.collision_shape;
            ch.bounds = balls.character_box(&p.name, c.box_type.as_deref(), start_shape);
            // character-movement.md (M5 5a-4): its rules; home = where it
            // was placed; the eye at the top of its box (rule 20).
            let eye = ch.bounds.map_or(1000.0, |(_, max)| max[2]);
            let has_hide = k.class != kq8_data::characters::Class::MandragorRoot && a.movements.iter().any(|(n, _, _)| n.eq_ignore_ascii_case("hide"));
            ch.unborn = c.unborn;
            let mut ai = kq8_core::character_ai::Ai::new(c.ai.clone(), p.position, eye, has_hide);
            // fighting.md rule 2 (M5 5c-1): its stats.
            ch.fight = c.fight.clone().map(|s| {
                let mut f = kq8_core::fight::Fight::new(s);
                f.combat_scaled = c.combat_scaled;
                f
            });
            ai.has_birth = a.movements.iter().any(|(n, _, _)| n.eq_ignore_ascii_case("Birth"));
            ch.ai = Some(ai);
            let keep = match p.keep_on_ground {
                kq8_data::objects::KeepOnGround::Floor => -1,
                kq8_data::objects::KeepOnGround::Surface => 1,
                kq8_data::objects::KeepOnGround::Off => 0,
            };
            let step = kq8_core::connor_mover::STEP;
            let steps = (k.step_up.unwrap_or(step), k.step_down.unwrap_or(step));
            ch.mover = Some(Box::new(match ch.bounds {
                Some((min, max)) => kq8_core::connor_mover::Mover::character(
                    p.position,
                    ch.gravity,
                    min,
                    max,
                    (k.collider_type, k.collider_mask),
                    steps,
                    keep,
                ),
                None => kq8_core::connor_mover::Mover::character_no_shape(
                    p.position,
                    ch.gravity,
                    k.collider_type,
                    steps,
                    keep,
                ),
            }));
        }
        let mut base_test = match &a.character {
            Some(c) => balls.test_character(p, c.box_type.as_deref(), start_shape),
            None => crate::draw_distance::DistanceTest { animated: true, ..balls.test_at(p, *shape_index) },
        };
        let scenery = animated_scenery_bounds(
            light.haze_buffer.is_enhanced_launch(),
            a.character.is_some() || base_test.character,
            a.boulder || a.lava_tile || a.push_tile.is_some(),
            a.movements.iter().map(|(_, _, i)| built[*i].ball),
            Some((base_test.centre, base_test.radius)),
        );
        base_test.scenery = scenery;
        let is_scenery = scenery.is_some();
        if let Some((centre, radius)) = scenery {
            scenery_count += 1;
            log.detail(format!(
                "[{}] extended animated scenery: visual ball centre ({:.2}, {:.2}, {:.2}) m, radius {:.0} (test radius {:.0})",
                p.name, centre.x, centre.y, centre.z, radius, base_test.radius
            ));
        }
        let prepared_test = (*unused).then(|| base_test.clone());
        // The lights it carries (M1 7c), by the movement and frame shown.
        // Dormant objects (`lightng.kq`) carry them too so they emit as soon
        // as `bring_in` inserts their `DistanceTest` (T4-4).
        let lights: Vec<std::sync::Arc<Vec<Vec<kq8_data::shape::ModelLight>>>> = a.movements.iter().map(|(_, _, i)| built[*i].lights.clone()).collect();
        if let Some(c) = crate::scene_lights::CarriedLights::new(lights.clone(), bevy_transform_from(rotation, p.position), p.turn_off_dyn_lighting) {
            body.insert(c);
        }
        if !*unused {
            let mut test = base_test.clone();
            if let Some(c) = &a.character {
                if c.unborn {
                    // Rule 16: groupsAlways plus bit 1 only, no draw
                    // or collider bits (its own again once risen).
                    test.born_groups = Some(test.groups);
                    test.groups = [p.groups_always | 1, 0, 0];
                }
                let l = &a.movements[player.current].1;
                characters.push(format!(
                    "[{}] {}: from {}; at ({:.0}, {:.0}, {:.0}) heading {:.2}; {} movements, shown at load '{}' ({} {} speed {} repeat {} cut short {}); flags {:#x}{}{}; ball from {} (centre ({:.0}, {:.0}, {:.0}) m, radius {:.0}); wanders {}; birthDelay {}{}{}{}; movement rules: {}",
                    p.name,
                    c.keys.class.name(),
                    c.from,
                    p.position[0],
                    p.position[1],
                    p.position[2],
                    p.angles[2],
                    a.movements.len(),
                    a.movements[player.current].0,
                    l.shape,
                    l.sequence,
                    l.speed,
                    l.repeat,
                    l.unknown != 0,
                    c.keys.flags,
                    if c.keys.no_turn { ", noTurn" } else { "" },
                    if c.keys.gravity { "" } else { ", gravity off" },
                    test.ball_from,
                    test.centre.x,
                    test.centre.y,
                    test.centre.z,
                    test.radius,
                    c.wanders,
                    c.birth_delay,
                    if c.unborn { "; has Birth: NOT DRAWN until born (rule 16)" } else { "" },
                    c.lips.as_ref().map_or(String::new(), |l| format!("; lips [{}] face {}", l.section, l.face)),
                    c.skin.as_ref().map_or(String::new(), |(f, t)| format!("; skin {f} -> {t}")),
                    c.ai.describe(),
                ));
            }
            body.insert(test);
        }
        let body = body.id();
        // A character's mouth (M4 4d-5, rule 25): its own copy of every
        // material showing the face texture, in every movement, so the
        // shape is kept across movements and not shared with others.
        let face_name = a.character.as_ref().and_then(|c| c.lips.as_ref()).map(|l| l.face.clone());
        let lip_images: Vec<Option<Handle<Image>>> = a
            .lip_looks
            .iter()
            .map(|l| match l {
                Some(crate::load::Look::Texture { width, height, rgba, .. }) => {
                    Some(images.add(crate::object_light::texture_image(*width, *height, rgba.clone(), bevy::image::ImageAddressMode::Repeat)))
                }
                _ => None,
            })
            .collect();
        let parts = Vec::new();
        // Steps 4b, 4d, 4e: every animated object is drawn the new way
        // too (the unused ones, copy templates, only with H; their copies
        // from the recipe).
        let is_dragon_part = a.character.as_ref().is_some_and(|c| {
            matches!(
                c.keys.class,
                kq8_data::characters::Class::DragonBody | kq8_data::characters::Class::DragonHead
            )
        });
        let mut chains_cutout_img: Option<Handle<Image>> = None;
        let mut chains_cutout_mats = 0usize;
        let mut chains_zeroed_px = 0usize;
        let mut own = SlotMaterials::new();
        for (_, _, i) in &a.movements {
            for (m, h) in &built[*i].materials {
                let is_chains = is_dragon_part
                    && built[*i]
                        .textures
                        .iter()
                        .any(|(tm, name)| *tm == *m && name.as_deref().is_some_and(|t| t.eq_ignore_ascii_case("chains.bmp")));
                let mut handle = crate::object_light::for_object(materials, h, opacity, p.haze_solid, p.haze_multiplier);
                if is_chains || is_scenery {
                    if let Some(mut mat) = materials.get(&handle).cloned() {
                        if is_chains {
                            chains_zeroed_px += crate::object_light::apply_black_cutout(&mut mat, images, &mut chains_cutout_img);
                            chains_cutout_mats += 1;
                        }
                        if is_scenery {
                            mat.settings.scenery = 1;
                        }
                        handle = materials.add(mat);
                    }
                }
                own.push(((*i, *m), handle));
            }
        }
        if chains_cutout_mats > 0 {
            log.detail(format!(
                "[{}] chains.bmp 0x1000 colour-key cutout applied across {chains_cutout_mats} material(s): zeroed {chains_zeroed_px} black pixel(s), lighting=none, cutout=1 (fighting.md 7c, models-and-textures.md)",
                p.name
            ));
        }
        let slot_movements: Vec<SlotMovement> = a.movements.iter().map(|(_, _, i)| (*i, built[*i].source.clone(), built[*i].ball)).collect();
        let new_draw = crate::anim_gpu::Slots::spawn(commands, body, gpu, crate::anim_gpu::List::Objects, slot_movements.clone(), own.clone(), materials, &mut Default::default());
        characters_new += usize::from(a.character.is_some() && new_draw.is_some());
        // Step 4d: the new way's face materials take the mouth shapes too.
        let new_faces: Vec<Handle<ObjectMaterial>> = match (&new_draw, &face_name) {
            (Some(nd), Some(f)) => a
                .movements
                .iter()
                .flat_map(|(_, _, i)| built[*i].textures.iter().filter(|(_, t)| t.as_ref().is_some_and(|t| t.eq_ignore_ascii_case(f))).map(move |(m, _)| (*i, *m)))
                .filter_map(|k| nd.materials.get(&k).cloned())
                .collect(),
            _ => Vec::new(),
        };
        let drawn: Vec<DrawnMovement> = a
            .movements
            .iter()
            .map(|(_, _, i)| DrawnMovement { frames: built[*i].frames, steps: if built[*i].moves { built[*i].steps.clone() } else { Vec::new() } })
            .collect();
        let recipe: Vec<(usize, Vec<GameTransform>)> = drawn.iter().map(|d| (d.frames, d.steps.clone())).collect();
        // Batch 2 D-6: each material's original texture name, keyed as
        // its drawing's materials are (deduplicated per `(shape, material)`
        // so shared `.kqs` movements like `dragworm.anm`'s `dw_stop.KQS`
        // do not swap and overwrite the same material twice).
        let texture_names: Vec<((usize, i32), String)> = dedup_texture_names(
            a.movements.iter().flat_map(|(_, _, i)| built[*i].textures.iter().filter_map(move |(m, t)| t.as_ref().map(|t| ((*i, *m), t.clone())))).collect(),
        );
        // K-3: a KQMonster::add prototype (a character) is copied too.
        let own_set = a.character.is_some().then(|| AltAnmSet {
            core_movements: Vec::new(),
            drawn_movements: drawn.clone(),
            slots: (slot_movements.clone(), own.clone()),
            textures: texture_names.clone(),
        });
        let prototype = p.name.ends_with(kq8_core::world::ADD_PROTOTYPE);
        if (*unused || template) && (a.character.is_none() || prototype) {
            let distance_test = Some(prepared_test.clone().unwrap_or(base_test));
            let built_recipe = Recipe { movements: recipe, script: a.script.clone(), slots: (slot_movements, own), textures: texture_names.clone(), lights, turn_off_dyn_lighting: p.turn_off_dyn_lighting, distance_test };
            if let Some(file_key) = template_file {
                template_players.insert(file_key.clone(), player.clone());
                recipes.insert(file_key.clone(), built_recipe.clone());
            }
            if prototype || (*unused && a.character.is_none()) {
                recipes.entry(p.name.to_ascii_lowercase()).or_insert(built_recipe);
            }
        }
        // Whole-object steps of the movement shown at load: how far the
        // chained pose goes over the loop.
        let b = &built[a.movements[player.current].2];
        let mut reach = String::from("none");
        if b.moves {
            let (mut far, mut turn) = (0.0f32, 0.0f32);
            for k in 0..b.steps.len() {
                let pose = pose_at_frame(&b.steps, k);
                far = far.max(pose.p.iter().map(|v| v * v).sum::<f32>().sqrt());
                turn = turn.max(kq8_core::door::turn_degrees(&pose).abs());
            }
            let last = pose_at_frame(&b.steps, b.steps.len().saturating_sub(1));
            reach = format!(
                "up to {far:.1} units and {turn:.1} deg about z; at the last frame ({:.1}, {:.1}, {:.1}), {:.1} deg",
                last.p[0],
                last.p[1],
                last.p[2],
                kq8_core::door::turn_degrees(&last)
            );
            moving.push(p.name.clone());
        }
        let (_, l, _) = &a.movements[player.current];
        let more = if a.movements.len() > 1 {
            switchable += 1;
            format!("; movements {:?}", a.movements.iter().map(|(n, _, _)| n.as_str()).collect::<Vec<_>>())
        } else {
            String::new()
        };
        log.detail(format!(
            "[{}] {} frames, {:.4} s, start {} speed {} repeat {} random {} -> phase {:.4} speed {:.4}, frame {}; whole-object steps: {reach}{}{more}",
            p.name,
            b.frames,
            b.duration,
            l.start,
            l.speed,
            l.repeat,
            a.random,
            player.phase,
            player.speed(),
            player.frame(),
            if *unused || !p.drawn() { "; hidden (H)" } else { "" }
        ) + if player.current_name.is_empty() && player.waiting.is_some() {
            // anim-scripts.md rule 3 (Q85).
            "; no currAnimName: the first update starts the waiting movement plainly (phase from its loop= line, its own speed; the random part is lost)"
        } else {
            ""
        });
        let tracked = TRACKED.iter().any(|t| t.eq_ignore_ascii_case(&p.name));
        let at_load = unused.then(|| Box::new(player.clone()));
        let source = if *unused {
            if a.character.is_none() {
                own_players.push(player.clone());
            }
            dormant_core.push(AnimObject { player: player.clone(), script: a.script.clone(), gone: false, character: character.clone(), translucency: None, boulder: None, lava_tile: None, push_tile: None });
            Source::Own(Box::new(player))
        } else {
            let boulder = a.boulder.then(|| kq8_core::world::BoulderState {
                prev_pos: p.position,
                forced_active: false,
                frozen: false,
            });
            let lava_tile = a.lava_tile.then(kq8_core::lava_tile::LavaTileState::default);
            let push_tile = a.push_tile.map(kq8_core::push_tile::PushTile::new);
            core.push(AnimObject { player, script: a.script.clone(), gone: false, character: character.take(), translucency: None, boulder, lava_tile, push_tile });
            Source::Core(core.len() - 1)
        };
        playing.push(Playing {
            name: p.name.clone(),
            source,
            script: a.script.clone(),
            glide: Default::default(),
            drawn_once_trace: 0,
            rotation,
            position: p.position,
            movements: drawn,
            body,
            shown: None,
            tracked,
            sync_base_collider: a.boulder || a.lava_tile || a.push_tile.is_some() || loops_move_base,
            collider: None,
            character,
            test: prepared_test,
            face: new_faces,
            face_name,
            lip_images,
            mouth_shown: 0,
            parts,
            opacity_shown: opacity,
            own: Default::default(),
            casts: a.character.as_ref().is_some_and(|c| c.keys.shadow_mask != 0 && p.translucency >= 256.0),
            shadow_mask: a.character.as_ref().map_or(0, |c| c.keys.shadow_mask),
            translucency: p.translucency,
            haze_solid: p.haze_solid,
            haze_multiplier: p.haze_multiplier,
            shadow: None,
            birth_shown: a.character.is_some().then_some(!unborn),
            new_draw,
            #[cfg(feature = "path-tracing")]
            lighting: lighting_rows.allocate(),
            texture_names,
            bmp_shown: None,
            bmp_saved: Vec::new(),
            at_load,
            own_set,
            shown_anim_list: None,
        });
    }
    #[cfg(feature = "path-tracing")]
    for p in &playing {
        p.bind_lighting(materials);
    }
    let new_way = playing.iter().filter(|p| p.new_draw.is_some()).count();
    let slots: usize = playing.iter().filter_map(|p| p.new_draw.as_ref()).map(|n| n.len()).sum();
    main_log.summary(format!(
        "animated objects drawn from the compact data (Animation memory step 4): {new_way} of {} (characters among them: {characters_new}), {slots} part entities",
        playing.len()
    ));
    main_log.summary(format!(
        "animated objects: {} playing ({} run by the world's scripts, {} with more than one movement, {} with a random start and speed, flags bit 8, {scenery_count} extended scenery), {} different loops; whole-object steps in {} objects {moving:?}; log in {}",
        playing.len(),
        core.len(),
        switchable,
        random,
        built.len(),
        moving.len(),
        log.path().display()
    ));
    main_log.summary(format!("animated objects and characters: {} start on another movement than the loader's because the names start as Stop (M4 4d-8); listed in the log", stop_starts.len()));
    for line in &stop_starts {
        main_log.detail(format!("names Stop: {line}"));
    }
    // Characters (M4 4d-2): one line each, and the loader's lines.
    let mut clog = Log::create("characters").ok();
    let drawn = characters.len();
    if let Some(c) = clog.as_mut() {
        for line in character_lines.iter().chain(&characters) {
            c.detail(line);
        }
    }
    main_log.summary(format!(
        "characters: {drawn} drawn from their movement lists ({} not born yet: hidden), {} loader notes; log in kq8-artifacts/logs/characters.log",
        characters.iter().filter(|l| l.contains("NOT DRAWN")).count(),
        character_lines.len()
    ));
    let fight = Log::create("fight").ok();
    if let Some(f) = fight.as_ref() {
        main_log.summary(format!("fight: log in {}", f.path().display()));
    }
    // Batch 2 D-6: the pictures `changeBmp` swaps in.
    let swap_images = swap_looks
        .iter()
        .filter_map(|(n, l)| match l {
            crate::load::Look::Texture { width, height, rgba, .. } => Some((n.to_ascii_lowercase(), images.add(crate::object_light::texture_image(*width, *height, rgba.clone(), bevy::image::ImageAddressMode::Repeat)))),
            _ => None,
        })
        .collect();
    let alt_anms: std::collections::BTreeMap<String, AltAnmSet> = alt_anm_defs
        .into_iter()
        .map(|(key, defs)| {
            let core_movements: Vec<DoorMovement> = defs
                .iter()
                .map(|(name, l, i)| DoorMovement {
                    name: name.clone(),
                    shape: l.shape.clone(),
                    start: l.start,
                    speed: l.speed,
                    repeat: l.repeat,
                    cut_short: l.unknown != 0,
                    play_time: built[*i].duration,
                    frame_steps: built[*i].steps.clone(),
                    first_in_file: built[*i].first_in_file,
                    frame_parts: built[*i].parts.clone(),
                    cues: l.cues.iter().map(|(phase, action)| Cue { phase: *phase, action: action.clone() }).collect(),
                    transitions: l.transitions.clone(),
                })
                .collect();
            let drawn_movements: Vec<DrawnMovement> = defs
                .iter()
                .map(|(_, _, i)| DrawnMovement {
                    frames: built[*i].frames,
                    steps: if built[*i].moves { built[*i].steps.clone() } else { Vec::new() },
                })
                .collect();
            let slot_movements: Vec<SlotMovement> = defs.iter().map(|(_, _, i)| (*i, built[*i].source.clone(), built[*i].ball)).collect();
            let mut own = Vec::new();
            for (_, _, i) in &defs {
                for (m, h) in &built[*i].materials {
                    own.push(((*i, *m), h.clone()));
                }
            }
            let textures: Vec<((usize, i32), String)> = dedup_texture_names(
                defs.iter()
                    .flat_map(|(_, _, i)| built[*i].textures.iter().filter_map(move |(m, t)| t.as_ref().map(|t| ((*i, *m), t.clone()))))
                    .collect(),
            );
            (key, AltAnmSet { core_movements, drawn_movements, slots: (slot_movements, own), textures })
        })
        .collect();
    let core_alt_anms: std::collections::BTreeMap<String, Vec<DoorMovement>> = alt_anms
        .iter()
        .map(|(k, v)| (k.clone(), v.core_movements.clone()))
        .collect();
    commands.insert_resource(AnimSim {
        #[cfg(feature = "path-tracing")]
        lighting_rows,
        playing, recipes, alt_anms, swap_images, updates: 0, log, characters: clog, fight });
    (core, dormant_core, own_players, template_players, core_alt_anms)
}

/// One update (15 per second), after `door_step` has run core's update:
/// unused objects move their own loops; an object whose shown movement
/// moves it takes its collider along (3r-4) and sweeps against Connor for
/// `ConnorCollision` (`connor-collision.md` rules 5-9, 18-19, 21).
pub fn anim_step(
    sim: Option<ResMut<AnimSim>>,
    colliders: Option<ResMut<ObjectColliders>>,
    doors: Option<ResMut<DoorSim>>,
    connor: Option<Res<crate::connor_view::ConnorSim>>,
) {
    let Some(mut sim) = sim else { return };
    let sim = &mut *sim;
    sim.updates += 1;
    let n = sim.updates;
    let mut doors = doors;
    // characters.log (M4 4d-3): core's lines, and every 10 s how many
    // characters are in each state.
    if let Some(d) = doors.as_mut() {
        // fight.log (M5 5c): core's fight lines.
        let fight = std::mem::take(&mut d.active.world.fight_log);
        if let Some(log) = sim.fight.as_mut() {
            for l in fight {
                log.detail(l);
            }
        }
        let lines = std::mem::take(&mut d.active.world.character_log);
        if let Some(log) = sim.characters.as_mut() {
            for l in lines {
                log.detail(l);
            }
            if n % 150 == 0 {
                let w = &d.active.world;
                let mut states: std::collections::BTreeMap<String, usize> = Default::default();
                for c in w.anims.iter().filter(|a| !a.gone).filter_map(|a| a.character.as_deref()) {
                    let key = if c.first_update.is_none() { "not updated yet".to_string() } else { format!("{:?}", c.state) };
                    *states.entry(key).or_default() += 1;
                }
                log.detail(format!("update {}: characters near or far now: {}; by state {states:?}", w.updates, w.characters_in_range.len()));
            }
        }
    }
    let mut colliders = colliders;
    let connor_target = connor.as_ref().map(|c| (c.mover.position, c.mover.balls.clone()));
    let mut connor_touches: Vec<(String, [f32; 3], u32)> = Vec::new();
    for p in &mut sim.playing {
        if let Source::Own(player) = &mut p.source {
            // U-3 (object-lighting.md rule 37): not while frozen.
            if !doors.as_deref().is_some_and(|d| d.active.world.frozen.contains(&p.name.to_ascii_lowercase())) {
                player.advance(1.0 / kq8_core::UPDATES_PER_SECOND as f32);
            }
        }
        let Some(player) = player(p, doors.as_deref()) else { continue };
        let (movement, frame, loops_move_base) = (player.current, player.frame(), player.loops_move_base);
        // From the place core keeps (a `move` or `KQMoveEvent` changes it;
        // G-3), as the drawing does.
        let base = player.base;
        if p.tracked && n <= TRACK_UPDATES {
            sim.log.detail(format!("update {n} [{}] phase {:.4} frame {}{}", p.name, player.phase, frame, if player.has_ended() { " finished" } else { "" }));
        }
        let Some(drawn) = p.movements.get(movement) else { continue };
        if !p.sync_base_collider && drawn.steps.is_empty() {
            continue;
        }
        let Some(colliders) = colliders.as_mut() else { continue };
        let slot = *p.collider.get_or_insert_with(|| {
            let found: Vec<usize> = colliders.0.iter().enumerate().filter(|(_, c)| c.name == p.name).map(|(i, _)| i).collect();
            match found[..] {
                [i] => {
                    sim.log.detail(format!("[{}] its collider moves with it (objects.md Q51 rule 5)", p.name));
                    Some(i)
                }
                [] => {
                    sim.log.detail(format!("[{}] has no collider: nothing to move", p.name));
                    None
                }
                _ => {
                    sim.log.detail(format!("[{}] {} colliders by that name: none moved", p.name, found.len()));
                    None
                }
            }
        });
        let Some(i) = slot else { continue };
        // Switched off (out of the collision world, or deleted): stays off.
        if colliders.0[i].min == colliders.0[i].max {
            continue;
        }
        let frame = frame.min(drawn.frames.saturating_sub(1));
        let mut pose = pose_at_frame(&drawn.steps, frame);
        if loops_move_base {
            pose.p = [0.0; 3];
        }
        let (rotation, position) = combine(&pose, &base.rotation, base.position);
        let old_pos = colliders.0[i].placement.position;
        colliders.0[i].placement = kq8_core::collide::Placement { rotation, position };
        if let Some((cpos, ref cballs)) = connor_target {
            let b = &colliders.0[i];
            if b.kind.collision_mask & kq8_core::collide::CONNOR_TYPE != 0
                && doors.as_deref().is_some_and(|d| d.active.world.con_collision.contains(&p.name.to_ascii_lowercase()))
            {
                if let Some(normal) = kq8_core::collide::moving_object_hits_connor(b.min, b.max, old_pos, position, cpos, cballs) {
                    sim.log.detail(format!(
                        "update {n} [{}] moved ({:.0}, {:.0}, {:.0}) -> ({:.0}, {:.0}, {:.0}) and hit Connor at ({:.0}, {:.0}, {:.0}), normal ({:.2}, {:.2}, {:.2}) (connor-collision.md rules 5-9, 18-19)",
                        p.name, old_pos[0], old_pos[1], old_pos[2], position[0], position[1], position[2], cpos[0], cpos[1], cpos[2], normal[0], normal[1], normal[2]
                    ));
                    connor_touches.push((p.name.clone(), normal, b.kind.collision_mask));
                }
            }
        }
        if n % 15 == 0 && n <= 150 {
            sim.log.detail(format!(
                "update {n} [{}] frame {frame}: collider at ({:.0}, {:.0}, {:.0})",
                p.name, position[0], position[1], position[2]
            ));
        }
    }
    if let Some(d) = doors.as_mut() {
        for (name, normal, mask) in connor_touches {
            d.active.connor_touch(&name, normal, mask);
        }
    }
}

/// Each object shows its current movement's frame (and pose, if that
/// movement moves it).
#[allow(clippy::too_many_arguments)]
pub fn anim_draw(
    mut commands: Commands,
    sim: Option<ResMut<AnimSim>>,
    doors: Option<Res<DoorSim>>,
    mut transforms: Query<&mut Transform>,
    mut visibility: Query<&mut Visibility>,
    mut carried: Query<&mut crate::scene_lights::CarriedLights>,
    mut materials: ResMut<Assets<ObjectMaterial>>,
    mut part_materials: Query<&mut MeshMaterial3d<ObjectMaterial>>,
    gpu: Option<Res<crate::anim_gpu::AnimGpu>>,
    fixed: Res<Time<Fixed>>,
) {
    let Some(mut sim) = sim else { return };
    let doors = doors.as_deref();
    let sim = &mut *sim;
    let ahead = crate::smooth_view::ahead(&fixed);
    let smooth = crate::smooth_view::on();
    let (update, a) = (doors.map_or(sim.updates, |d| d.active.world.updates), fixed.overstep_fraction());
    for p in &mut sim.playing {
        // makeTranslucent (characters.md rule 22, M4): every material of
        // every part at n / 255, at once (objects.md "See-through
        // objects" rule 2); the object gets its own copies first.
        let wanted = match (&p.source, doors) {
            (Source::Core(i), Some(d)) => d.active.world.anims.get(*i).and_then(|a| a.translucency),
            _ => None,
        };
        if let Some(n) = wanted {
            let opacity = if n >= 256.0 { 1.0 } else { (n / 255.0).clamp(0.0, 1.0) };
            if opacity != p.opacity_shown {
                let mut changed = 0;
                // Shared material → this object's copy (one per material).
                let mut copies: std::collections::HashMap<AssetId<ObjectMaterial>, Handle<ObjectMaterial>> = Default::default();
                for e in &p.parts {
                    let Ok(mut mm) = part_materials.get_mut(*e) else { continue };
                    let id = mm.0.id();
                    if !p.own.contains_key(&id) {
                        let Some(m) = materials.get(&mm.0).cloned() else { continue };
                        // Its alpha at opacity 1: the colour's, undone.
                        let full = if p.opacity_shown > 0.0 && m.alpha_mode == AlphaMode::Blend { m.settings.base_colour.w / p.opacity_shown } else { m.settings.base_colour.w };
                        if p.face.iter().any(|h| h.id() == id) {
                            // Already its own (the mouth's copies, 4d-5).
                            p.own.insert(id, (mm.0.clone(), full));
                        } else {
                            let h = copies.entry(id).or_insert_with(|| materials.add(m)).clone();
                            p.own.insert(h.id(), (h.clone(), full));
                            mm.0 = h;
                        }
                    }
                    changed += 1;
                }
                // Step 4: the new way's materials get own copies too.
                if let Some(nd) = p.new_draw.as_mut() {
                    for h in nd.materials.values_mut() {
                        if p.own.contains_key(&h.id()) {
                            continue;
                        }
                        let Some(m) = materials.get(&*h).cloned() else { continue };
                        let full = if p.opacity_shown > 0.0 && m.alpha_mode == AlphaMode::Blend { m.settings.base_colour.w / p.opacity_shown } else { m.settings.base_colour.w };
                        if p.face.iter().any(|f| f.id() == h.id()) {
                            // Already its own (the mouth's, 4d).
                            p.own.insert(h.id(), (h.clone(), full));
                            continue;
                        }
                        let copy = materials.add(m);
                        p.own.insert(copy.id(), (copy.clone(), full));
                        *h = copy;
                    }
                    nd.forget_shown();
                }
                for (h, full) in p.own.values() {
                    if let Some(mut m) = materials.get_mut(h) {
                        m.settings.base_colour.w = full * opacity;
                        m.alpha_mode = if opacity < 1.0 { AlphaMode::Blend } else { AlphaMode::Opaque };
                    }
                }
                if let Some(log) = sim.characters.as_mut() {
                    log.detail(format!("update {}: {}: makeTranslucent {n}: opacity {:.3} -> {opacity:.3} on {changed} part(s), {} own material(s) (rule 22)", sim.updates, p.name, p.opacity_shown, p.own.len()));
                }
                p.opacity_shown = opacity;
            }
        }
        // characters.md rule 22 / anim-scripts.md rule 16 (Q214): swap GPU
        // Slots before mouth texture updates so `swap_playing_set` resetting
        // `mouth_shown = u16::MAX` re-applies the current mouth shape on the
        // same frame.
        let (wanted_list, is_anim_list) = match (&p.source, doors) {
            (Source::Core(i), Some(d)) => d
                .active
                .world
                .anims
                .get(*i)
                .and_then(|a| {
                    let c = a.character.as_deref()?;
                    let k = c.displayed_anm_file(&a.player).map(str::to_string);
                    Some((k, c.active_anim_list.is_some()))
                })
                .unwrap_or((None, false)),
            _ => (None, false),
        };
        if wanted_list != p.shown_anim_list {
            let label = if is_anim_list { "AnimListOn" } else { "changeAnmFile" };
            let msg = match &wanted_list {
                Some(key) => match sim.alt_anms.get(key) {
                    Some(set) => {
                        swap_playing_set(&mut commands, p, set, gpu.as_deref(), &mut materials, true);
                        let look = if p.opacity_shown < 1.0 {
                            format!(", opacity {:.3}", p.opacity_shown)
                        } else {
                            String::new()
                        };
                        format!("{label} -> '{key}' ({} movement(s){look})", set.drawn_movements.len())
                    }
                    None => format!("{label} -> '{key}' (not in sim.alt_anms; unchanged)"),
                },
                None => match p.own_set.clone() {
                    Some(own) => {
                        swap_playing_set(&mut commands, p, &own, gpu.as_deref(), &mut materials, false);
                        "AnimListOff -> restored own movement list".to_string()
                    }
                    None => "AnimListOff (no saved own_set; unchanged)".to_string(),
                },
            };
            if let Some(log) = sim.characters.as_mut() {
                log.detail(format!("update {}: {}: {msg} (characters.md rule 22, Q214)", sim.updates, p.name));
            }
            p.shown_anim_list = wanted_list;
        }
        // A character's mouth shape (M4 4d-5, rule 25): lip<n> on its face.
        let mouth = match (&p.source, doors) {
            (Source::Core(i), Some(d)) => d.active.world.anims.get(*i).and_then(|a| a.character.as_deref()).map(|c| c.mouth),
            _ => None,
        };
        if let Some(shape) = mouth.filter(|m| *m != p.mouth_shown && !p.face.is_empty()) {
            let n = if shape > 7 { 0 } else { shape as usize };
            let what = match p.lip_images.get(n).cloned().flatten() {
                Some(img) => {
                    for h in &p.face {
                        if let Some(mut m) = materials.get_mut(h) {
                            m.texture = Some(img.clone());
                        }
                    }
                    format!("lip{n} drawn on {} face material(s)", p.face.len())
                }
                None => format!("lip{n} has no texture: face unchanged"),
            };
            p.mouth_shown = shape;
            if let Some(log) = sim.characters.as_mut() {
                log.detail(format!("update {}: {}: mouth shape {shape}: {what} (rule 25)", sim.updates, p.name));
            }
        }
        // Batch 2 D-6 (`characters.md` rule 4a): the object's changeBmp
        // pair. When it changes, its own pictures go back, then every
        // material whose original texture is `old` shows `new`.
        let wanted = doors.and_then(|d| d.active.world.bmp_swaps.get(&p.name.to_ascii_lowercase()).cloned());
        if wanted != p.bmp_shown {
            for (h, image) in p.bmp_saved.drain(..) {
                if let Some(mut m) = materials.get_mut(&h) {
                    m.texture = image;
                }
            }
            let what = match (&wanted, &p.new_draw) {
                (None, _) => "its own textures again".to_string(),
                (Some(_), None) => "not drawn: its animations are not packed".to_string(),
                (Some(pairs), Some(nd)) => {
                    let mut summaries = Vec::new();
                    for (old, new) in pairs {
                        let image = sim.swap_images.get(&new.to_ascii_lowercase()).cloned();
                        let mut changed = 0;
                        for (k, original) in p.texture_names.iter().filter(|(_, t)| t.eq_ignore_ascii_case(old)) {
                            let Some(h) = nd.materials.get(k) else { continue };
                            // The original name again: its own picture (put back above).
                            if new.eq_ignore_ascii_case(original) {
                                continue;
                            }
                            let Some(image) = image.clone() else { continue };
                            if let Some(mut m) = materials.get_mut(h) {
                                if !p.bmp_saved.iter().any(|(saved, _)| saved == h) {
                                    p.bmp_saved.push((h.clone(), m.texture.clone()));
                                }
                                m.texture = Some(image);
                                changed += 1;
                            }
                        }
                        let note = if new.eq_ignore_ascii_case(old) {
                            "; the same name: its own picture".to_string()
                        } else if image.is_none() {
                            format!("; {new} was not read at load: unchanged")
                        } else {
                            String::new()
                        };
                        summaries.push(format!("{old} -> {new} on {changed} material(s){note}"));
                    }
                    summaries.join("; ")
                }
            };
            sim.log.detail(format!("update {}: {}: changeBmp: {what} (characters.md rule 4a)", sim.updates, p.name));
            p.bmp_shown = wanted;
        }
        // M5 5a-8: a zombie rises (shown) or goes back underground.
        if let (Some(shown), Source::Core(i), Some(d)) = (p.birth_shown, &p.source, doors) {
            let up = d.active.world.anims.get(*i).and_then(|a| a.character.as_deref()).is_some_and(|c| !c.unborn);
            if up != shown {
                if let Ok(mut v) = visibility.get_mut(p.body) {
                    *v = if up { Visibility::Inherited } else { Visibility::Hidden };
                }
                if up {
                    commands.entity(p.body).remove::<ShownWithH>();
                }
                p.birth_shown = Some(up);
                if let Some(log) = sim.characters.as_mut() {
                    log.detail(format!("update {}: {}: {} (character-movement.md rules 28, 30)", sim.updates, p.name, if up { "risen: drawn" } else { "hidden (underground, or the end of a fall): not drawn" }));
                }
            }
        }
        let Some(player) = player(p, doors) else { continue };
        let movement = player.current.min(p.movements.len().saturating_sub(1));
        let Some(drawn) = p.movements.get(movement) else { continue };
        // Smooth animation (S-4): the frame and how far toward the next.
        let (frame, mix) = crate::smooth_view::frame_of(player, ahead);
        let frame = frame.min(drawn.frames.saturating_sub(1));
        // A character's movement moves its place, not the drawing
        // (character-movement.md rule 1; M5 5a-2; play-once ones too since
        // T-2b, T-2d: the drawing still added theirs, so twice).
        let loop_moves_base = player.loops_move_base;
        // T-2c check: a character's play-once movement with steps.
        let once = p.character.is_some() && player.loops_move_base && player.movement().is_some_and(|m| !m.repeat) && !drawn.steps.is_empty();
        let once_name = if once || p.drawn_once_trace > 0 { player.movement_name().to_string() } else { String::new() };
        // Its place may have changed (a script's `move`, objects.md Q20 d;
        // core keeps it): the body follows (M4 4d-2).
        let base = player.base;
        let moved = base.rotation != p.rotation || base.position != p.position;
        if moved {
            (p.rotation, p.position) = (base.rotation, base.position);
        }
        let same = p.shown == Some((movement, frame)) && !moved && p.new_draw.as_ref().is_none_or(|nd| !nd.stale(movement, frame));
        if same {
            if let (Some(nd), Some(gpu)) = (p.new_draw.as_mut(), gpu.as_deref()) {
                nd.set_amount(&mut commands, gpu, mix);
            }
            // Smooth animation (S-5) glides its place every drawn frame.
            if !smooth {
                continue;
            }
        } else {
            if let Ok(mut c) = carried.get_mut(p.body) {
                (c.movement, c.frame) = (movement, frame);
                if moved {
                    c.placement = bevy_transform_from(base.rotation, base.position);
                }
            }
            p.shown = Some((movement, frame));
            let join = match (p.new_draw.as_mut(), gpu.as_deref()) {
                (Some(nd), Some(gpu)) => nd.show_mixed(&mut commands, gpu, movement, frame, mix, &mut visibility),
                _ => None,
            };
            // Smooth joins (J-3): a change of movement drawn mixed.
            if let (Some(j), Some(now), Some(log)) = (join, self::player(p, doors), sim.characters.as_mut()) {
                let name = |k: usize| now.movements.get(k).map_or("?", |m| m.name.as_str());
                log.detail(format!("update {}: {}: {}", sim.updates, p.name, j.line(name(j.from), name(j.to))));
            }
        }
        let mut pose = if drawn.steps.is_empty() { kq8_core::door::identity() } else { pose_at_frame(&drawn.steps, frame) };
        // Smooth animation (S-5): the frame's steps mixed toward the next
        // frame's (not across a loop's wrap).
        if smooth && mix > 0 && frame + 1 < drawn.steps.len() {
            pose = kq8_core::door::mix_transform(&pose, &pose_at_frame(&drawn.steps, frame + 1), mix as f32 / 255.0);
        }
        let added = pose.p;
        if loop_moves_base {
            pose.p = [0.0; 3];
        }
        // Only bodies that move or just stopped moving need a new pose.
        if moved || smooth || !drawn.steps.is_empty() || p.movements.iter().any(|m| !m.steps.is_empty()) {
            let place = p.glide.drawn(update, kq8_core::collide::Placement { rotation: p.rotation, position: p.position }, a);
            let (m, at) = combine(&pose, &place.rotation, place.position);
            // T-2c check (the user's report of a jump): a character's play-
            // once movement with steps, per drawn frame: its place, the frame,
            // the steps the drawing adds, and where the model is drawn.
            if once || p.drawn_once_trace > 0 {
                p.drawn_once_trace = if once { 5 } else { p.drawn_once_trace - 1 };
                if let Some(log) = sim.characters.as_mut() {
                    log.detail(format!(
                        "update {update} +{a:.2}: {}: drawn: '{}' frame {frame} mix {mix}; place ({:.0}, {:.0}, {:.0}); steps added by the drawing ({:.0}, {:.0}, {:.0}){}; model at ({:.0}, {:.0}, {:.0})",
                        p.name,
                        once_name,
                        place.position[0],
                        place.position[1],
                        place.position[2],
                        added[0],
                        added[1],
                        added[2],
                        if loop_moves_base { " (dropped: its place moves)" } else { "" },
                        at[0],
                        at[1],
                        at[2]
                    ));
                }
            }
            if let Ok(mut t) = transforms.get_mut(p.body) {
                *t = bevy_transform_from(m, at);
            }
        }
    }
}

/// Shown model roots for the Enhanced sun pass. Use the same gameplay
/// visibility tests as the projected shadows below, including first person.
pub(crate) fn shadow_frames(
    sim: Option<&AnimSim>, doors: Option<&DoorSim>, connor: Option<&crate::connor_view::ConnorSim>,
    drawn: bool, mask: u32, visibility: &Query<&Visibility>, mut add: impl FnMut(Entity),
) {
    let translucent = doors.and_then(|d| d.active.world.connor_translucency).is_some_and(|t| t < 256.0);
    if let Some(c) = connor.filter(|c| drawn && mask & 1 != 0 && !c.first_person && !translucent) {
        if let Some(frame) = c.shown {
            add(frame);
        }
    }
    let (Some(sim), Some(doors)) = (sim, doors) else { return };
    let world = &doors.active.world;
    for p in sim.playing.iter().filter(|p| p.casts && p.shown.is_some()) {
        let Source::Core(i) = p.source else { continue };
        if kq8_data::characters::casts_shadow(mask, p.shadow_mask, true, p.translucency)
            && world.anims.get(i).is_some_and(|a| !a.gone)
            && world.characters_in_range.contains(&p.name.to_ascii_lowercase())
            && visibility.get(p.body).is_ok_and(|v| *v != Visibility::Hidden)
        {
            if let Some(draw) = &p.new_draw {
                add(draw.root());
            }
        }
    }
}

/// `characters.md` rules 36, 37 (M4 4d-7b-2): each character that casts a
/// shadow and is drawn (near or far, not hidden), and Connor (4d-7b-2b),
/// get, every frame, the triangles of their shown model frame thrown along
/// the sun onto the terrain (`kq8_core::shadow`), drawn unlit with multiply
/// blending at the strength 0.5, so each layer halves what is under it and
/// overlaps darken twice (the user's check); no haze. Runs after the
/// transforms are propagated, so it sees this frame's pose. Buildings do
/// not receive them yet (4d-7b-3). Once a second a line per shadow in
/// `characters.log`.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn shadow_draw(
    mut commands: Commands,
    sim: Option<ResMut<AnimSim>>,
    doors: Option<Res<DoorSim>>,
    connor: Option<Res<crate::connor_view::ConnorSim>>,
    connor_body: Query<(&GlobalTransform, &Visibility), With<crate::connor_view::ConnorBody>>,
    light: Option<Res<ObjectLight>>,
    ground: Option<Res<crate::terrain_view::GroundLookup>>,
    children: Query<&Children>,
    parts: crate::shadow_view::PartQuery,
    visibility: Query<&Visibility>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut material: Local<Option<Handle<StandardMaterial>>>,
    mut connor_shadow: Local<Option<crate::shadow_view::ShadowSlot>>,
    mut frames: Local<u64>,
    (buildings, activity, mut spent, balls, change, mut seen, sources, shadow_world, mut prev_allow): (
        Option<Res<crate::shadow_view::BuildingShadows>>,
        Option<Res<crate::draw_distance::ObjectActivity>>,
        Local<std::time::Duration>,
        Query<(&GlobalTransform, &crate::shadow_view::ModelBall)>,
        Res<crate::world_build::WorldChange>,
        Local<u64>,
        Option<Res<crate::shadow_view::FrameSources>>,
        Option<Res<crate::shadow_view::ShadowWorld>>,
        Local<Option<bool>>,
    ),
) {
    use kq8_core::shadow;
    let no_sources = crate::shadow_view::FrameSources::default();
    let sources = sources.as_deref().unwrap_or(&no_sources);
    // A new world (M6 6e-2): Connor's shadow is made again.
    if crate::world_build::new_world(&change, &mut seen) {
        *connor_shadow = None;
        *frames = 0;
        *spent = std::time::Duration::ZERO;
        *prev_allow = None;
    }
    let (Some(mut sim), Some(ground)) = (sim, ground) else { return };
    let started = std::time::Instant::now();
    let sim = &mut *sim;
    *frames += 1;
    let report = (*frames).is_multiple_of(60);
    let dir = shadow::direction(light.as_ref().and_then(|l| l.lights.suns.first()).map(|s| s.aim));
    let material = material.get_or_insert_with(|| crate::shadow_view::shadow_material(&mut materials)).clone();
    let allow_shadows = shadow_world.as_ref().is_none_or(|w| w.allow);
    if prev_allow.is_some_and(|was| was != allow_shadows) {
        if let Some(log) = sim.characters.as_mut() {
            log.detail(format!("update {}: allowShadows {} -> {} (rule 36)", sim.updates, u8::from(!allow_shadows), u8::from(allow_shadows)));
        }
    }
    *prev_allow = Some(allow_shadows);
    // Traced ground and buildings already include these shadows.
    let traced = crate::shadow_view::traced_shadows(light.as_ref().and_then(|l| l.surface_view));
    if !allow_shadows || traced {
        crate::shadow_view::show_shadow(&[], &mut connor_shadow, &mut commands, &mut meshes, &material);
        for p in sim.playing.iter_mut().filter(|p| p.casts) {
            crate::shadow_view::show_shadow(&[], &mut p.shadow, &mut commands, &mut meshes, &material);
        }
        *spent += started.elapsed();
        if report {
            if let Some(log) = sim.characters.as_mut() {
                let reason = if traced { "traced lighting" } else { "allowShadows 0; rule 36" };
                log.detail(format!("update {}: projected shadows of Connor and the characters: off ({reason})", sim.updates));
            }
        }
        return;
    }
    // Rule 37 (2): the near and far buildings receive too (M4 4d-7b-3).
    let active = buildings.as_deref().map(|b| b.active(activity.as_deref())).unwrap_or_default();
    let mut lines = Vec::new();
    // On log frames only: how many of the pieces lie on buildings.
    let line = |name: &str, model: &[[shadow::V3; 3]], on: &crate::shadow_view::Receivers, cast: usize, above: f32| {
        let pick = &on.pick;
        let search = pick.search.map_or("none (no downward sun)".to_string(), |(lo, hi)| format!("{:.0} x {:.0} x {:.0} (own space, z {:.0}..{:.0})", hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2], lo[2], hi[2]));
        format!(
            "update {}: {name}: shadow: {} model triangles, {} facing the sun, {} terrain triangles; buildings: s {:.0} ({}), box {search}, {} of {} active buildings in reach {:?}, {} building surfaces ({} triangles); {cast} pieces drawn, {} of them on buildings; {above:.0} above the drawn ground{} (rule 37)",
            sim.updates,
            model.len(),
            model.iter().filter(|t| shadow::faces_sun(t, dir)).count(),
            on.terrain,
            pick.s,
            if on.fallback { "OUR FALLBACK: box around its points" } else { "its model's stored ball" },
            pick.in_reach.len(),
            active.len(),
            pick.in_reach,
            pick.surfaces,
            on.triangles.len() - on.terrain,
            shadow::cast(model, dir, &on.triangles[on.terrain..]).len(),
            if above.abs() > shadow::TERRAIN_REACH { ": terrain beyond 1,500, none there" } else { "" }
        )
    };
    let height_above = |p: shadow::V3| p[2] - ground.0.height_at(p[0], p[1]).map_or(f32::NAN, |g| g.height);
    // Connor (`characters.md` rule 36, Q130): his shadowMask is 1 (world
    // mask bit 0x01), off when allowShadows is 0, hidden, translucent (< 256),
    // or in first-person mode.
    let world_mask = shadow_world.as_ref().map_or(0x0F, |w| w.mask);
    let connor_translucent = doors
        .as_ref()
        .and_then(|d| d.active.world.connor_translucency)
        .is_some_and(|t| t < 256.0);
    if let Some(c) = connor.as_ref() {
        if !crate::shadow_view::connor_casts_shadow(world_mask, c.first_person, connor_translucent) {
            crate::shadow_view::show_shadow(&[], &mut connor_shadow, &mut commands, &mut meshes, &material);
        } else {
            let body = connor_body.iter().next();
            let drawn = body.is_some_and(|(_, v)| *v != Visibility::Hidden);
            let shown = c.shown;
            let model = match shown.filter(|_| drawn) {
                Some(frame) => crate::shadow_view::frame_triangles(frame, &children, &parts, &meshes, sources),
                None => Vec::new(),
            };
            let at = body.map_or([0.0; 3], |(t, _)| {
                let v = t.translation();
                [v.x * 100.0, -v.z * 100.0, v.y * 100.0]
            });
            let corners: Vec<shadow::V3> = model.iter().flatten().copied().collect();
            let caster = shown.filter(|_| drawn).and_then(|f| balls.get(f).ok()).map(|(at, b)| crate::shadow_view::caster(at, b));
            let on = crate::shadow_view::receivers(&ground.0, at, &corners, dir, caster, &active);
            let cast = shadow::cast(&model, dir, &on.triangles);
            if report && drawn {
                lines.push(line("Connor", &model, &on, cast.len(), height_above(at)));
            }
            crate::shadow_view::show_shadow(&cast, &mut connor_shadow, &mut commands, &mut meshes, &material);
        }
    }
    let Some(doors) = doors else { return };
    let world = &doors.active.world;
    for p in sim.playing.iter_mut().filter(|p| p.casts) {
        if !kq8_data::characters::casts_shadow(world_mask, p.shadow_mask, true, p.translucency) {
            crate::shadow_view::show_shadow(&[], &mut p.shadow, &mut commands, &mut meshes, &material);
            continue;
        }
        let Source::Core(i) = p.source else { continue };
        let Some(a) = world.anims.get(i) else { continue };
        let drawn = !a.gone && world.characters_in_range.contains(&p.name.to_ascii_lowercase()) && visibility.get(p.body).is_ok_and(|v| *v != Visibility::Hidden);
        // Its parts shown (step 4: the slots).
        let frame = p.shown.filter(|_| drawn).and(p.new_draw.as_ref().map(|nd| nd.root()));
        let model = match frame {
            Some(frame) => crate::shadow_view::frame_triangles(frame, &children, &parts, &meshes, sources),
            None => Vec::new(),
        };
        let corners: Vec<shadow::V3> = model.iter().flatten().copied().collect();
        let caster = frame.and_then(|f| balls.get(f).ok()).map(|(at, b)| crate::shadow_view::caster(at, b));
        let on = crate::shadow_view::receivers(&ground.0, a.player.base.position, &corners, dir, caster, &active);
        let cast = shadow::cast(&model, dir, &on.triangles);
        if report && drawn {
            lines.push(line(&p.name, &model, &on, cast.len(), height_above(a.player.base.position)));
        }
        crate::shadow_view::show_shadow(&cast, &mut p.shadow, &mut commands, &mut meshes, &material);
    }
    *spent += started.elapsed();
    if report {
        lines.push(format!("update {}: shadows of Connor and the characters: {:.3} ms a frame on average (rule 37); {}", sim.updates, spent.as_secs_f64() * 1000.0 / *frames as f64, sources.line()));
    }
    if let Some(log) = sim.characters.as_mut() {
        for l in lines {
            log.detail(l);
        }
    }
}

/// Minimum visual bounding radius (game units) for a plain animated object
/// to qualify as extended-draw-distance scenery in Enhanced mode, matching
/// static models in `terrain_view.rs`.
const SCENERY_RADIUS: f32 = 1_000.0;

/// Merges two spheres `(centre, radius)` into an enclosing sphere.
fn merge_sphere(a: (Vec3, f32), b: (Vec3, f32)) -> (Vec3, f32) {
    let (ca, ra) = a;
    let (cb, rb) = b;
    let d = ca.distance(cb);
    if d + rb <= ra {
        a
    } else if d + ra <= rb {
        b
    } else {
        let radius = (d + ra + rb) * 0.5;
        let centre = ca + (cb - ca) * ((radius - ra) / d);
        (centre, radius)
    }
}

/// Computes `(centre_bevy_metres, radius_game_units)` for an animated object
/// if it qualifies as large animated scenery in Enhanced mode.
///
/// Only plain animated scenery qualifies: never in `--original`, never
/// characters, and never gameplay movers (boulders, lava tiles, push tiles).
/// Visual bounds come from the animations' stored `.kqs` bounding balls (so a
/// swaying tree's wide canopy counts even when its `BOUNDS.KQ` trunk box is
/// narrower than 1,000 units), falling back to `fallback` (Bevy metres, game
/// radius) when no movement has a valid bounding ball.
fn animated_scenery_bounds(
    enhanced_launch: bool,
    is_character: bool,
    is_gameplay_mover: bool,
    balls: impl IntoIterator<Item = crate::shadow_view::ModelBall>,
    fallback: Option<(Vec3, f32)>,
) -> Option<(Vec3, f32)> {
    if !enhanced_launch || is_character || is_gameplay_mover {
        return None;
    }
    let mut merged: Option<(Vec3, f32)> = None;
    for b in balls {
        let c = Vec3::from(b.centre);
        if !b.radius.is_finite() || b.radius <= 0.0 || !c.is_finite() {
            continue;
        }
        merged = Some(match merged {
            Some(acc) => merge_sphere(acc, (c, b.radius)),
            None => (c, b.radius),
        });
    }
    let (centre_bevy, radius) = match merged {
        Some((c, r)) => (Vec3::from(crate::to_bevy(c.to_array(), [0.0; 3])), r),
        None => fallback?,
    };
    (radius.is_finite() && radius >= SCENERY_RADIUS).then_some((centre_bevy, radius))
}

/// Deduplicates `((shape_index, material_id), texture_name)` entries while
/// keeping first-seen order so multiple movements referencing the same `.kqs`
/// file do not save/overwrite the same `ObjectMaterial` more than once.
pub(crate) fn dedup_texture_names(entries: Vec<((usize, i32), String)>) -> Vec<((usize, i32), String)> {
    let mut out: Vec<((usize, i32), String)> = Vec::with_capacity(entries.len());
    for (key, name) in entries {
        if !out.iter().any(|(k, _)| *k == key) {
            out.push((key, name));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{animated_scenery_bounds, dedup_texture_names};
    use crate::shadow_view::ModelBall;
    use bevy::prelude::Vec3;

    #[cfg(feature = "path-tracing")]
    #[test]
    fn lighting_rows_do_not_wrap_into_connor_or_another_character() {
        let mut rows = super::LightingRows { image: Some(Default::default()), next: 1 };
        for index in 1..kq8_pt_lab::sunlight::DOOR_START {
            assert_eq!(rows.allocate().unwrap().0, index);
        }
        assert!(rows.allocate().is_none());
        rows.image = None;
        rows.next = 1;
        assert!(rows.allocate().is_none());
    }

    #[test]
    fn dedup_texture_names_keeps_unique_shape_material_pairs() {
        // Models dragworm.anm where run (3), stop (4), and walk (5) share dw_stop.KQS (shape 3).
        let raw = vec![
            ((0, 0), "drag11.bmp".into()),
            ((1, 0), "drag11.bmp".into()),
            ((2, 0), "drag11.bmp".into()),
            ((3, 0), "drag11.bmp".into()),
            ((3, 0), "drag11.bmp".into()),
            ((3, 0), "drag11.bmp".into()),
        ];
        let deduped = dedup_texture_names(raw);
        assert_eq!(deduped.len(), 4);
        assert_eq!(
            deduped,
            vec![
                ((0, 0), "drag11.bmp".into()),
                ((1, 0), "drag11.bmp".into()),
                ((2, 0), "drag11.bmp".into()),
                ((3, 0), "drag11.bmp".into()),
            ]
        );
    }

    #[test]
    fn animated_scenery_bounds_excludes_original_characters_movers_and_small_props() {
        let big = [ModelBall { radius: 1_500.0, centre: [100.0, 200.0, 300.0] }];
        let small = [ModelBall { radius: 450.0, centre: [0.0, 0.0, 0.0] }];

        // Disabled in --original launch mode.
        assert_eq!(animated_scenery_bounds(false, false, false, big, None), None);
        // Characters never become extended scenery.
        assert_eq!(animated_scenery_bounds(true, true, false, big, None), None);
        // Gameplay movers (boulders, lava tiles, push tiles) never become extended scenery.
        assert_eq!(animated_scenery_bounds(true, false, true, big, None), None);
        // Small animated props below 1,000 game units stay non-scenery.
        assert_eq!(animated_scenery_bounds(true, false, false, small, None), None);
    }

    #[test]
    fn animated_scenery_bounds_uses_visual_ball_over_small_collision_box_and_merges_movements() {
        // Canopy visual ball is >= 1,000 even when the BOUNDS.KQ trunk box fallback is narrower.
        let canopy = [ModelBall { radius: 1_400.0, centre: [100.0, 200.0, 500.0] }];
        let small_trunk_fallback = Some((Vec3::ZERO, 300.0));
        let (centre, radius) = animated_scenery_bounds(true, false, false, canopy, small_trunk_fallback)
            .expect("large animated tree should qualify as scenery");
        assert_eq!(radius, 1_400.0);
        // to_bevy([100, 200, 500]) = (1.0, 5.0, -2.0) metres.
        assert!((centre - Vec3::new(1.0, 5.0, -2.0)).length() < 1e-5);

        // Two movement balls merge into an enclosing sphere (e.g. millwheel stop/go/slow).
        let balls = [
            ModelBall { radius: 600.0, centre: [-500.0, 0.0, 0.0] },
            ModelBall { radius: 600.0, centre: [500.0, 0.0, 0.0] },
        ];
        let (merged_centre, merged_radius) = animated_scenery_bounds(true, false, false, balls, None)
            .expect("merged movement balls spanning >= 1,000 radius should qualify");
        assert!((merged_radius - 1_100.0).abs() < 1e-4);
        assert!(merged_centre.length() < 1e-4);

        // Invalid movement balls fall back to the DistanceTest sphere.
        let invalid = [ModelBall { radius: 0.0, centre: [0.0, 0.0, 0.0] }];
        let fb = Some((Vec3::new(0.0, 4.0, 0.0), 1_200.0));
        assert_eq!(animated_scenery_bounds(true, false, false, invalid, fb), fb);
    }
}
