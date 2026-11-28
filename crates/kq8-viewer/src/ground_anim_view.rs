//! Ground animators in the ground view (M3 step 3b-3, docs/DESIGN.md;
//! rules: docs/behaviour/emitters.md "Ground animators").
//!
//! - The animators live in `kq8_core::ground_anim`. They are checked every
//!   drawn frame, not on the 15-per-second update (Q49, M3 step 3r-1), on
//!   continuous game time: the fixed clock's time plus the time already
//!   run since its last update.
//! - Each animated square is its own entity, taken out of the normal
//!   ground mesh. When its material changes, it gets that material's
//!   texture, but keeps the orientation of its own (loaded) material
//!   (emitters.md ground animator rule 2, Q50).
//! - The U key's views treat these squares as surface squares (hidden in
//!   "floor only", see-through in "both" where the floor differs).
//!
//! Log: `kq8-artifacts/logs/ground_anim.log`, every change with its game
//! time, material and the seconds since the animator's last change.

use std::collections::BTreeMap;

use bevy::image::ImageAddressMode;
use bevy::prelude::*;
use kq8_core::ground_anim::GroundAnimator;

use crate::light_view::GroundLight;
use crate::load::GroundAnimAssets;
use crate::log::Log;
use crate::terrain_view::FloorView;
use crate::ground_haze::{ground_material, with_opacity, GroundMaterial};
use crate::object_light::ObjectLight;
use crate::{mesh_from, to_bevy, Shared};

/// Opacity of an animated square over a different floor in the U key's
/// "both" view (the same as the rest of the surface there).
const SURFACE_SEE_THROUGH: f32 = 0.35;

#[derive(Resource)]
pub struct LoadedGroundAnim(pub Option<GroundAnimAssets>);

/// What scripts asked of the ground, waiting for the next drawn frame:
/// `terAnimSwitch` (animator name, flag, where it came from; D-8a) and
/// `matchHeights` (its five numbers, where; D-8b, `ground_drain_view`).
#[derive(Resource, Default)]
pub struct GroundAsks {
    pub switches: Vec<(String, Option<bool>, String)>,
    pub puzzles: Vec<(String, i32, String)>,
    pub drains: Vec<([i64; 5], String)>,
}

/// A material's (opaque, see-through) look.
type SquareLook = (Handle<GroundMaterial>, Handle<GroundMaterial>);

/// One square's entity and what it shows now.
struct DrawnSquare {
    entity: Entity,
    shown: Option<u8>,
    floor_differs: bool,
}

#[derive(Resource)]
pub struct GroundAnimSim {
    animators: Vec<GroundAnimator>,
    materials: kq8_data::terrain::Grid,
    squares: BTreeMap<(usize, usize), DrawnSquare>,
    meshes: BTreeMap<((usize, usize), u8), Handle<Mesh>>,
    /// Per material: (opaque, see-through); `None` = not drawn.
    looks: BTreeMap<u8, Option<SquareLook>>,
    /// The U view the squares were last drawn for.
    view: u8,
    /// Game time (s) of the next 10-second summary.
    next_summary: f64,
    /// Per animator: the game time of its last change, and the gaps seen.
    last_change: Vec<Option<f64>>,
    gaps: Vec<Gaps>,
    log: Log,
}

