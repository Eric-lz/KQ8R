//! Objects near, far or off by their distance from Connor (M1 step 6h,
//! docs/DESIGN.md; rules: docs/behaviour/object-lighting.md rules 34-40,
//! rule numbers are that note's). See docs/provenance/README.md.
//!
//! - Every frame each object with a `DistanceTest` (placed objects,
//!   buildings, doors, chests, scripted and animated objects, items) is
//!   near, far or off by D = distance from Connor to the centre of its
//!   bounding ball, minus the ball's radius: off when D >= visibleDistance,
//!   far when D > tooFar x visibleDistance, else near (rules 35, 36).
//!   Emitters do the same in `effects_view` (radius 250 at their location).
//! - Its group bits are then groupsAlways plus groupsActive3D (near) or
//!   groupsActive3DFar (far), or only groupsAlways (off); it is drawn if
//!   any of 0x10, 0x40, 0x80, 0x100 is set (rule 37).
//! - An object that is not drawn goes on a drawing layer the camera does
//!   not show (Bevy's `RenderLayers`, passed down to its children), so this
//!   does not fight the systems that already show and hide objects.
//! - Ball (rule 35, Q70; M1 step 7a): always a `BOUNDS.KQ` box, never the
//!   model's geometry: the collision box (the shape of the current
//!   movement for animated objects, else `shapeName`, lower-cased), then
//!   the object's own name; no entry: radius 100 at the position. Worked
//!   out once, when the object is spawned. Centre turned with the object
//!   (our choice, the note's "Do not reproduce"). Buildings (rule 40,
//!   Q76; M1 7h): never `BOUNDS.KQ`; radius = half the diagonal of the
//!   `.dig` header box, centre = the building's placed origin. The box
//!   middle also keeps rooms with distant origins visible and anchors shadows.
//! - Items (rule 43, Q71): their type's shape in `BOUNDS.KQ`, else 100;
//!   `tooFar` 0.83, `groupsAlways` 0x2, near 0x448, **far 0** (not drawn
//!   when far).
//! - The collider switch (rule 41, M1 step 7b): when an object's groups
//!   lose bit 0x8 (far or off with the default masks, or hidden: a hidden
//!   object is always off, rule 36) its collider leaves the collision
//!   world: Connor, the camera's view line and clicks pass through it;
//!   when they gain 0x8 it comes back. Only a change of state switches.
//!   The test runs every drawn frame; the switches are applied at the
//!   next game update (`apply_collider_switches`).
//! - `setActiveCamera` and `makeActive` (rule 42) arrive from the scripts
//!   as requests (`ActiveRules`), used from the next frame. With no Connor
//!   (fly camera), the camera is the reference point (viewer only).
//! - F8 (haze off) shows every non-hidden object regardless of distance
//!   (so the whole world can be seen); hidden objects (`hidden=1` or
//!   `KQObject::setHidden ... 1`) stay hidden unless `groupsAlways` has a
//!   draw bit, and the collider switch keeps working (it is a game rule).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

use bevy::app::{HierarchyPropagatePlugin, Propagate, PropagateSet};
use bevy::camera::visibility::{RenderLayers, VisibilitySystems};
use bevy::prelude::*;
use kq8_data::bounds::BoundingBoxes;
use kq8_data::objects::{shape_ball, Activity, Placement, DRAW_BITS, NO_SHAPE_RADIUS};

use crate::connor_view::ConnorBody;
use crate::object_light::ObjectLight;
use crate::{Shared, UNITS_PER_METRE};

/// The layer objects that are not drawn go to; cameras show layer 0 only.
const OFF_LAYER: usize = 31;

/// Gives each object one number, to count objects, not parts.
static NEXT_OBJECT: AtomicU32 = AtomicU32::new(0);

/// One object's distance test, on its root entity (rules 35-37).
#[derive(Component, Clone, Debug)]
pub struct DistanceTest {
    pub object: u32,
    pub name: String,
    /// Ball centre in the entity's own (Bevy model) space; radius in game
    /// units.
    pub building_centre: Option<Vec3>,
    /// Optional visual bounds (local centre in metres, radius in game units).
    /// Never used for collision, scripts, animation or lighting.
    pub scenery: Option<(Vec3, f32)>,
    pub centre: Vec3,
    pub radius: f32,
    pub too_far: f32,
    /// groupsAlways, groupsActive3D, groupsActive3DFar.
    pub groups: [u32; 3],
    /// A character loaded underground (`characters.md` rule 16): its own
    /// groups, used while the running game says it has risen
    /// (`character-movement.md` rule 30; M5 5a-8).
    pub born_groups: Option<[u32; 3]>,
    /// Where the ball came from (for the log).
    pub ball_from: &'static str,
    /// `hidden=` from its file (always off, rule 36); scripted objects,
    /// chests and items are asked of the running game instead.
    pub hidden: bool,
    /// A character (M4 4d-3): core is told each frame whether it is near
    /// or far (`characters.md` rule 11).
    pub character: bool,
    /// An animated object or a character (U-3, `object-lighting.md` rule
    /// 37): its class adds the update tick (bit 0x1) to its near set, so
    /// it is updated only while near (or far with 0x1 in its far set).
    pub animated: bool,
    /// Its `shadowMask` for a plain object's shadow (M4 4d-7b-4; 0 for a
    /// building, which only receives, and for a see-through object:
    /// `characters.md` rule 36). Characters cast through `anim_view`.
    pub shadow_mask: u32,
}

