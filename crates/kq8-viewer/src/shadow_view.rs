//! Shadows drawn (M4 steps 4d-7b-2 and 4d-7b-4): the meshes, their
//! material, and plain objects' shadows. Characters' and Connor's are cast
//! in `anim_view::shadow_draw`; the geometry is `kq8_core::shadow`.
//!
//! Rules from `docs/behaviour/characters.md` rules 36 and 37 ("Plain
//! objects", Q123 d): a plain object casts when (the world's mask) AND (its
//! `shadowMask`, default 8) is not 0 and it is solid, only while it is
//! drawn (near or far, not hidden); the same direction, 20 lift and 0.5 as
//! characters. Buildings only receive. `allowShadows` is taken as on (as
//! for characters; Daventry's `world.cs` says 1).
//!
//! Ours: a plain object's shadow is worked out again only when what is
//! shown of it (its parts and its place) changes, so a still object costs
//! nothing after its first frame. The terrain search uses its model's
//! points (as for characters, 4d-7b-2).
//!
//! Buildings receive (M4 4d-7b-3, rule 37 (2)): [`BuildingShadows`] holds
//! each building copy's drawn surfaces; [`receivers`] adds those of the
//! near and far ones that `kq8_core::shadow::building_receivers` picks to
//! the terrain's, for characters, Connor and plain objects alike.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use bevy::prelude::*;
use bevy::camera::visibility::RenderLayers;
use kq8_core::shadow;

use crate::draw_distance::{DistanceTest, ObjectActivity};
use crate::log::Log;
use crate::object_light::ObjectLight;

/// The world's shadow mask and live `allowShadows` flag (`characters.md` rule 36).
#[derive(Resource)]
pub struct ShadowWorld {
    pub mask: u32,
    pub allow: bool,
}

/// Shared by the original projected shadow and the traced shadow.
/// The first-person mesh contains the arms, not the standing body.
pub fn connor_casts_shadow(mask: u32, first_person: bool, translucent: bool) -> bool {
    mask & 1 != 0 && !first_person && !translucent
}

/// The ball stored in a model's `.kqs` file (`characters.md` rule 37 (2),
/// Q135; M4 4d-7b-5b): radius and centre in the model's own space, game
/// units. On each shown frame entity (and each still object's part),
/// whose place is the model's own space in the world.
#[derive(Component, Clone, Copy, Debug)]
pub struct ModelBall {
    pub radius: f32,
    pub centre: [f32; 3],
}

impl ModelBall {
    pub fn of((radius, centre): (f32, [f32; 3])) -> Self {
        ModelBall { radius, centre }
    }
}

/// Rule 37 (2): the caster of a shown model whose own space is placed at
/// `at`: origin and axes (turned with its heading) in the game's world.
pub fn caster(at: &GlobalTransform, ball: &ModelBall) -> shadow::Caster {
    // Bevy (x, y, z) = game (x, z, −y) / 100.
    let o = at.translation() * 100.0;
    let axis = |e: [f32; 3]| {
        let v = at.affine().transform_vector3(Vec3::new(e[0], e[2], -e[1])).normalize_or_zero();
        [v.x, -v.z, v.y]
    };
    shadow::Caster { origin: [o.x, -o.z, o.y], axes: [axis([1.0, 0.0, 0.0]), axis([0.0, 1.0, 0.0]), axis([0.0, 0.0, 1.0])], centre: ball.centre, radius: ball.radius }
}

/// Every building copy that can receive shadows (M4 4d-7b-3): its draw
/// distance number (`DistanceTest::object`) and its drawn surfaces.
#[derive(Resource, Default)]
pub struct BuildingShadows(pub Vec<(u32, shadow::ReceivingBuilding)>);

impl BuildingShadows {
    /// Those near or far in the last draw-distance test (rule 37 (2):
    /// "active"); with no test yet, none.
    pub fn active<'a>(&'a self, states: Option<&ObjectActivity>) -> Vec<(u32, &'a shadow::ReceivingBuilding)> {
        let Some(states) = states else { return Vec::new() };
        self.0.iter().filter(|(id, _)| states.0.get(id).is_some_and(|a| *a != kq8_data::objects::Activity::Off)).map(|(id, b)| (*id, b)).collect()
    }
}