// A Bevy system gets everything it uses as arguments.
#[allow(clippy::too_many_arguments)]
pub fn setup_ground_anim(
    mut commands: Commands,
    mut loaded: ResMut<LoadedGroundAnim>,
    shared: Res<Shared>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<GroundMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut light: ResMut<GroundLight>,
    haze: Res<ObjectLight>,
) {
    let Some(assets) = loaded.0.take() else { return };
    let mut main_log = shared.log.lock().unwrap();
    let mut log = match Log::create("ground_anim") {
        Ok(l) => l,
        Err(e) => {
            main_log.summary(format!("ground animation: cannot create ground_anim.log: {e}; not started"));
            return;
        }
    };
    let mut built_meshes = BTreeMap::new();
    for (key, triangles) in assets.triangles {
        let mut positions = Vec::with_capacity(triangles.len() * 3);
        let mut uvs = Vec::with_capacity(triangles.len() * 3);
        let mut game = Vec::with_capacity(triangles.len() * 3);
        for t in &triangles {
            // Clockwise from above (the game's front) -> reversed for Bevy.
            for k in [0, 2, 1] {
                positions.push(to_bevy(t.positions[k], [0.0; 3]));
                uvs.push(t.uvs[k]);
                game.push(t.positions[k]);
            }
        }
        // Lit like the rest of the ground (M1 step 4c).
        built_meshes.insert(key, light.light_mesh(mesh_from(positions, uvs), &game, &mut meshes));
    }
    let mut looks = BTreeMap::new();
    for (m, look) in assets.looks {
        looks.insert(
            m,
            look.map(|look| {
                // One texture covers exactly one square: clamp at the edges.
                let material = ground_material(look, ImageAddressMode::ClampToEdge, &haze, &mut light, &mut images);
                let see_through = materials.add(with_opacity(&material, SURFACE_SEE_THROUGH));
                (materials.add(material), see_through)
            }),
        );
    }
    let mut squares = BTreeMap::new();
    for a in &assets.animators {
        for &sq in &a.squares {
            squares.entry(sq).or_insert_with(|| DrawnSquare {
                entity: commands.spawn((Transform::default(), Visibility::Hidden)).id(),
                shown: None,
                floor_differs: assets.floor_differs.contains(&sq),
            });
        }
    }
    let line = format!(
        "ground animation: {} animators, {} squares drawn as their own entities; log in {}",
        assets.animators.len(),
        squares.len(),
        log.path().display()
    );
    main_log.summary(&line);
    log.detail(line);
    for a in &assets.animators {
        log.detail(format!(
            "[{}] {} squares {:?}; cycle {:?} every {} s repeat {} running {} first change due at {:.3} s",
            a.name, a.squares.len(), a.squares, a.cycle, a.delay, a.repeat, a.running, a.due
        ));
    }
    let n = assets.animators.len();
    commands.insert_resource(GroundAnimSim {
        animators: assets.animators,
        materials: assets.materials,
        squares,
        meshes: built_meshes,
        looks,
        view: u8::MAX,
        next_summary: 10.0,
        last_change: vec![None; n],
        gaps: vec![Gaps::default(); n],
        log,
    });
}

impl GroundAnimSim {
    /// The meshes of the animated squares in columns `i0..i1`, rows
    /// `j0..j1` (every material each may show), for `matchHeights`.
    pub fn meshes_in(&self, (i0, i1): (usize, usize), (j0, j1): (usize, usize)) -> Vec<Handle<Mesh>> {
        self.meshes.iter().filter(|(((i, j), _), _)| (i0..i1).contains(i) && (j0..j1).contains(j)).map(|(_, h)| h.clone()).collect()
    }
}

/// Seconds between one animator's changes: smallest, largest, average.
#[derive(Clone, Default)]
struct Gaps {
    count: u64,
    sum: f64,
    min: f64,
    max: f64,
}

impl Gaps {
    fn add(&mut self, g: f64) {
        (self.min, self.max) = if self.count == 0 { (g, g) } else { (self.min.min(g), self.max.max(g)) };
        self.count += 1;
        self.sum += g;
    }
}

impl std::fmt::Display for Gaps {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        if self.count == 0 {
            return write!(f, "no gaps yet");
        }
        write!(f, "{} gaps {:.3}-{:.3} s, average {:.4} s", self.count, self.min, self.max, self.sum / self.count as f64)
    }
}