/// What the scripts asked of the distance test (rule 42).
#[derive(Resource, Default)]
pub struct ActiveRules {
    /// `setActiveCamera 1`: measure from the camera, not Connor.
    pub camera: bool,
    /// `makeActive <name> 1`: always near (lower case).
    pub always_near: HashSet<String>,
    /// `KQObject::setGroupsActive3D <name> <flags>` overrides (lower case).
    pub groups_near: HashMap<String, u32>,
    /// `KQObject::setGroupsActive3DFar <name> <flags>` overrides (lower case).
    pub groups_far: HashMap<String, u32>,
}

/// Collider switches seen by the test, for the next game update: name,
/// collider on (bit 0x8), the new state, its ball distance.
#[derive(Resource, Default)]
pub struct ColliderSwitches(pub Vec<(String, bool, Activity, f32)>);

/// Colliders taken out of the collision world, by lower-case name: their
/// slots in `ObjectColliders` with the boxes as they were, and their view
/// boxes, to put back.
#[derive(Resource, Default)]
pub struct SwitchedOut(HashMap<String, Saved>, bool);

/// One switched-out object's boxes: (slot, box) in `ObjectColliders`, and
/// its view boxes.
type Saved = (Vec<(usize, kq8_core::collide::BoxCollider)>, Vec<kq8_core::collide::BoxCollider>);

/// A ball: centre (game units, model space) and radius.
type Ball = ([f32; 3], f32);

/// An item's fixed `tooFar` and masks (`object-lighting.md` rule 43).
pub const ITEM_TOO_FAR: f32 = 0.83;
/// groupsAlways (in the world), groupsActive3D, groupsActive3DFar.
pub const ITEM_GROUPS: [u32; 3] = [0x2, 0x448, 0];

impl DistanceTest {
    // Gnome rooms can share an origin tens of metres outside the room.
    // Keep either sphere in range, including support for the Dragon fight.
    fn distance(&self, reference: Vec3, transform: &Transform) -> f32 {
        let d = reference.distance_squared(transform.transform_point(self.centre));
        let nearest = self.building_centre.map_or(d, |middle| {
            d.min(reference.distance_squared(transform.transform_point(middle)))
        });
        nearest.sqrt() * UNITS_PER_METRE - self.radius
    }

    /// For `placement`, with `ball` = (centre, radius) in game units,
    /// model space, or `None` (radius 100 at the position).
    pub fn new(placement: &Placement, ball: Option<([f32; 3], f32)>, ball_from: &'static str) -> Self {
        let (centre, radius) = match ball {
            Some((c, r)) => (Vec3::from(crate::to_bevy(c, [0.0; 3])), r),
            None => (Vec3::ZERO, NO_SHAPE_RADIUS),
        };
        DistanceTest {
            object: NEXT_OBJECT.fetch_add(1, Ordering::Relaxed),
            name: placement.name.clone(),
            centre,
            building_centre: None,
            scenery: None,
            radius,
            too_far: placement.too_far,
            groups: [placement.groups_always, placement.groups_near, placement.groups_far],
            born_groups: None,
            ball_from,
            hidden: placement.hidden,
            character: false,
            animated: false,
            shadow_mask: if placement.translucency < 256.0 { 0 } else { placement.shadow_mask },
        }
    }

    /// A copy for another object of the same kind (a new number).
    pub fn another(&self) -> Self {
        DistanceTest { object: NEXT_OBJECT.fetch_add(1, Ordering::Relaxed), ..self.clone() }
    }
}

/// The bounding balls (rule 35): `BOUNDS.KQ` boxes, and buildings' balls
/// from their `.dig` header box (rule 40), by index in `Objects::shapes`.
#[derive(Resource, Default, Clone)]
pub struct ShapeBalls {
    table: Option<BoundingBoxes>,
    /// Each shape's name as first written, and its ball if it is a building
    /// (`.dig`): from the header box (a building `Model`'s min / max).
    shapes: Vec<(String, Option<Ball>)>,
}