/// What a caster's shadow lies on (rule 37), for the logs too.
pub struct Receivers {
    pub triangles: Vec<[shadow::V3; 3]>,
    /// How many of `triangles` (the first ones) are the terrain's.
    pub terrain: usize,
    /// The buildings' pick (its triangles moved into `triangles`).
    pub pick: shadow::BuildingPick,
    /// No stored ball: the box around its points stood in (ours).
    pub fallback: bool,
}

/// Rule 37: the terrain's triangles (within 1,500 of the ground) and those
/// of the `buildings` (active ones) that `shadow::building_receivers`
/// picks for `caster` (its model's stored ball; without one, our fallback:
/// the box around `corners`, the shown model's points).
pub fn receivers(ground: &kq8_data::Terrain, position: shadow::V3, corners: &[shadow::V3], dir: shadow::V3, caster: Option<shadow::Caster>, buildings: &[(u32, &shadow::ReceivingBuilding)]) -> Receivers {
    let mut out = Receivers { triangles: Vec::new(), terrain: 0, pick: shadow::BuildingPick::default(), fallback: caster.is_none() };
    if corners.is_empty() {
        return out;
    }
    out.triangles = shadow::terrain_receivers(ground, position, corners, dir);
    out.terrain = out.triangles.len();
    let Some(caster) = caster.or_else(|| shadow::Caster::around(corners)) else { return out };
    out.pick = shadow::building_receivers(buildings.iter().map(|(_, b)| *b), &caster, dir);
    out.triangles.append(&mut out.pick.triangles);
    out
}

/// The stored ball of what is shown under `root` (itself first, then its
/// shown children), as a caster.
fn shown_caster(root: Entity, children: &Query<&Children>, visibility: &Query<&Visibility>, balls: &Query<(&GlobalTransform, &ModelBall)>) -> Option<shadow::Caster> {
    if visibility.get(root).is_ok_and(|v| *v == Visibility::Hidden) {
        return None;
    }
    if let Ok((at, ball)) = balls.get(root) {
        return Some(caster(at, ball));
    }
    children.get(root).into_iter().flat_map(|c| c.iter()).find_map(|c| shown_caster(c, children, visibility, balls))
}

/// The shadows' look: unlit, multiply blending at the strength 0.5 (each
/// layer halves what is under it), no haze (rule 37).
pub fn shadow_material(materials: &mut Assets<StandardMaterial>) -> Handle<StandardMaterial> {
    let v = shadow::STRENGTH;
    materials.add(StandardMaterial {
        // Half of the brightness as shown (sRGB), as an 8-bit screen
        // halves it; Bevy blends in linear light, where 0.5 would only
        // darken to about 73 % (the user's check 2026-10-21: too light).
        base_color: Color::srgb(v, v, v),
        alpha_mode: AlphaMode::Multiply,
        unlit: true,
        cull_mode: None,
        fog_enabled: false,
        ..default()
    })
}

/// The triangles of a shown model frame (`frame`'s children), in the
/// game's space and corner order (Bevy's run anticlockwise, the game's
/// clockwise: (a, c, b)).
pub fn frame_triangles(frame: Entity, children: &Query<&Children>, parts: &PartQuery, meshes: &Assets<Mesh>, sources: &FrameSources) -> Vec<[shadow::V3; 3]> {
    let mut model = Vec::new();
    for part in children.get(frame).into_iter().flat_map(|c| c.iter()) {
        mesh_triangles(part, parts, meshes, sources, &mut model);
    }
    model
}

/// Animated parts' points for shadows ("Animation memory" steps 1 and 4,
/// DESIGN): their meshes are on the graphics card only, so a shadow builds
/// a shown part's points from the parsed model (the same
/// `Shape::geometry`, the same corners in the same order). A few thousand
/// recent parts' points are kept.
#[derive(Resource, Default)]
pub struct FrameSources {
    /// Parts' points by (model, sequence, node, material).
    slot_cache: Mutex<HashMap<(usize, usize, usize, i32), Points>>,
    /// Frames' points built, and the time spent, for the log.
    pub built: AtomicU64,
    pub build_ns: AtomicU64,
}