/// Every drawn frame: every animator's change due by now (Q49). Game time
/// = the fixed clock's time + the time run since its last update.
pub fn ground_anim_step(sim: Option<ResMut<GroundAnimSim>>, mut asks: ResMut<GroundAsks>, shared: Res<Shared>, fixed: Res<Time<Fixed>>, mut lookup: Option<ResMut<crate::terrain_view::GroundLookup>>) {
    let Some(mut sim) = sim else {
        for (name, _, at) in asks.switches.drain(..) {
            shared.log.lock().unwrap().summary(format!("{at}: terAnimSwitch {name}: no ground animators in this world; nothing"));
        }
        for (name, cmd, at) in asks.puzzles.drain(..) {
            shared.log.lock().unwrap().summary(format!("{at}: KQPuzzleCommand {cmd} to {name}: no ground animators in this world; nothing"));
        }
        return;
    };
    let sim = &mut *sim;
    let now = fixed.elapsed_secs_f64() + fixed.overstep().as_secs_f64();
    // terAnimSwitch (emitters.md, D-8a): before this frame's changes.
    for (name, flag, at) in asks.switches.drain(..) {
        let line = match sim.animators.iter_mut().find(|a| a.name.eq_ignore_ascii_case(&name)) {
            Some(a) => {
                let done = a.switch(flag);
                format!("game time {now:.4} s: {at}: terAnimSwitch [{}]{}: {done}", a.name, flag.map_or(String::new(), |f| format!(" flag {f}")))
            }
            None => format!("game time {now:.4} s: {at}: terAnimSwitch {name}: no such ground animator; nothing"),
        };
        shared.log.lock().unwrap().summary(&line);
        sim.log.detail(line);
    }
    // KQPuzzleCommand (emitters.md, Batch 6): step/start/stop named animator.
    for (name, cmd, at) in asks.puzzles.drain(..) {
        let mut applied_line = None;
        if let Some((k, a)) = sim.animators.iter_mut().enumerate().find(|(_, a)| a.name.eq_ignore_ascii_case(&name)) {
            let (change, msg) = a.puzzle_command(cmd, now, &mut sim.materials);
            let mut flags_info = String::new();
            if let Some(c) = change {
                sim.last_change[k] = Some(c.time);
                let mut flags_changed: BTreeMap<(u32, u32), usize> = BTreeMap::new();
                if let Some(t) = lookup.as_mut() {
                    for &(i, j) in &a.squares {
                        if let Some((old, new)) = t.0.set_square_material(i, j, c.material).filter(|(o, n)| o != n) {
                            *flags_changed.entry((old, new)).or_default() += 1;
                        }
                    }
                }
                flags_info = flags_changed
                    .iter()
                    .map(|((o, n), cnt)| format!("; ground flags {o:#x} -> {n:#x} on {cnt} squares"))
                    .collect();
            }
            applied_line = Some(format!("game time {now:.4} s: {at}: {msg}{flags_info}"));
        }
        let line = applied_line.unwrap_or_else(|| format!("game time {now:.4} s: {at}: KQPuzzleCommand {cmd} to {name}: no such ground animator; nothing"));
        shared.log.lock().unwrap().summary(&line);
        sim.log.detail(line);
    }
    for (k, a) in sim.animators.iter_mut().enumerate() {
        let Some(c) = a.update(now, &mut sim.materials) else { continue };
        let gap = sim.last_change[k].map(|last| c.time - last);
        if let Some(g) = gap {
            sim.gaps[k].add(g);
        }
        sim.last_change[k] = Some(c.time);
        // water.md (Q192, U-6): the squares' flags follow their material.
        let mut flags_changed: BTreeMap<(u32, u32), usize> = BTreeMap::new();
        if let Some(t) = lookup.as_mut() {
            for &(i, j) in &a.squares {
                if let Some((old, new)) = t.0.set_square_material(i, j, c.material).filter(|(o, n)| o != n) {
                    *flags_changed.entry((old, new)).or_default() += 1;
                }
            }
        }
        let flags = flags_changed.iter().map(|((o, n), k)| format!("; ground flags {o:#x} -> {n:#x} on {k} squares (water.md, Q192)")).collect::<String>();
        sim.log.detail(format!(
            "game time {:.4} s: [{}] entry {} material {} on {} squares{}{flags}",
            c.time,
            a.name,
            c.entry,
            c.material,
            a.squares.len(),
            gap.map_or(String::new(), |g| format!(", {g:.4} s after the last"))
        ));
    }
    // Every 10 s of game time: the gaps between changes so far.
    if now >= sim.next_summary {
        sim.next_summary += 10.0;
        let summary: Vec<String> =
            sim.animators.iter().zip(&sim.gaps).filter(|(a, _)| a.running).map(|(a, g)| format!("{} {g}", a.name)).collect();
        let line = format!("ground animation: game time {now:.1} s: time between changes: {}", summary.join("; "));
        shared.log.lock().unwrap().detail(&line);
        sim.log.detail(line);
    }
}

/// Each animated square shows its current material (and follows the U
/// view).
#[allow(clippy::type_complexity)]
pub fn ground_anim_draw(
    sim: Option<ResMut<GroundAnimSim>>,
    view: Res<FloorView>,
    mut query: Query<(&mut Visibility, Option<&mut Mesh3d>, Option<&mut MeshMaterial3d<GroundMaterial>>)>,
    mut commands: Commands,
) {
    let Some(mut sim) = sim else { return };
    let sim = &mut *sim;
    let view_changed = sim.view != view.0;
    sim.view = view.0;
    for (&(i, j), sq) in &mut sim.squares {
        let m = sim.materials.get(i, j).unwrap();
        if sq.shown == Some(m) && !view_changed {
            continue;
        }
        sq.shown = Some(m);
        let Ok((mut v, mesh, material)) = query.get_mut(sq.entity) else { continue };
        let look = sim.looks.get(&m).cloned().flatten();
        let (Some((opaque, see_through)), Some(handle)) = (look, sim.meshes.get(&((i, j), m)).cloned()) else {
            *v = Visibility::Hidden;
            continue;
        };
        let wanted = if view.0 == 1 && sq.floor_differs { see_through } else { opaque };
        match (mesh, material) {
            (Some(mut mesh), Some(mut material)) => {
                mesh.0 = handle;
                material.0 = wanted;
            }
            _ => {
                commands.entity(sq.entity).insert((Mesh3d(handle), MeshMaterial3d(wanted)));
            }
        }
        *v = if view.0 == 2 { Visibility::Hidden } else { Visibility::Inherited };
    }
}