impl ShapeBalls {
    /// `table`: `BOUNDS.KQ` (`None` if it could not be read: every object
    /// gets radius 100); `shapes`: name and model box of each shape (for a
    /// building, its `.dig` header box).
    pub fn new<'a>(table: Option<BoundingBoxes>, shapes: impl Iterator<Item = (&'a str, [f32; 3], [f32; 3])>) -> Self {
        let shapes = shapes.map(|(name, min, max)| (name.to_string(), name.to_ascii_lowercase().ends_with(".dig").then(|| shape_ball(min, max)))).collect();
        ShapeBalls { table, shapes }
    }

    /// A character's collision box (`characters.md` rules 8, 9, Q211): its
    /// `BOUNDS.KQ` entry by type, else by name, else by its starting
    /// movement's model filename (every lookup exact, case-sensitive).
    pub fn character_box(&self, name: &str, box_type: Option<&str>, start_shape: Option<&str>) -> Option<([f32; 3], [f32; 3])> {
        let table = self.table.as_ref()?;
        box_type
            .and_then(|t| table.lookup(t))
            .or_else(|| table.lookup(name))
            .or_else(|| start_shape.and_then(|s| table.lookup(s)))
            .map(|e| (e.min, e.max))
    }

    /// The ball of a `BOUNDS.KQ` entry for `name` exactly.
    fn bounds(&self, name: &str) -> Option<([f32; 3], f32)> {
        self.table.as_ref()?.lookup(name).map(|e| shape_ball(e.min, e.max))
    }

    /// Rule 35: `shape` (the collision shape, lower-cased), then the own
    /// name; else none (radius 100).
    fn ball(&self, shape: Option<&str>, own: &str) -> (Option<([f32; 3], f32)>, &'static str) {
        if let Some(b) = shape.and_then(|s| self.bounds(&s.to_ascii_lowercase())) {
            return (Some(b), "BOUNDS.KQ by shape");
        }
        match self.bounds(own) {
            Some(b) => (Some(b), "BOUNDS.KQ by own name"),
            None => (None, "no entry: radius 100"),
        }
    }

    /// The test for a placed object drawn with shape `shape_index`
    /// (its collision shape: an animated object's current movement's).
    pub fn test_at(&self, placement: &Placement, shape_index: usize) -> DistanceTest {
        match self.shapes.get(shape_index) {
            Some((_, Some((middle, radius)))) => DistanceTest {
                shadow_mask: 0,
                building_centre: Some(Vec3::from(crate::to_bevy(*middle, [0.0; 3]))),
                ..DistanceTest::new(placement, Some(([0.0; 3], *radius)), "building .dig box (rule 40)")
            },
            Some((name, None)) => self.test_shape(placement, name),
            None => self.test(placement),
        }
    }

    /// The `.dig` box middle is used by the shadow receiver's spatial
    /// bounds, independently of the original draw-distance centre.
    pub fn building_box_centre(&self, shape_index: usize) -> Option<[f32; 3]> {
        self.shapes.get(shape_index)?.1.map(|(centre, _)| centre)
    }

    /// The test for an object whose collision shape is `shape`.
    pub fn test_shape(&self, placement: &Placement, shape: &str) -> DistanceTest {
        let (ball, from) = self.ball(Some(shape), &placement.name);
        DistanceTest::new(placement, ball, from)
    }

    /// The test for a character (`characters.md` rule 9, Q211): its box by
    /// `box_type` (the monster list's type, else `monsterType`), else by
    /// its name, else by its starting movement's model filename (exact,
    /// case-sensitive); else sphere center (0,0,0), radius 1.0
    /// (`wandering-spirits.md` rule 2).
    pub fn test_character(&self, placement: &Placement, box_type: Option<&str>, start_shape: Option<&str>) -> DistanceTest {
        let mut test = if let Some(b) = box_type.and_then(|t| self.bounds(t)) {
            DistanceTest::new(placement, Some(b), "BOUNDS.KQ by the character's type")
        } else if let Some(b) = self.bounds(&placement.name) {
            DistanceTest::new(placement, Some(b), "BOUNDS.KQ by the character's name")
        } else if let Some(b) = start_shape.and_then(|s| self.bounds(s)) {
            DistanceTest::new(placement, Some(b), "BOUNDS.KQ by the character's start shape")
        } else {
            DistanceTest::new(placement, Some(([0.0; 3], 1.0)), "character without a box: radius 1")
        };
        test.character = true;
        test.animated = true;
        test
    }

    /// The test for a placed object by its `shapeName`.
    pub fn test(&self, placement: &Placement) -> DistanceTest {
        let (ball, from) = self.ball(placement.shape.as_deref(), &placement.name);
        DistanceTest::new(placement, ball, from)
    }

    /// An item lying in the world (rule 43): its type's shape in
    /// `BOUNDS.KQ` (items have no name of their own there), fixed `tooFar`
    /// and masks.
    pub fn item(&self, kind: &str, shape: &str) -> DistanceTest {
        let ball = self.bounds(&shape.to_ascii_lowercase());
        let from = if ball.is_some() { "BOUNDS.KQ by the item type's shape" } else { "no entry: radius 100" };
        let mut p = Placement::from_section(&kq8_data::kq_text::parse(b"[item]\n")[0]);
        p.name = kind.to_string();
        p.too_far = ITEM_TOO_FAR;
        [p.groups_always, p.groups_near, p.groups_far] = ITEM_GROUPS;
        DistanceTest::new(&p, ball, from)
    }
}