/// A frame's points in Bevy's space.
type Points = Arc<Vec<[f32; 3]>>;

/// A part drawn the new way (step 4): what it shows now, so a shadow can
/// build its points from the model (the node's triangles of the material,
/// as `model_mesh` wrote them).
#[derive(Component, Clone)]
pub struct AnimSlot {
    /// Index into the same packed corners used by the animated mesh.
    pub topology: u32,
    pub source: Option<crate::load::FrameShape>,
    pub sequence: usize,
    pub node: usize,
    pub material: i32,
    /// Where the slot stands in its object (Bevy units): its part's ball
    /// centre.
    pub offset: Vec3,
}

/// The query shadows read parts through.
pub type PartQuery<'w, 's> = Query<'w, 's, (&'static GlobalTransform, &'static Mesh3d, Option<&'static AnimSlot>)>;

/// Recent frames' points kept (each a few hundred triangles).
const KEPT_FRAMES: usize = 4096;

impl FrameSources {
    /// A part's points in Bevy's space, in the corner order `model_mesh`
    /// writes.
    fn slot_points(&self, slot: &AnimSlot) -> Option<Points> {
        let source = slot.source.as_ref()?;
        let key = (Arc::as_ptr(&source.shape) as usize, slot.sequence, slot.node, slot.material);
        let mut cache = self.slot_cache.lock().unwrap();
        if let Some(p) = cache.get(&key) {
            return Some(p.clone());
        }
        let started = std::time::Instant::now();
        let geometry = source.shape.geometry(slot.sequence);
        let points: Vec<[f32; 3]> = geometry
            .triangles
            .iter()
            .filter(|t| t.node == slot.node && t.material == slot.material)
            .flat_map(|t| [0, 2, 1].map(|k| crate::to_bevy(t.positions[k], [0.0; 3])))
            .collect();
        self.built.fetch_add(1, Ordering::Relaxed);
        self.build_ns.fetch_add(started.elapsed().as_nanos() as u64, Ordering::Relaxed);
        if cache.len() >= KEPT_FRAMES {
            cache.clear();
        }
        let points = Arc::new(points);
        cache.insert(key, points.clone());
        Some(points)
    }

    /// "N frames' points built for shadows, M ms in all".
    pub fn line(&self) -> String {
        let (n, ns) = (self.built.load(Ordering::Relaxed), self.build_ns.load(Ordering::Relaxed));
        format!("{n} frames' points built for shadows from the models, {:.1} ms in all ({:.3} ms each)", ns as f64 / 1e6, if n == 0 { 0.0 } else { ns as f64 / 1e6 / n as f64 })
    }
}

/// One mesh entity's triangles in the game's space and corner order.
pub(crate) fn mesh_triangles(part: Entity, parts: &PartQuery, meshes: &Assets<Mesh>, sources: &FrameSources, model: &mut Vec<[shadow::V3; 3]>) {
    let Ok((at, handle, slot)) = parts.get(part) else { return };
    // Step 4: a part drawn the new way, from its model.
    if let Some(slot) = slot {
        let Some(points) = sources.slot_points(slot) else { return };
        let game: Vec<shadow::V3> = points.iter().map(|&q| at.transform_point(Vec3::from(q) - slot.offset)).map(|v| [v.x * 100.0, -v.z * 100.0, v.y * 100.0]).collect();
        model.extend(game.as_chunks::<3>().0.iter().map(|t| [t[0], t[2], t[1]]));
        return;
    }
    // Other models (still objects): from the mesh; a mesh on the graphics
    // card only has no points here.
    let Some(mesh) = meshes.get(&handle.0).filter(|m| m.asset_usage.contains(bevy::asset::RenderAssetUsages::MAIN_WORLD)) else { return };
    let Some(bevy::mesh::VertexAttributeValues::Float32x3(points)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else { return };
    // Bevy (x, y, z) = game (x, z, −y) / 100, so back: (x, −z, y) × 100.
    let game: Vec<shadow::V3> = points.iter().map(|&q| at.transform_point(Vec3::from(q))).map(|v| [v.x * 100.0, -v.z * 100.0, v.y * 100.0]).collect();
    let corners: Vec<usize> = match mesh.try_indices_option().ok().flatten() {
        Some(ix) => ix.iter().collect(),
        None => (0..game.len()).collect(),
    };
    model.extend(corners.as_chunks::<3>().0.iter().map(|t| [game[t[0]], game[t[2]], game[t[1]]]));
}

/// The mesh entities shown under `root` (not under a hidden entity).
pub(crate) fn shown_meshes(root: Entity, children: &Query<&Children>, visibility: &Query<&Visibility>, parts: &PartQuery, out: &mut Vec<Entity>) {
    if visibility.get(root).is_ok_and(|v| *v == Visibility::Hidden) {
        return;
    }
    if parts.contains(root) {
        out.push(root);
    }
    for c in children.get(root).into_iter().flat_map(|c| c.iter()) {
        shown_meshes(c, children, visibility, parts, out);
    }
}

/// A shadow's entity: its mesh, and whether it is shown.
pub struct ShadowSlot {
    entity: Entity,
    mesh: Handle<Mesh>,
    shown: bool,
}

/// Puts `cast` into the shadow `slot` (made on first use). With nothing to
/// draw the entity is hidden and its mesh left as it was: an empty mesh
/// makes Bevy warn every frame.
pub fn show_shadow(cast: &[[shadow::V3; 3]], slot: &mut Option<ShadowSlot>, commands: &mut Commands, meshes: &mut Assets<Mesh>, material: &Handle<StandardMaterial>) {
    if cast.is_empty() {
        if let Some(s) = slot.as_mut().filter(|s| s.shown) {
            commands.entity(s.entity).insert(Visibility::Hidden);
            s.shown = false;
        }
        return;
    }
    // Bevy's space and corner order.
    let positions: Vec<[f32; 3]> = cast.iter().flat_map(|t| [t[0], t[2], t[1]]).map(|q| [q[0] / 100.0, q[2] / 100.0, -q[1] / 100.0]).collect();
    let normals = vec![[0.0, 1.0, 0.0]; positions.len()];
    let mut mesh = Mesh::new(bevy::mesh::PrimitiveTopology::TriangleList, bevy::asset::RenderAssetUsages::default());
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    match slot {
        Some(s) => {
            if let Some(mut m) = meshes.get_mut(&s.mesh) {
                *m = mesh;
            }
            if !s.shown {
                commands.entity(s.entity).insert(Visibility::Inherited);
                s.shown = true;
            }
        }
        None => {
            let h = meshes.add(mesh);
            let entity = commands.spawn((crate::shadow_map::ProjectedShadow, Mesh3d(h.clone()), MeshMaterial3d(material.clone()), Transform::default(), Visibility::Inherited, bevy::light::NotShadowCaster)).id();
            *slot = Some(ShadowSlot { entity, mesh: h, shown: true });
        }
    }
}

type ShadowKey = (Vec<Entity>, [u32; 7], Vec<u32>, Vec<(usize, usize)>);

/// One plain object's shadow: what it was worked out from, and its slot.
#[derive(Default)]
pub struct ObjectShadow {
    /// Its shown meshes, its place, the active buildings' numbers, and
    /// what its new-way parts show (step 4).
    key: Option<ShadowKey>,
    slot: Option<ShadowSlot>,
    pieces: usize,
    /// Building surfaces it lies on (4d-7b-3).
    on_buildings: usize,
    /// Worked out with our fallback box (no stored ball).
    fallback: bool,
}

/// Both original projection systems must yield to the traced pass together.
pub fn traced_shadows(view: Option<u32>) -> bool {
    matches!(view, Some(4 | 5))
}

#[test]
fn original_shadows_resume_after_traced_views() {
    assert_eq!([None, Some(4), Some(5), Some(0)].map(traced_shadows), [false, true, true, false]);
}

/// `shadows.log` and the counts for it.
#[derive(Default)]
pub struct ShadowLog {
    log: Option<Log>,
    traced: bool,
    frames: u64,
    worked_out: usize,
    /// Time spent in this system, for the log.
    spent: std::time::Duration,
}

/// Rule 37 "Plain objects" (M4 4d-7b-4): every drawn object whose test
/// says it casts (not a character, not a building) gets its shown parts
/// thrown along the sun onto the terrain; worked out again only when its
/// shown parts or its place change. Every 10 s a count in `shadows.log`.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn object_shadow_draw(
    mut commands: Commands,
    world: Option<Res<ShadowWorld>>,
    light: Option<Res<ObjectLight>>,
    ground: Option<Res<crate::terrain_view::GroundLookup>>,
    roots: Query<(Entity, &DistanceTest, &GlobalTransform, Has<bevy::app::Propagate<RenderLayers>>)>,
    children: Query<&Children>,
    parts: PartQuery,
    visibility: Query<&Visibility>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut material: Local<Option<Handle<StandardMaterial>>>,
    mut shadows: Local<HashMap<Entity, ObjectShadow>>,
    mut log: Local<ShadowLog>,
    (buildings, activity, balls, change, mut seen, sources, mut prev_allow): (
        Option<Res<BuildingShadows>>,
        Option<Res<ObjectActivity>>,
        Query<(&GlobalTransform, &ModelBall)>,
        Res<crate::world_build::WorldChange>,
        Local<u64>,
        Option<Res<FrameSources>>,
        Local<Option<bool>>,
    ),
) {
    let no_sources = FrameSources::default();
    let sources = sources.as_deref().unwrap_or(&no_sources);
    // A new world (M6 6e-2): the old objects' shadows are dropped.
    if crate::world_build::new_world(&change, &mut seen) {
        shadows.clear();
        *log = ShadowLog::default();
        *prev_allow = None;
    }
    let (Some(world), Some(ground)) = (world, ground) else { return };
    let active = buildings.as_deref().map(|b| b.active(activity.as_deref())).unwrap_or_default();
    let active_ids: Vec<u32> = active.iter().map(|(id, _)| *id).collect();
    let started = std::time::Instant::now();
    let dir = shadow::direction(light.as_ref().and_then(|l| l.lights.suns.first()).map(|s| s.aim));
    let material = material.get_or_insert_with(|| shadow_material(&mut materials)).clone();
    let traced = traced_shadows(light.as_ref().and_then(|l| l.surface_view));
    if traced && log.traced { return; }
    if log.log.is_none() && log.frames == 0 {
        log.log = Log::create("shadows").ok();
        let casting = roots.iter().filter(|(_, t, _, _)| !t.character && kq8_data::characters::casts_shadow(world.mask, t.shadow_mask, world.allow, 256.0)).count();
        let line = format!(
            "plain objects' shadows (characters.md rule 37, M4 4d-7b-4): world mask {}, allowShadows {}, {casting} of {} objects cast (shadowMask, default 8; not buildings, see-through objects or characters); sun direction ({:.3}, {:.3}, {:.3})",
            world.mask,
            u8::from(world.allow),
            roots.iter().count(),
            dir[0],
            dir[1],
            dir[2]
        );
        let mut names: Vec<&str> = roots.iter().filter(|(_, t, _, _)| !t.character && kq8_data::characters::casts_shadow(world.mask, t.shadow_mask, world.allow, 256.0)).map(|(_, t, _, _)| t.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        if let Some(l) = log.log.as_mut() {
            l.summary(line);
            l.detail(format!("casting: {}", names.join(", ")));
        }
    }
    if traced != log.traced {
        log.traced = traced;
        if traced {
            // Also hide cached projections whose source was since removed.
            // Dropping the key forces stationary props to redraw on return.
            for entry in shadows.values_mut() {
                show_shadow(&[], &mut entry.slot, &mut commands, &mut meshes, &material);
                *entry = ObjectShadow { slot: entry.slot.take(), ..Default::default() };
            }
        }
        if let Some(l) = log.log.as_mut() {
            l.summary(format!("plain object projections suppressed by traced lighting={traced}"));
        }
    }
    if traced { return; }
    if prev_allow.is_some_and(|was| was != world.allow) {
        let next_frame = log.frames + 1;
        if let Some(l) = log.log.as_mut() {
            l.detail(format!("frame {next_frame}: allowShadows {} -> {} (rule 36)", u8::from(!world.allow), u8::from(world.allow)));
        }
    }
    *prev_allow = Some(world.allow);
    log.frames += 1;
    let mut shown = 0;
    let mut pieces = 0;
    let mut on_buildings = (0, 0);
    let mut fallbacks = 0;
    for (root, test, at, off) in &roots {
        if test.character {
            continue;
        }
        let casts = world.allow && kq8_data::characters::casts_shadow(world.mask, test.shadow_mask, true, 256.0);
        if !casts {
            if let Some(entry) = shadows.get_mut(&root) {
                if entry.pieces > 0 || entry.key.is_some() {
                    show_shadow(&[], &mut entry.slot, &mut commands, &mut meshes, &material);
                    entry.pieces = 0;
                    entry.on_buildings = 0;
                    entry.fallback = false;
                    entry.key = None;
                }
            }
            continue;
        }
        let entry = shadows.entry(root).or_default();
        let mut meshes_shown = Vec::new();
        let drawn = !off && visibility.get(root).is_ok_and(|v| *v != Visibility::Hidden);
        if drawn {
            shown_meshes(root, &children, &visibility, &parts, &mut meshes_shown);
        }
        let (r, t) = (at.rotation(), at.translation());
        let place = [r.x, r.y, r.z, r.w, t.x, t.y, t.z].map(f32::to_bits);
        // Step 4: a slot shows another frame with the same entity.
        let slots: Vec<(usize, usize)> = meshes_shown.iter().filter_map(|e| parts.get(*e).ok().and_then(|(_, _, s)| s.map(|s| (s.sequence, s.node)))).collect();
        let key = Some((meshes_shown, place, active_ids.clone(), slots));
        if entry.key != key {
            let mut model = Vec::new();
            for &m in key.as_ref().map_or(&[][..], |k| &k.0[..]) {
                mesh_triangles(m, &parts, &meshes, sources, &mut model);
            }
            let position = [t.x * 100.0, -t.z * 100.0, t.y * 100.0];
            let corners: Vec<shadow::V3> = model.iter().flatten().copied().collect();
            let caster = if model.is_empty() { None } else { shown_caster(root, &children, &visibility, &balls) };
            let on = receivers(&ground.0, position, &corners, dir, caster, &active);
            let cast = shadow::cast(&model, dir, &on.triangles);
            entry.pieces = cast.len();
            entry.on_buildings = on.pick.surfaces;
            entry.fallback = on.fallback && !model.is_empty();
            show_shadow(&cast, &mut entry.slot, &mut commands, &mut meshes, &material);
            entry.key = key;
            log.worked_out += 1;
        }
        if entry.pieces > 0 {
            shown += 1;
            pieces += entry.pieces;
        }
        if entry.on_buildings > 0 {
            on_buildings.0 += 1;
            on_buildings.1 += entry.on_buildings;
        }
        fallbacks += usize::from(entry.fallback);
    }
    log.spent += started.elapsed();
    if log.frames % 600 == 1 {
        let line = format!(
            "frame {}: {shown} plain objects' shadows shown, {pieces} pieces; {} of them reach building surfaces ({} surfaces; {} buildings active); {} without a stored model ball (fallback box); worked out {} times so far; {:.3} ms a frame on average in this system; {}",
            log.frames,
            on_buildings.0,
            on_buildings.1,
            active.len(),
            fallbacks,
            log.worked_out,
            log.spent.as_secs_f64() * 1000.0 / log.frames as f64,
            sources.line()
        );
        if let Some(l) = log.log.as_mut() {
            l.detail(line);
        }
    }
}