/// The point distances are measured from (rule 34), in game units, for
/// the emitters; `None` while the test is off (F8).
#[derive(Resource, Default)]
pub struct ActivePoint {
    pub at: Option<[f32; 3]>,
    pub limit: f32,
}

/// The characters near or far in the last frame (lower case), for core
/// (M4 4d-3, `characters.md` rule 11).
#[derive(Resource, Default)]
pub struct CharactersInRange(pub std::collections::BTreeSet<String>);

/// U-3 (`object-lighting.md` rule 37, `character-movement.md` rule 21):
/// the animated objects and characters with no update tick in the last
/// frame (far or off; lower case): drawn frozen, not updated.
#[derive(Resource, Default)]
pub struct FrozenNow(pub std::collections::BTreeSet<String>);

/// The per-update tick bit (rule 37).
pub const TICK_BIT: u32 = 0x1;

/// The characters whose collider bit is on in the last frame (lower case):
/// near, not far, off or hidden (`characters.md` rule 33; M4 4d-12-3).
#[derive(Resource, Default)]
pub struct CharactersSolid(pub std::collections::BTreeSet<String>);

/// Each object's state from the last test, by its number
/// (`DistanceTest::object`); buildings' shadows use it (M4 4d-7b-3:
/// only near or far buildings receive, `characters.md` rule 37 (2)).
#[derive(Resource, Default)]
pub struct ObjectActivity(pub HashMap<u32, Activity>);

/// What `update_activity` saw, for the log.
#[derive(Resource, Default)]
pub struct ActivityLog {
    last: Option<Instant>,
}

/// Registers the propagation of the drawing layer to children, before
/// Bevy decides what is visible.
pub fn add(app: &mut App) {
    app.add_plugins(HierarchyPropagatePlugin::<RenderLayers>::new(PostUpdate))
        .configure_sets(PostUpdate, PropagateSet::<RenderLayers>::default().before(VisibilitySystems::CheckVisibility))
        .init_resource::<ActivePoint>()
        .init_resource::<ActivityLog>()
        .init_resource::<ObjectActivity>()
        .init_resource::<CharactersInRange>()
        .init_resource::<CharactersSolid>()
        .init_resource::<FrozenNow>()
        .init_resource::<ActiveRules>()
        .init_resource::<ColliderSwitches>()
        .init_resource::<SwitchedOut>();
}

fn is_drawn(hidden: bool, haze_on: bool, groups: u32) -> bool {
    (!hidden && !haze_on) || groups & DRAW_BITS != 0
}

fn game(p: Vec3) -> [f32; 3] {
    let g = p * UNITS_PER_METRE;
    [g.x, -g.z, g.y]
}

/// Every frame: near / far / off for every object, and the drawing layer
/// of those not drawn (rules 34-37). Logs every change of state, and once
/// a second how many objects are in each state.
#[allow(clippy::type_complexity)]
#[allow(clippy::too_many_arguments)]
pub fn update_activity(
    mut commands: Commands,
    light: Res<ObjectLight>,
    // Connor's body and the cameras are roots too: their own transforms.
    connor: Query<&Transform, With<ConnorBody>>,
    camera: Query<&Transform, With<Camera3d>>,
    // Every tested entity is a root (no parent), so its own transform is
    // its place in the world, already right on the frame it is spawned.
    mut tests: Query<(Entity, &DistanceTest, &Transform, Option<&Propagate<RenderLayers>>, Option<&mut Visibility>, Has<crate::terrain_view::ShownWithH>)>,
    layered: Query<(), (With<Mesh3d>, With<RenderLayers>)>,
    mut point: ResMut<ActivePoint>,
    mut states: ResMut<ObjectActivity>,
    mut solid: Local<HashMap<u32, bool>>,
    mut log_state: ResMut<ActivityLog>,
    rules: Res<ActiveRules>,
    mut switches: ResMut<ColliderSwitches>,
    sim: Option<Res<crate::door_view::DoorSim>>,
    mut lights_group: ResMut<crate::scene_lights::LightsGroup>,
    shared: Res<Shared>,
    (mut characters, mut solid_characters, change, mut seen, mut frozen, mut ticked): (ResMut<CharactersInRange>, ResMut<CharactersSolid>, Res<crate::world_build::WorldChange>, Local<u64>, ResMut<FrozenNow>, Local<HashMap<u32, bool>>),
) {
    // A new world's objects (M6 6e-2).
    if crate::world_build::new_world(&change, &mut seen) {
        solid.clear();
    }
    lights_group.0.clear();
    characters.0.clear();
    frozen.0.clear();
    solid_characters.0.clear();
    // Rule 42: Connor unless a script asked for the camera.
    let from_connor = if rules.camera { None } else { connor.iter().next() };
    let Some(reference) = from_connor.or(camera.iter().next()).map(|t| t.translation) else { return };
    let limit = light.haze.visible;
    let eye = camera.iter().next().map_or(reference, |t| t.translation);
    let scenery_limit = crate::object_light::scenery_limit(&light.haze);
    let mut extra = 0;
    point.at = light.haze_on.then(|| game(reference));
    point.limit = limit;
    let mut seen = HashSet::new();
    let mut changes = Vec::new();
    let mut counts: BTreeMap<Activity, usize> = BTreeMap::new();
    let mut hidden_objects = 0;
    let mut sources: BTreeMap<&'static str, usize> = BTreeMap::new();
    // (ball distance, position distance, name) of the nearest object that
    // is off and the farthest that is not.
    let mut nearest_off: Option<(f32, f32, String)> = None;
    let mut farthest_on: Option<(f32, f32, String)> = None;
    for (entity, test, transform, layer, visibility, with_h) in &mut tests {
        let d = test.distance(reference, transform);
        // Rule 36: hidden = off; makeActive = near; else by distance.
        let hidden = sim.as_ref().map_or(test.hidden, |s| s.active.world.hidden_now(&test.name, test.hidden));
        // Hidden by its file and shown by a script (objects.md "Hidden
        // objects" rule 3; Daventry's `sprdump`, Barren's bridge rails):
        // drawn from now on, no longer one of the H key's hidden objects.
        // Hiding it again is the drawing layer's, below.
        if test.hidden && !hidden && with_h {
            if let Some(mut v) = visibility {
                *v = Visibility::Inherited;
            }
            commands.entity(entity).remove::<crate::terrain_view::ShownWithH>();
            if !seen.contains(&test.object) {
                changes.push(format!("draw distance: [{}] shown by a script (setHidden 0): drawn from now on (objects.md \"Hidden objects\" rule 3)", test.name));
            }
        }
        let activity = if hidden {
            Activity::Off
        } else if rules.always_near.contains(&test.name.to_ascii_lowercase()) {
            Activity::Near
        } else {
            Activity::of(d, limit, test.too_far)
        };
        if test.character && activity != Activity::Off {
            characters.0.insert(test.name.to_ascii_lowercase());
        }
        // M5 5a-8: a risen character has its own groups again.
        let risen = test.born_groups.filter(|_| {
            sim.as_ref().is_some_and(|s| s.active.world.character_index(&test.name).and_then(|i| s.active.world.anims[i].character.as_deref()).is_some_and(|c| !c.unborn))
        });
        let [always, mut near, mut far] = risen.unwrap_or(test.groups);
        let lower_name = test.name.to_ascii_lowercase();
        if let Some(&n) = rules.groups_near.get(&lower_name) {
            near = n;
        }
        if let Some(&f) = rules.groups_far.get(&lower_name) {
            far = f;
        }
        let normal = is_drawn(hidden, light.haze_on, activity.groups(always, near, far));
        // Only add visible scenery that lost its drawing group to distance.
        // Keep activity and all script-controlled group bits unchanged.
        let drawn = normal || (!hidden && light.haze_on && light.haze_buffer.per_pixel()
            && activity != Activity::Near && (near | far) & DRAW_BITS != 0
            && test.scenery.is_some_and(|(centre, radius)| {
                let reach = (scenery_limit + radius) / UNITS_PER_METRE;
                eye.distance_squared(transform.transform_point(centre)) < reach * reach
            }));
        // U-3 (rule 37): animated objects and characters tick only with
        // bit 0x1 (their class adds it to the near set).
        if test.animated {
            let tick = activity.groups(always, near | TICK_BIT, far) & TICK_BIT != 0;
            if !tick {
                frozen.0.insert(test.name.to_ascii_lowercase());
            }
            if ticked.insert(test.object, tick).is_some_and(|t| t != tick) {
                changes.push(format!("draw distance: [{}] {activity:?}: {} (object-lighting.md rule 37: the update tick)", test.name, if tick { "updated again" } else { "frozen: drawn, not updated" }));
            }
        }
        // Shadow and wall-light systems skip roots with an explicit layer.
        // Keep that marker on distant scenery but let the camera see layer 0.
        if normal {
            if layer.is_some() {
                commands.entity(entity).remove::<Propagate<RenderLayers>>();
            }
        } else {
            let desired = RenderLayers::layer(if drawn { 0 } else { OFF_LAYER });
            if layer.is_none_or(|l| l.0 != desired) {
                commands.entity(entity).insert(Propagate(desired));
            }
        }
        if !seen.insert(test.object) {
            continue;
        }
        // Rule 41: the collider follows bit 0x8; colliders exist at load,
        // so only a loss or a later gain is a switch.
        let has_collider = activity.groups(always, near, far) & COLLIDER_BIT != 0;
        if test.character && has_collider {
            solid_characters.0.insert(test.name.to_ascii_lowercase());
        }
        // Rule 37: its own lights shine while it has bit 0x400 (M1 7c).
        if activity.groups(always, near, far) & crate::scene_lights::LIGHTS_BIT != 0 {
            lights_group.0.insert(test.object);
        }
        let was = solid.insert(test.object, has_collider);
        if was.unwrap_or(true) != has_collider {
            switches.0.push((test.name.clone(), has_collider, activity, d + test.radius));
        }
        *counts.entry(activity).or_default() += 1;
        *sources.entry(test.ball_from).or_default() += 1;
        hidden_objects += usize::from(!drawn);
        extra += usize::from(drawn && !normal);
        let to_position = (reference - transform.translation).length() * UNITS_PER_METRE;
        let entry = Some((d + test.radius, to_position, test.name.clone()));
        if activity == Activity::Off {
            if nearest_off.as_ref().is_none_or(|n| d + test.radius < n.0) {
                nearest_off = entry;
            }
        } else if farthest_on.as_ref().is_none_or(|n| d + test.radius > n.0) {
            farthest_on = entry;
        }
        let before = states.0.insert(test.object, activity);
        if before.is_none() && activity != Activity::Off && !drawn {
            changes.push(format!(
                "draw distance: [{}] {activity:?} but not drawn: groups always {:#x} near {:#x} far {:#x}",
                test.name, always, near, far
            ));
        }
        if before.is_some_and(|b| b != activity) {
            changes.push(format!(
                "draw distance: [{}] {:?} -> {activity:?} ({}); ball distance {:.0} (radius {:.0}), position {to_position:.0} from {}",
                test.name,
                before.unwrap(),
                if drawn { "drawn" } else { "not drawn" },
                d + test.radius,
                test.radius,
                if from_connor.is_some() { "Connor" } else { "the camera" }
            ));
        }
    }
    let now = Instant::now();
    let second = log_state.last.is_none_or(|t| now.duration_since(t).as_secs_f32() >= 1.0);
    if changes.is_empty() && !second {
        return;
    }
    let mut log = shared.log.lock().unwrap();
    for c in changes {
        log.detail(c);
    }
    if second {
        log_state.last = Some(now);
        let r = game(reference);
        log.detail(format!(
            "draw distance {}: from {} ({:.0}, {:.0}, {:.0}), limit {limit:.0}: of {} objects {} near, {} far, {} off; {hidden_objects} not drawn; {} meshes with explicit layers; {extra} extra scenery objects; nearest off {}; farthest near/far {}",
            if light.haze_on { "on" } else { "off (F8)" },
            if from_connor.is_some() { "Connor" } else { "the camera" },
            r[0],
            r[1],
            r[2],
            seen.len(),
            counts.get(&Activity::Near).unwrap_or(&0),
            counts.get(&Activity::Far).unwrap_or(&0),
            counts.get(&Activity::Off).unwrap_or(&0),
            layered.iter().count(),
            describe(&nearest_off),
            describe(&farthest_on)
        ));
        log.detail(format!("draw distance: balls by source {sources:?}"));
    }
}

/// The group bit that puts an object's collider in the collision world
/// (rule 37).
pub const COLLIDER_BIT: u32 = 0x8;

/// At each game update, before the doors and Connor: applies the collider
/// switches the test saw (rule 41). Out: the object's boxes in
/// `ObjectColliders` are switched off (size 0, far below) and its view
/// boxes dropped, and the running game no longer clicks it; back: they
/// are put back as they were (doors, chests and moving objects are moved
/// to where they stand by their own update). A deleted object stays out.
pub fn apply_collider_switches(
    mut switches: ResMut<ColliderSwitches>,
    mut out: ResMut<SwitchedOut>,
    sim: Option<ResMut<crate::door_view::DoorSim>>,
    colliders: Option<ResMut<crate::terrain_view::ObjectColliders>>,
    view: Option<ResMut<crate::terrain_view::ViewBlockerSet>>,
    shared: Res<Shared>,
) {
    if switches.0.is_empty() {
        return;
    }
    let (mut sim, mut colliders, mut view) = (sim, colliders, view);
    let updates = sim.as_ref().map_or(0, |s| s.active.world.updates);
    let mut lines = Vec::new();
    for (name, on, activity, distance) in std::mem::take(&mut switches.0) {
        let key = name.to_ascii_lowercase();
        if let Some(s) = sim.as_mut() {
            if s.active.world.is_deleted(&name) {
                continue;
            }
            s.active.switch_collider(&name, on);
        }
        let (boxes, views) = if on {
            let (boxes, views) = out.0.remove(&key).unwrap_or_default();
            if let Some(c) = colliders.as_mut() {
                for (i, b) in &boxes {
                    c.0[*i] = b.clone();
                    // traps.md rule 8b (Q202 b): a collider entering the collision
                    // world immediately tests overlap against matching active traps
                    // (e.g. Dead City's `girlbump.01`/`girlbump.02`/`girlbx.02` in `girltrap`).
                    if b.min != b.max && b.kind.collision_type != 0 {
                        if let Some(s) = sim.as_mut() {
                            let balls = kq8_core::collide::BallStack::from_box(b.min, b.max);
                            let v = kq8_core::trap::Visitor {
                                name: &b.name,
                                collision_type: b.kind.collision_type,
                                from: b.placement.position,
                                position: b.placement.position,
                                min: b.min,
                                max: b.max,
                                balls: &balls,
                            };
                            s.active.object_moved(&v);
                        }
                    }
                }
            }
            let n = views.len();
            if let Some(v) = view.as_mut() {
                v.boxes.extend(views);
            }
            (boxes.len(), n)
        } else {
            let mut saved = Vec::new();
            if let Some(c) = colliders.as_mut() {
                for (i, b) in c.0.iter_mut().enumerate().filter(|(_, b)| b.name.eq_ignore_ascii_case(&name) && b.min != b.max) {
                    saved.push((i, b.clone()));
                    crate::door_view::switch_off(b);
                }
            }
            let mut views = Vec::new();
            if let Some(v) = view.as_mut() {
                let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut v.boxes).into_iter().partition(|b| b.name.eq_ignore_ascii_case(&name));
                v.boxes = kept;
                views = gone;
            }
            let counts = (saved.len(), views.len());
            out.0.entry(key).or_default().0.extend(saved);
            out.0.get_mut(&name.to_ascii_lowercase()).expect("just made").1.extend(views);
            counts
        };
        lines.push(format!(
            "update {updates}: collider switch: [{name}] {activity:?} at ball distance {distance:.0}: collider {} ({boxes} box(es) for Connor, {views} view box(es){})",
            if on { "back" } else { "out" },
            if sim.is_some() { ", clicks follow" } else { "" }
        ));
    }
    // traps.md rule 8b (Q202 b): after the first draw-distance pass switches
    // distant colliders out, test all remaining initially-active colliders once
    // against traps so objects starting Near inside a trap enter it immediately.
    if !out.1 {
        out.1 = true;
        if let (Some(c), Some(s)) = (colliders.as_deref(), sim.as_mut()) {
            for b in &c.0 {
                if b.min != b.max && b.kind.collision_type != 0 {
                    let balls = kq8_core::collide::BallStack::from_box(b.min, b.max);
                    let v = kq8_core::trap::Visitor {
                        name: &b.name,
                        collision_type: b.kind.collision_type,
                        from: b.placement.position,
                        position: b.placement.position,
                        min: b.min,
                        max: b.max,
                        balls: &balls,
                    };
                    s.active.object_moved(&v);
                }
            }
        }
    }
    let mut log = shared.log.lock().unwrap();
    for l in lines {
        log.detail(l);
    }
}

/// "[name] ball centre at D (position at P)" for the log.
fn describe(o: &Option<(f32, f32, String)>) -> String {
    match o {
        Some((ball, position, name)) => format!("[{name}] ball centre {ball:.0}, position {position:.0}"),
        None => "none".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gnome_start_room_and_placed_origin_are_both_in_range() {
        let balls = ShapeBalls::new(None, [("gnome05.dig", [-12800., -68352., -256.], [15360., -31488., 3328.])].into_iter());
        let p = Placement::from_section(&kq8_data::kq_text::parse(b"[gnome05]\n")[0]);
        let test = balls.test_at(&p, 0);
        let start = Vec3::from(crate::to_bevy([3947., -61235., 25.], [0.; 3]));
        assert!(test.distance(start, &Transform::IDENTITY) < 0.);
        assert!(test.distance(Vec3::ZERO, &Transform::IDENTITY) < 0.);
        assert!(test.distance(Vec3::splat(1000.), &Transform::IDENTITY) > 25000.);
    }

    #[test]
    fn building_distance_uses_origin_but_keeps_box_middle_for_shadows() {
        let shape = ShapeBalls::new(None, [("room.dig", [0.0, 0.0, 0.0], [100.0, 200.0, 300.0])].into_iter());
        let mut placement = Placement::from_section(&kq8_data::kq_text::parse(b"[room]\n")[0]);
        placement.name = "room".into();
        let test = shape.test_at(&placement, 0);
        assert_eq!(test.centre, Vec3::ZERO);
        assert!((test.radius - 187.08287).abs() < 0.01);
        assert_eq!(shape.building_box_centre(0), Some([50.0, 100.0, 150.0]));
    }

    #[test]
    fn character_bounds_lookup_uses_three_exact_case_sensitive_steps() {
        let (table, problems) = BoundingBoxes::parse(
            b"[BoundingBoxes]\n\
nItems=4\n\
item0=Archon -100 -100 0 100 100 1800\n\
item1=arcstop.kqs -50 -50 0 50 50 900\n\
item2=heroType -200 -200 0 200 200 2000\n\
item3=HeroName -150 -150 0 150 150 1500\n",
        );
        assert!(problems.is_empty(), "{problems:?}");
        let balls = ShapeBalls::new(Some(table), std::iter::empty());
        let placement = |name: &str| {
            let mut p = Placement::from_section(&kq8_data::kq_text::parse(b"[c]\n")[0]);
            p.name = name.to_string();
            p
        };

        // Q211: Snowexit's archon1 misses all three exact lookups.
        assert_eq!(balls.character_box("archon1", Some("archon"), Some("arc1stop.kqs")), None);
        let t_miss = balls.test_character(&placement("archon1"), Some("archon"), Some("arc1stop.kqs"));
        assert_eq!((t_miss.radius, t_miss.ball_from), (1.0, "character without a box: radius 1"));

        // Exact capitalized name matches.
        assert_eq!(
            balls.character_box("Archon", Some("archon"), Some("arc1stop.kqs")),
            Some(([-100.0, -100.0, 0.0], [100.0, 100.0, 1800.0]))
        );
        assert_eq!(
            balls.test_character(&placement("Archon"), Some("archon"), Some("arc1stop.kqs")).ball_from,
            "BOUNDS.KQ by the character's name"
        );

        // 3rd fallback: starting movement's model filename (exact case).
        assert_eq!(
            balls.character_box("archon1", Some("archon"), Some("arcstop.kqs")),
            Some(([-50.0, -50.0, 0.0], [50.0, 50.0, 900.0]))
        );
        assert_eq!(
            balls.test_character(&placement("archon1"), Some("archon"), Some("arcstop.kqs")).ball_from,
            "BOUNDS.KQ by the character's start shape"
        );
        assert_eq!(balls.character_box("archon1", Some("archon"), Some("ArcStop.kqs")), None);

        // Precedence: monsterType > name > start_shape.
        assert_eq!(
            balls.character_box("HeroName", Some("heroType"), Some("arcstop.kqs")),
            Some(([-200.0, -200.0, 0.0], [200.0, 200.0, 2000.0]))
        );
        assert_eq!(
            balls.test_character(&placement("HeroName"), Some("heroType"), Some("arcstop.kqs")).ball_from,
            "BOUNDS.KQ by the character's type"
        );
    }

    #[test]
    fn haze_off_does_not_reveal_hidden_objects() {
        // Non-hidden, haze on: drawn iff groups carry a draw bit.
        assert!(!is_drawn(false, true, 6));
        assert!(is_drawn(false, true, 6 | 0x40));

        // Non-hidden, haze off (F8): drawn even when off by distance.
        assert!(is_drawn(false, false, 6));

        // Hidden (e.g. brikwall after setHidden 1): not drawn when groups lack draw bits,
        // whether haze is on or off.
        assert!(!is_drawn(true, true, 6));
        assert!(!is_drawn(true, false, 6));

        // Hidden, but groupsAlways carries a draw bit (objects.md Q18): still drawn.
        assert!(is_drawn(true, false, 0x46));
        assert!(is_drawn(true, true, 0x46));
    }
}
