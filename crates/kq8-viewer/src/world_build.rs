//! One way to build a world (M6 6e-1, `docs/DESIGN.md` "6e"): reading a
//! world's files, putting its resources in, and running the start-up
//! systems that spawn it, as one path that the launch uses and a world
//! change (6e-2 on) will use again.
//!
//! - [`read_world`] reads everything a world needs from the game's files
//!   (no Bevy; it can run on another thread later, 6e-4).
//! - [`insert_world`] puts the world's resources into the app.
//! - [`BuildWorld`] is the schedule of start-up systems that spawn the
//!   world's entities; [`build_pending`] runs it.
//! - Every entity spawned with a `Transform` or a `Node` gets
//!   [`WorldEntity`], unless it is [`Persistent`], so taking a world down
//!   (6e-2) removes exactly the world's entities.
//! - [`world_change_step`] (6e-2) takes the world down when a change is
//!   asked for ([`WorldChange::asked`]), waits two frames so Bevy frees
//!   the assets only the old world used, then reads and builds the next
//!   one. While it runs, the game's systems don't ([`playing`]).
//!
//! Ours: the original builds a world from its scripts in the same program
//! too (`world-change.md` rules 7–8), but how our viewer is split into
//! resources and systems is our own.

use kq8_core::kq8r_settings::CameraStyle;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Instant;

use bevy::ecs::schedule::ScheduleLabel;
use bevy::prelude::*;
use kq8_data::GameDir;

use crate::log::Log;
use kq8_core::journey::{connor_summary, Journey};
use crate::{connor_view, gui_view, light_view, load, map_view, object_light, sound_view, talk_view, terrain_view, Shared};

/// The start-up systems that spawn a world (were `Startup` until 6e-1).
#[derive(ScheduleLabel, Debug, Clone, PartialEq, Eq, Hash)]
pub struct BuildWorld;

/// An entity that belongs to the world shown now.
#[derive(Component)]
pub struct WorldEntity;

/// An entity that stays when the world changes (none yet; the loading
/// screen's, 6e-4).
#[derive(Component)]
pub struct Persistent;

/// What the launch options say about building any world.
#[derive(Clone)]
pub struct Options {
    #[cfg(feature = "path-tracing")]
    pub trace_api: Option<&'static str>,
    #[cfg(feature = "path-tracing")]
    pub ray_check: bool,
    #[cfg(feature = "path-tracing")]
    pub direct_sun: bool,
    #[cfg(feature = "path-tracing")]
    pub bounce: bool,
    pub surface_views: bool,
    pub game: PathBuf,
    pub light: light_view::LightMode,
    pub haze: bool,
    pub corners: bool,
    pub camera_style: CameraStyle,
    pub enhanced_1p_camera: bool,
    pub first_person_sensitivity: i32,
    pub sound: bool,
    pub kept_maps: Option<String>,
    /// `--check-pack`: compare the packed animations with their models
    /// (Animation memory 4a's check, a test now).
    pub check_pack: bool,
}

/// Everything read from a world's files.
pub struct WorldRead {
    #[cfg(feature = "path-tracing")]
    traced: Option<kq8_data::lightmap::LightMap>,
    pub name: String,
    lights: kq8_data::lights::Lights,
    haze: kq8_data::haze::Haze,
    ground: load::Ground,
    objects: load::Objects,
    animation: load::GroundAnimAssets,
    caption: Option<talk_view::CaptionStyle>,
    gui: Option<gui_view::Gui>,
    map: Option<map_view::MapSim>,
    /// The sound objects and the music, for the sound system made on the
    /// main thread (the sound card's stream stays on one thread).
    sound: (Vec<kq8_core::sound::Audible>, Option<kq8_core::music::Music>, String),
    /// How long the reading took.
    pub took_ms: u128,
}

/// The world waiting to be put in by [`build_pending`].
#[derive(Resource, Default)]
pub struct PendingWorld(pub Option<(WorldRead, Options)>);

/// A world change asked for: `reload` (6e-2), later `goworld` and the
/// portals.
#[derive(Debug, Clone)]
pub struct Request {
    pub world: String,
    /// Connor's place on arrival: x, y on the ground, heading (as
    /// `--at`); `None`: where the world's own start puts him.
    pub at: Option<[f32; 3]>,
    /// For the logs.
    pub why: String,
    /// Arriving through a portal (6e-4b): its places, movement, script.
    pub portal: Option<Box<crate::portal_view::PortalArrival>>,
}

/// Where a world change is (6e-2).
#[derive(Default)]
enum Step {
    #[default]
    Playing,
    /// Taken down; `frames` more frames to wait before building. The
    /// journey taken from the old world (6e-3), if it had one.
    Down { request: Request, frames: u32, from: String, journey: Option<Box<Journey>> },
    /// The next world is being read on another thread (6e-4a) while the
    /// loading screen is drawn.
    Loading { request: Request, from: String, journey: Option<Box<Journey>>, read: JoinHandle<Result<WorldRead, String>>, meter: Meter },
}

/// The loading meter while a world is read (6e-4a, `world-change.md`
/// rule 24): the percent the scripts' `setLoadProgress` reached, and what
/// was drawn, for the log.
struct Meter {
    percent: Arc<AtomicU32>,
    started: Instant,
    last_frame: Instant,
    frames: u64,
    longest_frame_ms: f32,
    /// (ms since the start, percent) at each change.
    steps: Vec<(u128, u32)>,
}

/// The world shown now and the change under way, if any.
#[derive(Resource, Default)]
pub struct WorldChange {
    /// Set by whoever asks for a change; taken at the end of the frame.
    pub asked: Option<Request>,
    step: Step,
    /// The world built last (its name as asked for).
    pub current: String,
    /// How many worlds were built in this run: systems that keep values
    /// between frames reset them when it changes ([`new_world`]).
    pub generation: u64,
    /// The launch options, for building the next world.
    pub(crate) options: Option<Options>,
    /// Kept worlds, first stage (6e-8): by lower-case world name.
    kept: std::collections::BTreeMap<String, KeptWorld>,
    /// Combat level chosen on the Main Menu's difficulty popup when starting a
    /// New game (`main-menu.md` rules 10, 24; `world-change.md` rules 10, 21).
    pub new_game_combat_level: Option<i64>,
    /// Snapshot waiting to be restored by [`WorldChange::restore_save`] (M4 4g-4).
    pub pending_restore: Option<RestoreSave>,
    /// Target-world pose, camera, time, and events applied right after `build_pending` (M4 4h-2).
    pub pending_restore_apply: Option<RestoreApply>,
    /// Combat level (`1|2|3`) from a restored save when no `Journey` is attached.
    pub restore_combat_level: Option<i64>,
    /// True while a saved game restore is in progress (`Step::Down` -> `Step::Loading`).
    pub restoring: bool,
    /// When set for an audit scenario reload, skip auto-inserting `BeginNow`.
    pub audit_skip_begin: bool,
    /// When set for an audit scenario reload, apply `request.at` even though `new_game_combat_level` is set.
    pub audit_keep_at: bool,
    /// Item type to give Connor in hand when an audit scenario reloads.
    pub audit_item: Option<String>,
}

/// Cross-world & per-world state prepared from a `save<N>.vol` archive (`submenus.md` rule 11, M4 4g-4, 4h-2).
pub struct RestoreSave {
    pub journey: Option<Box<Journey>>,
    pub kept: std::collections::BTreeMap<String, KeptWorld>,
    pub combat_level: Option<i64>,
    pub connor_pos: Option<([f32; 3], f32)>,
    pub connor_anim: Option<(String, f32)>,
    pub camera: Option<kq8_core::save_game::SavedCameraState>,
    pub rope: Option<kq8_core::rope::Rope>,
    pub rope_climb: Option<kq8_core::rope::Climb>,
    pub active_talk: Vec<kq8_core::talk::SavedTalkQueue>,
    pub tile3: Option<kq8_core::save_game::SavedTile3>,
}

/// Target-world state applied immediately after `build_pending` on save restore (`M4 4h-2`).
pub struct RestoreApply {
    pub connor_pos: Option<([f32; 3], f32)>,
    pub connor_anim: Option<(String, f32)>,
    pub camera: Option<kq8_core::save_game::SavedCameraState>,
    pub rope: Option<kq8_core::rope::Rope>,
    pub rope_climb: Option<kq8_core::rope::Climb>,
    pub active_talk: Vec<kq8_core::talk::SavedTalkQueue>,
    pub tile3: Option<kq8_core::save_game::SavedTile3>,
    pub current_time: Option<f64>,
    pub pending_events: Vec<String>,
}

/// What is kept of a world Connor left (6e-8, `world-change.md` rules
/// 12-13; the map goes with the journey's other maps, rule 16).
#[derive(Debug, Clone, Default)]
pub struct KeptWorld {
    /// Variables named after the world or `KQWorld` (rule 13).
    pub vars: Vec<(String, String)>,
    /// Objects that left it (rule 12), lower case.
    pub gone: std::collections::BTreeSet<String>,
    /// Files a script's `loadKQ` brought in while playing, still there
    /// (rules 12, 14.5), lower case, in order.
    pub came_in: Vec<String>,
    /// Animated and scripted objects whose state changed (DESIGN K-2).
    pub states: Vec<kq8_core::world::KeptState>,
    /// Doors whose state/pose/collision changed (`KQDoor`, `savefile.md` rule 25).
    pub doors: Vec<kq8_core::world::KeptDoorState>,
    /// Chests whose state/pose/hidden changed (`KQChest`, `savefile.md` rule 26).
    pub chests: Vec<kq8_core::world::KeptChestState>,
    /// Loose world items (`WorldInventory.kq`, `savefile.md` rule 16).
    pub world_items: Option<Vec<kq8_core::item::ItemObject>>,
    /// World music tune stack (`Music.kq`, `savefile.md` rule 12).
    pub music_stack: Option<Vec<String>>,
    /// Saved simulation clock in seconds (`setCurrentTime`, `savefile.md` rule 39).
    pub current_time: Option<f64>,
    /// Pending `worldState.kq` timed events (`savefile.md` rule 11).
    pub pending_events: Vec<String>,
    /// If `Some`, persistent object names listed in an imported `newWorld.cs` (`savefile.md` rule 39).
    pub present_objects: Option<std::collections::BTreeSet<String>>,
    /// River controls whose `rustedOne` switch is set (U-10).
    pub rusted_rivers: Vec<String>,
    /// Per-interior `useAlternateLightmap` flags (`object-lighting.md` rule 12).
    pub alt_lightmaps: std::collections::BTreeMap<String, bool>,
    /// Corpses left in this world (`fighting.md` rule 32).
    pub corpses: Vec<kq8_core::fight::Corpse>,
    /// Barren `KQLavaTile` runtime states (`tile-puzzle.md` rule 42).
    pub lava_tiles: Vec<kq8_core::save_game::SavedLavaTile>,
    /// IceWorld `KQDragonHead` runtime states (`fighting.md` 7c).
    pub dragon_heads: Vec<kq8_core::save_game::SavedDragonHead>,
    pub dragon_cauterize_spoken: bool,
    pub dragon_regrow_spoken: bool,
    /// Saved `KQTrap::trappedObject` visitor lists (`traps.md` rule 8c, Q213).
    pub trap_visitors: Vec<(String, Vec<String>)>,
    /// Saved `KQTrap::colliderMask` overrides (`savefile.md` rule 30).
    pub trap_masks: Vec<(String, u32)>,
    /// Runtime `KQObject::collisionType` overrides on characters and static clickables.
    pub collision_overrides: std::collections::BTreeMap<String, u32>,
    /// Runtime `KQMonster::setHome` overrides.
    pub custom_homes: std::collections::BTreeMap<String, [f32; 3]>,
    /// Runtime `KQObject::setHidden` overrides on placed objects (incl. plain static).
    pub plain_hidden: std::collections::BTreeMap<String, bool>,
    /// Moved placements of pushed non-animated boxes (e.g. Dead City `girlbx.02`).
    pub pushed_places: std::collections::BTreeMap<String, kq8_core::collide::Placement>,
    /// Runtime `KQObject::setAccepts` overrides.
    pub accepts_overrides: std::collections::BTreeMap<String, kq8_core::item::Accepts>,
    /// Changed HP of live non-`KQDragonHead` characters and `world.stats` objects.
    pub saved_health: std::collections::BTreeMap<String, i64>,
    /// Runtime `KQObject::changeBmp` texture swaps.
    pub bmp_swaps: std::collections::BTreeMap<String, Vec<(String, String)>>,
    /// Runtime `KQObject::dither` overrides (including `0`).
    pub dither_overrides: std::collections::BTreeMap<String, u8>,
    /// Runtime `makeTranslucent` overrides on live `AnimObject`s and Connor.
    pub translucency_overrides: std::collections::BTreeMap<String, f32>,
    /// Runtime `setUseGravity` / `setMonUseGravity` overrides on characters.
    pub gravity_overrides: std::collections::BTreeMap<String, bool>,
    /// Runtime `setCanTurn` (`no_turn`) overrides on characters.
    pub no_turn_overrides: std::collections::BTreeMap<String, bool>,
    /// Lower-case names of characters whose `AlarmMsg`…`AlarmEnd` line was already spoken.
    pub alarm_spoken: std::collections::BTreeSet<String>,
    /// Lower-case names of characters with `mustFlee` set (`fighting.md` rules 22.5, 37).
    pub must_flee: std::collections::BTreeSet<String>,
    /// Runtime `KQSwampTile` states (`(name, revealed, last_touch)`).
    pub swamp_tiles: Vec<(String, bool, Option<f64>)>,
    /// Runtime `setHaze` distance if changed from the world's initial haze distance.
    pub saved_haze: Option<f32>,
    /// `getEndLoop` listeners (lower-case source -> target).
    pub end_loop_listeners: std::collections::BTreeMap<String, String>,
    /// `KQMonster::stateChangeNotify` listeners (lower-case issuer -> recipients).
    pub notify_listeners: std::collections::BTreeMap<String, Vec<String>>,
    /// Runtime `makeActive <name> 0|1` overrides.
    pub make_active_overrides: std::collections::BTreeMap<String, bool>,
    /// Runtime `KQObject::setGroupsActive3D <name> <flags>` overrides.
    pub groups_near_overrides: std::collections::BTreeMap<String, u32>,
    /// Runtime `KQObject::setGroupsActive3DFar <name> <flags>` overrides.
    pub groups_far_overrides: std::collections::BTreeMap<String, u32>,
}

impl WorldChange {
    /// The game folder, once the launch options are kept.
    pub fn game(&self) -> Option<&PathBuf> {
        self.options.as_ref().map(|o| &o.game)
    }

    /// True when a world is loaded and in the `Playing` step.
    pub fn is_playing(&self) -> bool {
        matches!(self.step, Step::Playing) && !self.current.is_empty()
    }

    /// Starts a fresh New game in Daventry from the Main Menu (`main-menu.md`
    /// rules 10, 24; `world-change.md` rules 10, 21): clears every kept world,
    /// records the chosen combat level (`1`/`2`/`3`), and asks for `Daventry`.
    pub fn start_new_game(&mut self, combat_level: i64) {
        self.kept.clear();
        self.pending_restore = None;
        self.pending_restore_apply = None;
        self.new_game_combat_level = Some(combat_level);
        self.asked = Some(Request {
            world: "Daventry".into(),
            at: None,
            why: format!("New game from main menu (combat level {combat_level})"),
            portal: None,
        });
    }

    /// Starts a clean world load for an automated cutscene-audit scenario
    /// (`docs/CUTSCENE-AUDIT.md`): drops any kept world/journey state,
    /// optionally suppresses `world.cs <World> Begin`, preserves `at`, and
    /// optionally gives Connor `item` in hand.
    pub fn start_audit_world(
        &mut self,
        world: String,
        at: Option<[f32; 3]>,
        skip_begin: bool,
        item: Option<String>,
        why: String,
    ) {
        self.kept.clear();
        self.pending_restore = None;
        self.pending_restore_apply = None;
        self.restore_combat_level = None;
        self.restoring = false;
        self.new_game_combat_level = Some(2);
        self.audit_skip_begin = skip_begin;
        self.audit_keep_at = at.is_some();
        self.audit_item = item;
        self.asked = Some(Request {
            world,
            at,
            why,
            portal: None,
        });
    }

    /// Kept worlds held by `WorldChange` (for building full save snapshots in M4 4g-4).
    pub fn kept_worlds(&self) -> &std::collections::BTreeMap<String, KeptWorld> {
        &self.kept
    }

    /// Loads a saved game into `world` via the loading screen (`submenus.md` rule 11, M4 4g-4).
    pub fn restore_save(
        &mut self,
        world: String,
        at: Option<[f32; 3]>,
        restore: RestoreSave,
        why: String,
    ) {
        self.kept = restore.kept.clone();
        self.new_game_combat_level = None;
        self.restore_combat_level = restore.combat_level;
        self.restoring = true;
        let target_kept = restore.kept.get(&world.to_ascii_lowercase());
        self.pending_restore_apply = Some(RestoreApply {
            connor_pos: restore.connor_pos,
            connor_anim: restore.connor_anim.clone(),
            camera: restore.camera.clone(),
            rope: restore.rope.clone(),
            rope_climb: restore.rope_climb.clone(),
            active_talk: restore.active_talk.clone(),
            tile3: restore.tile3.clone(),
            current_time: target_kept.and_then(|k| k.current_time),
            pending_events: target_kept
                .map(|k| k.pending_events.clone())
                .unwrap_or_default(),
        });
        self.pending_restore = Some(restore);
        self.asked = Some(Request {
            world,
            at,
            why,
            portal: None,
        });
    }
}

/// The run condition of the game's systems: a world is in (6e-2), the
/// Main Menu is not open (`main-menu.md` rule 7), no full-motion movie
/// is playing (`submenus.md` rule 27), and the debug menu is not open.
pub fn playing(
    change: Res<WorldChange>,
    sim: Option<Res<crate::door_view::DoorSim>>,
    menu: Option<Res<crate::menu_view::MenuView>>,
    movie: Option<Res<crate::movie_view::MoviePlayer>>,
    debug_menu: Option<Res<crate::debug_menu::DebugMenu>>,
) -> bool {
    matches!(change.step, Step::Playing)
        && !change.current.is_empty()
        && !menu.is_some_and(|m| m.state.open || m.is_capturing_thumbnail())
        && !movie.is_some_and(|m| m.is_playing())
        && !sim.is_some_and(|s| !s.active.world.movie_requests.is_empty())
        && !debug_menu.is_some_and(|d| d.open)
}

/// The run condition of the game's updates and of the drawing that
/// follows them (M6 6e-6): a world is in, the Main Menu is not open
/// (`main-menu.md` rule 7), no full-motion movie is playing (`submenus.md`
/// rule 27), the debug menu is not open, and the Portal state's question
/// or Help popup is not open (`world-change.md` rule 26: the game pauses;
/// the panels and the sounds go on).
pub fn running(
    change: Res<WorldChange>,
    sim: Option<Res<crate::door_view::DoorSim>>,
    menu: Option<Res<crate::menu_view::MenuView>>,
    movie: Option<Res<crate::movie_view::MoviePlayer>>,
    debug_menu: Option<Res<crate::debug_menu::DebugMenu>>,
) -> bool {
    matches!(change.step, Step::Playing)
        && !change.current.is_empty()
        && !menu.is_some_and(|m| m.state.open || m.is_capturing_thumbnail())
        && !movie.is_some_and(|m| m.is_playing())
        && !debug_menu.is_some_and(|d| d.open)
        && !sim.is_some_and(|s| {
            s.active.world.portal_asking()
                || s.active.world.help_open()
                || !s.active.world.movie_requests.is_empty()
        })
}

/// For systems that keep values from frame to frame (`Local`): true the
/// first time it is asked after each new world, so they start again
/// (6e-2). `seen` is the system's own `Local<u64>`.
pub fn new_world(change: &WorldChange, seen: &mut u64) -> bool {
    let fresh = *seen != change.generation;
    *seen = change.generation;
    fresh
}

/// Frames to wait between taking a world down and building the next, so
/// the assets only the old world used are freed first (Bevy frees an
/// asset in a later frame, once nothing holds it). A world takes about
/// 3.4 GB (6e-1), so the two must not be in memory together.
const FREE_FRAMES: u32 = 2;

/// Reads world `name` (as `main` did before 6e-1).
/// `arrival`: a world change (6e-3), see `load::load_objects`.
/// `progress`: the loading meter's percent (6e-4a).
pub fn read_world(game: &GameDir, name: &str, opts: &Options, arrival: Option<load::Arrival>, progress: Option<Arc<AtomicU32>>, log: &mut Log) -> Result<WorldRead, String> {
    let started = Instant::now();
    crate::timeline::mark(log, &format!("reading {name} starts"));
    let arrival_maps = arrival.as_ref().map(|a| a.kept_maps.clone());
    let world = load::World::open(game, name)?;
    log.summary(format!("world: {}", world.name));
    // M1 step 5b: the lights for models; step 6: the haze.
    let mut parts = Vec::new();
    let mut part = |what: &str, since: &mut Instant| {
        parts.push(format!("{what} {} ms", since.elapsed().as_millis()));
        *since = Instant::now();
    };
    let mut since = Instant::now();
    let lights = load::load_object_lights(game, &world, log);
    let mut ground = load::load_ground(game, &world, log)?;
    let haze = load::load_haze(game, &world, Some(&ground.terrain.settings), log);
    part("ground", &mut since);
    let mut objects = load::load_objects(game, &world, &ground.terrain, log, arrival, progress);
    part("objects", &mut since);
    let animators = std::mem::take(&mut objects.animators);
    let mut animation = load::prepare_ground_animation(game, &world, &mut ground, animators, log);
    // kettle.cs swaps the ten swamp cycles over several cues. A reload or
    // return rebuilds the terrain from scratch without replaying those cues.
    if world.name.eq_ignore_ascii_case("Swamp") && objects.vars.get("Swamp::Tower::poisonOff") == Some("1") {
        let mut cycles = 0;
        let mut cleared = 0;
        for a in &mut animation.animators {
            if !a.name.to_ascii_lowercase().starts_with("animatedswamp") || a.cycle2.is_empty() {
                continue;
            }
            a.switch(None);
            cycles += 1;
            // Set both grids before the first liquid check, even if the next
            // animation frame is not due yet.
            let material = a.cycle[0];
            for &(i, j) in &a.squares {
                animation.materials.set(i, j, material);
                if let Some((old, new)) = ground.terrain.set_square_material(i, j, material) {
                    if old & kq8_data::envinfo::SWAMP != 0 && new & kq8_data::envinfo::SWAMP == 0 {
                        cleared += 1;
                    }
                }
            }
        }
        log.summary(format!("Swamp poisonOff restored: {cycles} clean water cycles, {cleared} squares cleared before movement"));
    }
    part("ground animation", &mut since);
    // The world whose texts and sounds this one uses (`GAME/Kq/<World>.kq`
    // `parentWorld`; mask.cs: `VolumeText`, `VolumeSound` = the parent's;
    // world-change.md rule 7.5): Castle Daventry uses Daventry's.
    let parent = parent_world(game, name);
    if !parent.eq_ignore_ascii_case(name) {
        log.summary(format!("world {name}: texts, voices and sounds from its parent world {parent} (parentWorld; world-change.md rule 7.5)"));
    }
    // Remarks and speech (M4 4a-2).
    objects.talk = Some(talk_view::load_talk(game, &parent, log));
    // The caption as the original's (M4 4b-3).
    let caption = talk_view::load_caption(game, &world, log);
    // The panels (M4 4c-2).
    let gui = gui_view::load_gui(game, &world, log).map(|mut gui| {
        gui.corners = opts.corners;
        gui
    });
    // The magic map (M6 6d-2).
    let map = Some(map_view::load_map(game, name, objects.map.take(), opts.kept_maps.as_deref(), arrival_maps.as_ref(), log));
    let audibles = std::mem::take(&mut objects.audibles);
    let music = objects.music.take();
    let sound = (audibles, music, parent);
    part("speech, panels, map", &mut since);
    log.summary(format!("world read: {name}: {}", parts.join(", ")));
    log.summary(part_stats_line(&objects));
    let (line, pack) = pack_world(&objects, opts.check_pack);
    log.summary(line);
    objects.pack = Some(pack);
    crate::timeline::mark(log, &format!("reading {name} done (its animations packed)"));
    Ok(WorldRead {
        #[cfg(feature = "path-tracing")]
        traced: opts.trace_api.and_then(|api| crate::path_tracing::bake(name, api, &ground, &objects, &lights, log)),
        name: name.to_string(), lights, haze, ground, objects, animation, caption, gui, map, sound, took_ms: started.elapsed().as_millis() })
}

/// The parts count (2026-10-22): how the world's animations are made of
/// parts, for choosing to draw them as moving parts.
fn part_stats_line(objects: &load::Objects) -> String {
    let mut s = kq8_data::shape::PartStats::default();
    let connor = objects.connor.as_ref().map(|(_, c)| c.animations.as_slice()).unwrap_or(&[]);
    for a in objects.object_animations.iter().chain(&objects.door_animations).chain(connor) {
        s.add(&a.part_stats);
    }
    let percent = |a: usize, b: usize| if b == 0 { 0.0 } else { 100.0 * a as f64 / b as f64 };
    format!(
        "parts count: {} animations, {} frames, {} part-frames; triangles stored now {}, as moving parts {} ({:.1} %); distinct part shapes {}; parts {}, changing form {} ({:.1} %), of which switching mesh {}, changing texture {}; part steps {}, jumping {} ({:.1} %); animations whose part count varies {}; matrices: even {}, uneven size {}, slanted {}",
        s.animations,
        s.frames,
        s.node_frames,
        s.triangles_now,
        s.triangles_parts,
        percent(s.triangles_parts, s.triangles_now),
        s.distinct_shapes,
        s.parts,
        s.parts_changing_form,
        percent(s.parts_changing_form, s.parts),
        s.parts_changing_piece,
        s.parts_changing_texture,
        s.part_steps,
        s.part_steps_jumping,
        percent(s.part_steps_jumping, s.part_steps),
        s.animations_part_count_varies,
        s.matrices_even,
        s.matrices_uneven,
        s.matrices_slanted
    )
}

/// "Animation memory" step 4a: the world's animations packed for the
/// graphics card and checked against today's triangles (not drawn yet).
fn pack_world(objects: &load::Objects, check_it: bool) -> (String, crate::anim_gpu::WorldPack) {
    use kq8_data::anim_pack::{Check, Pack, Part};
    let started = Instant::now();
    let connor = objects.connor.as_ref().map(|(_, c)| c.animations.as_slice()).unwrap_or(&[]);
    let all = [&objects.object_animations[..], &objects.door_animations[..], connor];
    let mut lists: [Vec<Option<Vec<Vec<Part>>>>; 3] = all.map(|a| vec![None; a.len()]);
    // The animations from the same model file stay together (their points
    // are shared), in the order they come.
    // (list, index in it, the animation).
    type Group<'a> = Vec<(usize, usize, &'a load::Animation)>;
    let mut groups: Vec<Group> = Vec::new();
    let mut group_of: std::collections::HashMap<usize, usize> = Default::default();
    for (list, anims) in all.into_iter().enumerate() {
        for (k, a) in anims.iter().enumerate() {
            let Some(source) = &a.source else { continue };
            let g = *group_of.entry(Arc::as_ptr(&source.shape) as usize).or_insert_with(|| {
                groups.push(Vec::new());
                groups.len() - 1
            });
            groups[g].push((list, k, a));
        }
    }
    // One share per processor core, about the same number of frames each
    // (the user asked for faster loading, 2026-10-23); joined in order.
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()).max(1);
    let total: usize = groups.iter().flatten().map(|(_, _, a)| a.frame_count).sum();
    let mut shares: Vec<Vec<&Group>> = vec![Vec::new()];
    let mut filled = 0;
    for g in &groups {
        if filled * cores > total * shares.len() && shares.len() < cores {
            shares.push(Vec::new());
        }
        filled += g.iter().map(|(_, _, a)| a.frame_count).sum::<usize>();
        shares.last_mut().expect("one share at least").push(g);
    }
    type Packed = (Pack, Vec<(usize, usize, Vec<Vec<Part>>)>, Check);
    let done: Vec<Packed> = std::thread::scope(|scope| {
        let workers: Vec<_> = shares
            .iter()
            .map(|share| {
                scope.spawn(move || {
                    let mut pack = Pack::default();
                    let mut check = Check::default();
                    let mut out = Vec::new();
                    for &(list, k, a) in share.iter().copied().flatten() {
                        let source = a.source.as_ref().expect("grouped by their model");
                        let flat = |m: i32| a.looks.iter().any(|(i, _, s)| *i == m && s.lighting == kq8_data::Lighting::Flat);
                        let id = Arc::as_ptr(&source.shape) as usize;
                        let (packed, c) = pack.add(&source.shape, id, source.first, a.frame_count, &flat, check_it);
                        check.add(&c);
                        out.push((list, k, packed));
                    }
                    (pack, out, check)
                })
            })
            .collect();
        workers.into_iter().map(|w| w.join().expect("a packing thread failed")).collect()
    });
    let mut pack = Pack::default();
    let mut check = Check::default();
    let (mut animations, mut frames, mut parts) = (0, 0, 0);
    for (share, out, c) in done {
        let (topology_add, node_frame_add) = pack.merge(share);
        check.add(&c);
        for (list, k, mut packed) in out {
            for part in packed.iter_mut().flatten() {
                part.topology += topology_add;
                part.node_frame += node_frame_add;
            }
            animations += 1;
            frames += packed.len();
            parts += packed.iter().map(Vec::len).sum::<usize>();
            lists[list][k] = Some(packed);
        }
    }
    // Smooth joins (J-1): how many of Connor's changes of movement could be
    // drawn mixed, within each of his sets (his own, `walk`; a weapon's,
    // `consword.anm/walk`): changes between sets don't happen.
    let mut sets: std::collections::BTreeMap<&str, Vec<usize>> = Default::default();
    for m in objects.connor.as_ref().map(|(_, c)| c.movements.as_slice()).unwrap_or(&[]) {
        let set = sets.entry(m.name.rsplit_once('/').map_or("", |(set, _)| set)).or_default();
        if !set.contains(&m.animation) {
            set.push(m.animation);
        }
    }
    let share = |set: &[usize]| pack.join_share(&set.iter().filter_map(|&k| lists[2].get(k).and_then(Option::as_ref)).collect::<Vec<_>>());
    let own = share(sets.get("").map_or(&[][..], Vec::as_slice));
    let (mut join_parts, mut joins) = ([0; 2], [0; 2]);
    for set in sets.values() {
        let (p, j) = share(set);
        join_parts = [join_parts[0] + p[0], join_parts[1] + p[1]];
        joins = [joins[0] + j[0], joins[1] + j[1]];
    }
    let [points, normals, node_frames, topologies] = pack.sizes();
    let mb = |b: usize| b as f64 / (1 << 20) as f64;
    let line = format!(
        "animation pack (step 4a; {} threads): {animations} animations, {frames} frames, {parts} parts; points {:.1} MB, normals {:.1} MB, node-frames {:.1} MB ({}; {} with the same part in the next frame, {:.1} %: smooth animation can draw them part-way, S-2; Connor's changes of movement within a set: his own {} of {} with every part ({} of {} parts with a partner), all {} sets {} of {} ({} of {} parts), J-1), topologies {:.1} MB ({}); in all {:.1} MB; {}; {} ms",
        shares.len(),
        mb(points),
        mb(normals),
        mb(node_frames),
        pack.node_frames.len(),
        pack.matched.0,
        100.0 * pack.matched.0 as f64 / pack.matched.1.max(1) as f64,
        own.1[0],
        own.1[1],
        own.0[0],
        own.0[1],
        sets.len(),
        joins[0],
        joins[1],
        join_parts[0],
        join_parts[1],
        mb(topologies),
        pack.topologies.len(),
        mb(points + normals + node_frames + topologies),
        if check_it {
            format!(
                "check over {} corners, largest differences: position {:.4}, normal {:.6}, texture place {:.6}, part ball {:.4}",
                check.corners, check.position, check.normal, check.uv, check.ball
            )
        } else {
            "not checked (--check-pack checks)".to_string()
        },
        started.elapsed().as_millis()
    );
    let [objects, doors, connor] = lists;
    (line, crate::anim_gpu::WorldPack { pack, objects, doors, connor, check: check_it })
}

/// The world whose texts and sounds `world` uses: `parentWorld` in
/// `GAME/Kq/<world>.kq`, else itself (CastleD -> Daventry, Snowexit ->
/// IceWorld, temple2-4 -> temple1).
pub fn parent_world(game: &GameDir, world: &str) -> String {
    let parent = game
        .find(&format!("GAME/Kq/{world}.kq"))
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| kq8_data::kq_text::parse(&b).first().and_then(|s| s.get("parentWorld").map(|v| v.trim().to_string())))
        .filter(|v| !v.is_empty());
    match parent {
        // Our world name in its spelling (`Temple1` -> `temple1`).
        Some(p) => kq8_data::game_dir::WORLDS.iter().find(|w| w.eq_ignore_ascii_case(&p)).map_or(p, |w| w.to_string()),
        None => world.to_string(),
    }
}

/// The model lights and haze for `ObjectLight`, which the app needs
/// before its plugins are added (`object_light::add`).
pub fn object_light(read: &WorldRead, opts: &Options) -> object_light::ObjectLight {
    let mut light = object_light::ObjectLight::new(read.lights.clone(), opts.light, read.haze, opts.haze);
    if opts.surface_views && read.name.eq_ignore_ascii_case("Daventry") {
        light.surface_view = Some(1);
    }
    light
}

/// Remembers the launch options for later worlds (main, at launch).
pub fn remember_options(world: &mut World, opts: &Options) {
    world.resource_mut::<WorldChange>().options = Some(opts.clone());
}

/// Puts a read world's resources in. `ObjectLight` is put in by the
/// caller (see [`object_light`]).
pub fn insert_world(world: &mut World, read: WorldRead, opts: &Options) {
    #[cfg(feature = "path-tracing")]
    let traced = read.traced;
    #[cfg(feature = "path-tracing")]
    if opts.ray_check {
        crate::path_tracing::check_display(world, &read.name, &read.ground, &read.objects, opts.direct_sun, opts.bounce);
    }
    if opts.surface_views {
        let mode = if read.name.eq_ignore_ascii_case("Daventry") { "albedo" } else { "original" };
        world.resource::<crate::Shared>().log.lock().unwrap().summary(format!(
            "PT: {} surface={mode} bake=off", read.name
        ));
    }
    let WorldRead { ground, mut objects, animation, caption, gui, map, sound: (audibles, music, parent), .. } = read;
    if let Some(style) = caption {
        world.insert_resource(style);
    }
    if let Some(gui) = gui {
        world.insert_resource(gui);
    }
    if let Some(map) = map {
        world.insert_resource(map);
    }
    world.insert_resource(connor_view::FootSounds(std::mem::take(&mut objects.footsounds)));
    // The sound system starts again with each world (world-change.md
    // rule 7.4: every playing sound stops). Mute SFX and speech during world
    // load / save restore until after the first rendered frame (`interface.md`
    // rule 26a, Q209 a).
    if let Some(mut sound) = GameDir::open(&opts.game).ok().and_then(|g| sound_view::SoundSim::new(&g, &parent, opts.sound, audibles, music)) {
        sound.mute_for_world_load();
        world.insert_resource(sound);
    }
    world.insert_resource(light_view::GroundLight::new(ground.light.clone(), ground.other_light.clone(), opts.light, ground.dynamic));
    #[cfg(feature = "path-tracing")]
    if let Some(map) = traced {
        world.resource_mut::<light_view::GroundLight>().install_trace(map);
    }
    world.insert_resource(terrain_view::LoadedGround(Some(ground)));
    world.insert_resource(crate::ground_anim_view::LoadedGroundAnim(Some(animation)));
    world.insert_resource(terrain_view::FloorView(0));
    world.insert_resource(terrain_view::LoadedObjects(Some(objects)));
    world.insert_resource(terrain_view::Fly::new());
    world.insert_resource(crate::door_view::LoadQueue::default());
    world.init_resource::<crate::door_view::Deleted>();
    world.init_resource::<crate::door_view::CharacterColliders>();
    world.init_resource::<talk_view::Speech>();
    world.init_resource::<gui_view::GuiCover>();
    world.init_resource::<gui_view::MapDrag>();
    world.init_resource::<gui_view::ScreenFrame>();
    world.init_resource::<gui_view::BarActions>();
    world.init_resource::<gui_view::CaptionPlace>();
    world.init_resource::<object_light::HazeCheck>();
    world.insert_resource(crate::game_camera::CameraChoice { game: false });
    // Empty at the start; `draw_distance::add` and `object_light::add` put
    // them in at launch, a world change takes them out (6e-2).
    world.init_resource::<crate::draw_distance::ActivePoint>();
    world.init_resource::<crate::draw_distance::ActivityLog>();
    world.init_resource::<crate::draw_distance::ObjectActivity>();
    world.init_resource::<crate::draw_distance::CharactersInRange>();
    world.init_resource::<crate::draw_distance::CharactersSolid>();
    world.init_resource::<crate::draw_distance::ActiveRules>();
    world.init_resource::<crate::draw_distance::ColliderSwitches>();
    world.init_resource::<crate::draw_distance::SwitchedOut>();
    world.init_resource::<crate::scene_lights::LightsGroup>();
    world.init_resource::<crate::scene_lights::GroundLights>();
    world.init_resource::<crate::shadow_view::FrameSources>();
}

/// Startup (and later on request): puts the pending world in and spawns
/// it, then logs what it holds.
pub fn build_pending(world: &mut World) {
    let Some((read, opts)) = world.resource_mut::<PendingWorld>().0.take() else { return };
    let started = Instant::now();
    let (name, read_ms) = (read.name.clone(), read.took_ms);
    insert_world(world, read, &opts);
    world.run_schedule(BuildWorld);
    if let Some(mut cam) = world.get_resource_mut::<crate::game_camera::GameCam>() {
        cam.set_camera_style(opts.camera_style);
        cam.set_enhanced_1p(opts.enhanced_1p_camera);
        cam.set_first_person_sensitivity(opts.first_person_sensitivity);
    }
    {
        let mut change = world.resource_mut::<WorldChange>();
        change.current = name.clone();
        change.generation += 1;
    }
    let counts = Counts::of(world);
    let log = world.resource::<Shared>().log.clone();
    let mut log = log.lock().unwrap();
    log.summary(format!("world built: {name}: read {read_ms} ms, spawned in {} ms; {}; {}", started.elapsed().as_millis(), counts.line(), crate::memory::line()));
    crate::timeline::mark(&mut log, &format!("{name} is put in the scene (entities made)"));
    log.summary(crate::memory::allocator_line());
    drop(log);
    let parts = breakdown(world);
    if let Ok(mut wl) = Log::create("world") {
        wl.detail(format!("memory by kind in {name}: {parts}"));
    }
}

/// Where the meshes and textures go, for the log (the user's question,
/// 2026-10-22: why 2.6 GB for Daventry). Each mesh is counted once, under
/// the first kind of entity found using it: the ground, buildings, still
/// objects (a part with its own ball), animation frames (a part whose
/// parent frame has the ball; every frame of every movement is an
/// entity, one per object shown at a time), anything else
/// (Connor, items, effects, shadows), and meshes no entity uses (the
/// templates' frames). Sizes are the data kept in normal memory (vertex
/// and index bytes, texture bytes); the graphics card holds its own copy.
fn breakdown(world: &mut World) -> String {
    use crate::shadow_view::ModelBall;
    use std::collections::{HashMap, HashSet};
    const KINDS: [&str; 6] = ["ground", "buildings", "still objects", "animation frames", "other", "no entity"];
    let balls: HashSet<Entity> = world.query_filtered::<Entity, With<ModelBall>>().iter(world).collect();
    let mut kind_of: HashMap<AssetId<Mesh>, usize> = HashMap::new();
    let mut entities = [0usize; 6];
    let mut q = world.query::<(
        Entity,
        &Mesh3d,
        Option<&ChildOf>,
        Has<MeshMaterial3d<crate::ground_haze::GroundMaterial>>,
        Has<MeshMaterial3d<crate::building_light::BuildingMaterial>>,
    )>();
    for (e, mesh, parent, ground, building) in q.iter(world) {
        let parent = parent.map(|p| p.parent());
        let kind = if ground {
            0
        } else if building {
            1
        } else if balls.contains(&e) {
            2
        } else if parent.is_some_and(|p| balls.contains(&p)) {
            3
        } else {
            4
        };
        entities[kind] += 1;
        kind_of.entry(mesh.id()).or_insert(kind);
    }
    let mut meshes = [0usize; 6];
    let mut bytes = [0usize; 6];
    let mut not_known = 0;
    for (id, mesh) in world.resource::<Assets<Mesh>>().iter() {
        let kind = kind_of.get(&id).copied().unwrap_or(5);
        meshes[kind] += 1;
        if !mesh.asset_usage.contains(bevy::asset::RenderAssetUsages::MAIN_WORLD) {
            not_known += 1;
            continue;
        }
        let index_bytes = mesh.indices().map_or(0, |i| match i {
            bevy::mesh::Indices::U16(v) => v.len() * 2,
            bevy::mesh::Indices::U32(v) => v.len() * 4,
        });
        bytes[kind] += mesh.get_vertex_buffer_size() + index_bytes;
    }
    let images = world.resource::<Assets<Image>>();
    let image_bytes: usize = images.iter().map(|(_, i)| i.data.as_ref().map_or(0, Vec::len)).sum();
    let mb = |b: usize| b as f64 / (1 << 20) as f64;
    let line: Vec<String> = KINDS
        .iter()
        .enumerate()
        .map(|(k, name)| format!("{name}: {} meshes {:.0} MB, {} entities", meshes[k], mb(bytes[k]), entities[k]))
        .collect();
    format!(
        "{}; meshes in all {:.0} MB ({not_known} only on the graphics card, size not known); textures {} {:.0} MB",
        line.join("; "),
        mb(bytes.iter().sum()),
        images.len(),
        mb(image_bytes)
    )
}

/// The end of every frame (6e-2): a change asked for takes the world
/// down; [`FREE_FRAMES`] frames later the next world is read and built.
pub fn world_change_step(world: &mut World) {
    let step = std::mem::take(&mut world.resource_mut::<WorldChange>().step);
    let log = world.resource::<Shared>().log.clone();
    match step {
        Step::Playing => {
            let movie_busy = world
                .get_resource::<crate::movie_view::MoviePlayer>()
                .is_some_and(|m| m.is_playing())
                || world
                    .get_resource::<crate::door_view::DoorSim>()
                    .is_some_and(|s| !s.active.world.movie_requests.is_empty());
            if movie_busy {
                world.resource_mut::<WorldChange>().step = Step::Playing;
                return;
            }
            let Some(request) = world.resource_mut::<WorldChange>().asked.take() else { return };
            let from = world.resource::<WorldChange>().current.clone();
            let pending_restore = world.resource_mut::<WorldChange>().pending_restore.take();
            if let Some(restore) = pending_restore {
                if request.at.is_none() {
                    if let Some(mut start_at) = world.get_resource_mut::<connor_view::StartAt>() {
                        start_at.0 = None;
                    }
                }
                if !from.is_empty() {
                    let before = Counts::of(world);
                    let (_, removed) = take_down(world);
                    let marker = format!("== load game: {from} -> {} ({}) ==", request.world, request.why);
                    Log::mark_all(&marker, &["viewer", "console"]);
                    let mut log_guard = log.lock().unwrap();
                    log_guard.summary(&marker);
                    log_guard.summary(format!(
                        "world change: {from} taken down for save restore: {} entities despawned, {removed} per-world resources removed",
                        before.world_entities
                    ));
                } else {
                    let marker = format!("== load game: {} ({}) ==", request.world, request.why);
                    Log::mark_all(&marker, &["viewer", "console"]);
                    log.lock().unwrap().summary(&marker);
                }
                if let Ok(mut wl) = Log::create("world") {
                    if let Some(j) = restore.journey.as_deref() {
                        for line in j.describe() {
                            wl.detail(line);
                        }
                    } else {
                        wl.detail("original save loaded (WorldVar.cs + GameState.kq; default Connor.kq kept)");
                    }
                }
                let shared_log = world.resource::<Shared>().log.clone();
                crate::loading_screen::open(world, &request.world, &shared_log);
                world.resource_mut::<WorldChange>().step = Step::Down {
                    request,
                    frames: FREE_FRAMES,
                    from,
                    journey: restore.journey,
                };
                return;
            }
            let is_new_game = world.resource::<WorldChange>().new_game_combat_level.is_some();
            if is_new_game && from.is_empty() {
                let marker = format!("== new game: {} ({}) ==", request.world, request.why);
                Log::mark_all(&marker, &["viewer", "console"]);
                log.lock().unwrap().summary(&marker);
                if let Ok(mut wl) = Log::create("world") {
                    wl.detail(&marker);
                }
                let shared_log = world.resource::<Shared>().log.clone();
                crate::loading_screen::open(world, &request.world, &shared_log);
                world.resource_mut::<WorldChange>().step = Step::Down { request, frames: FREE_FRAMES, from, journey: None };
                return;
            }
            let before = Counts::of(world);
            // The journey (6e-3, world-change.md rules 17-19), before the
            // world's resources go. A fresh New game from the Main Menu
            // (`world-change.md` rule 10) carries no journey and keeps no old world.
            let journey = (!is_new_game).then(|| {
                world.get_resource::<crate::door_view::DoorSim>().map(|sim| {
                    let w = &sim.active.world;
                    let mut j = Journey::take(w, &sim.active.scripts.vars, &from);
                    // Rule 16: the world's map kept as it is now.
                    if let Some(m) = &w.map {
                        if let Some(i) = m.index {
                            j.other_maps.insert(i, (m.file.clone(), m.saved_keys(), format!("kept when Connor left {from}")));
                        }
                    }
                    (Box::new(j), connor_summary(w))
                })
            }).flatten();
            // Rules 12-13 (6e-8): the world's variables and what left it.
            let music_stack = world
                .get_resource::<sound_view::SoundSim>()
                .and_then(|s| s.music_stack());
            let kept = (!is_new_game).then(|| {
                world.get_resource::<crate::door_view::DoorSim>().map(|sim| KeptWorld {
                    vars: sim.active.scripts.vars.iter().filter(|(n, _)| kq8_core::journey::belongs_to_world(n, &from)).map(|(n, v)| (n.to_string(), v.to_string())).collect(),
                    gone: sim.active.world.gone_names().into_iter().collect(),
                    came_in: sim.active.world.came_in_files(),
                    states: sim.active.world.kept_states(),
                    doors: sim.active.world.kept_doors(),
                    chests: sim.active.world.kept_chests(),
                    world_items: Some(sim.active.world.world_items()),
                    music_stack,
                    current_time: Some(sim.active.world.now()),
                    pending_events: sim.active.world.pending_event_strings(),
                    present_objects: None,
                    rusted_rivers: sim.active.world.rusted_rivers(),
                    alt_lightmaps: sim.active.world.alt_lightmaps.clone(),
                    corpses: sim.active.world.corpses.clone(),
                    lava_tiles: sim.active.world.kept_lava_tiles(),
                    dragon_heads: sim.active.world.kept_dragon_heads(),
                    dragon_cauterize_spoken: sim.active.world.dragon_cauterize_spoken,
                    dragon_regrow_spoken: sim.active.world.dragon_regrow_spoken,
                    trap_visitors: sim.active.world.kept_trap_visitors(),
                    trap_masks: sim.active.world.kept_trap_masks(),
                    collision_overrides: sim.active.world.collision_overrides.clone(),
                    custom_homes: sim.active.world.custom_homes.clone(),
                    plain_hidden: sim.active.world.plain_hidden.clone(),
                    pushed_places: sim.active.world.pushed_places.clone(),
                    accepts_overrides: sim.active.world.accepts_overrides.clone(),
                    saved_health: sim.active.world.kept_health(),
                    bmp_swaps: sim.active.world.bmp_swaps.clone(),
                    dither_overrides: sim.active.world.dither_overrides.clone(),
                    translucency_overrides: sim.active.world.kept_translucency(),
                    gravity_overrides: sim.active.world.gravity_overrides.clone(),
                    no_turn_overrides: sim.active.world.no_turn_overrides.clone(),
                    alarm_spoken: sim.active.world.alarm_spoken.clone(),
                    must_flee: sim.active.world.kept_must_flee(),
                    swamp_tiles: sim.active.world.kept_swamp_tiles(),
                    saved_haze: sim.active.world.kept_haze(),
                    end_loop_listeners: sim.active.world.end_loop_listeners.clone(),
                    notify_listeners: sim.active.world.notify.clone(),
                    make_active_overrides: sim.active.world.make_active_overrides.clone(),
                    groups_near_overrides: sim.active.world.groups_near_overrides.clone(),
                    groups_far_overrides: sim.active.world.groups_far_overrides.clone(),
                })
            }).flatten();
            if let Some(k) = kept {
                log.lock().unwrap().summary(format!(
                    "world change: {from} kept: {} variables (rule 13), {} objects gone (rule 12), {} loaded while playing {:?} (rule 12), {} object states (K-2): {}; its map (rule 16)",
                    k.vars.len(),
                    k.gone.len(),
                    k.came_in.len(),
                    k.came_in,
                    k.states.len(),
                    k.states
                        .iter()
                        .map(|s| format!(
                            "{} '{}' {:.4} at ({:.0}, {:.0}, {:.0}){}",
                            s.name,
                            s.movement,
                            s.phase,
                            s.placement.position[0],
                            s.placement.position[1],
                            s.placement.position[2],
                            s.collision_type.map_or(String::new(), |t| format!(" type {t:#x}"))
                        ))
                        .collect::<Vec<_>>()
                        .join("; ")
                ));
                world.resource_mut::<WorldChange>().kept.insert(from.to_ascii_lowercase(), k);
            }
            let (_, removed) = take_down(world);
            // Every log gets the line, after the old world's logs were
            // closed, so it comes before the new world's lines.
            let marker = format!("== world change: {from} -> {} ({}) ==", request.world, request.why);
            Log::mark_all(&marker, &["viewer", "console"]);
            let mut log = log.lock().unwrap();
            log.summary(&marker);
            log.summary(format!("world change: before taking {from} down: {}; {}", before.line(), crate::memory::line()));
            log.summary(format!("world change: {from} taken down: {} world entities despawned, {removed} per-world resources removed", before.world_entities));
            drop(log);
            let mut wlog = Log::create("world").ok();
            if let Some(wl) = wlog.as_mut() {
                wl.detail(&marker);
                wl.detail(format!("before taking {from} down: {}; {}", before.line(), crate::memory::line()));
                match &journey {
                    Some((j, connor)) => {
                        for line in j.describe() {
                            wl.detail(line);
                        }
                        wl.detail(format!("Connor leaving {from}: {connor}"));
                    }
                    None if is_new_game => wl.detail("new game from main menu: no journey carried"),
                    None => wl.detail("no rules running in the old world: no journey"),
                }
            }
            let journey = journey.map(|(j, _)| j);
            let shared_log = world.resource::<Shared>().log.clone();
            crate::loading_screen::open(world, &request.world, &shared_log);
            world.resource_mut::<WorldChange>().step = Step::Down { request, frames: FREE_FRAMES, from, journey };
        }
        Step::Down { request, frames, from, journey } if frames > 0 => {
            world.resource_mut::<WorldChange>().step = Step::Down { request, frames: frames - 1, from, journey };
        }
        Step::Down { request, from, journey, .. } => {
            if !from.is_empty() {
                let after = Counts::of(world);
                log.lock().unwrap().summary(format!("world change: {FREE_FRAMES} frames after taking {from} down: {}; {}", after.line(), crate::memory::line()));
                list_unmarked(world, &mut log.lock().unwrap());
            }
            let Some(opts) = world.resource::<WorldChange>().options.clone() else {
                log.lock().unwrap().summary("world change: no launch options kept; nothing built");
                return;
            };
            // Read on another thread (6e-4a); the window keeps drawing the
            // loading screen. The thread holds `viewer.log` meanwhile.
            let exit_movement = request.portal.as_ref().and_then(|p| Some((p.exit_list.clone()?, p.exit_anim.clone()?)));
            let is_new_game = world.resource::<WorldChange>().new_game_combat_level.is_some();
            let restoring = world.resource::<WorldChange>().restoring;
            // Rule 8.1: arriving in Temple 1 drops every kept world (the
            // maps stay), except when restoring a save directly into Temple 1.
            if !restoring && request.world.eq_ignore_ascii_case("temple1") {
                let n = std::mem::take(&mut world.resource_mut::<WorldChange>().kept).len();
                log.lock().unwrap().summary(format!("world change: to Temple 1: {n} kept worlds dropped, the maps kept (world-change.md rule 8.1)"));
            }
            let has_kept = world.resource::<WorldChange>().kept.contains_key(&request.world.to_ascii_lowercase());
            let kept = world.resource::<WorldChange>().kept.get(&request.world.to_ascii_lowercase()).cloned().unwrap_or_default();
            let arrival = if is_new_game {
                // `world-change.md` rules 10, 21: in normal play from the Main Menu,
                // `$Testing` is false so `conStart.cs` does not run.
                Some(load::Arrival {
                    no_name_from: 1,
                    exit_movement: None,
                    kept_vars: Vec::new(),
                    gone: Default::default(),
                    came_in: Vec::new(),
                    states: Default::default(),
                    kept_maps: Default::default(),
                    rusted_rivers: Vec::new(),
                    alt_lightmaps: Default::default(),
                    doors: Default::default(),
                    chests: Default::default(),
                    world_items: None,
                    music_stack: None,
                    present_objects: None,
                    extra_item_kinds: Vec::new(),
                    corpses: Vec::new(),
                    collision_overrides: Default::default(),
                    custom_homes: Default::default(),
                    plain_hidden: Default::default(),
                    pushed_places: Default::default(),
                    accepts_overrides: Default::default(),
                    saved_health: Default::default(),
                    bmp_swaps: Default::default(),
                    dither_overrides: Default::default(),
                    translucency_overrides: Default::default(),
                    gravity_overrides: Default::default(),
                    no_turn_overrides: Default::default(),
                    alarm_spoken: Default::default(),
                    must_flee: Default::default(),
                })
            } else if journey.is_some() || has_kept || restoring {
                Some(load::Arrival {
                    no_name_from: journey.as_ref().map_or(1, |j| j.next_no_name),
                    exit_movement,
                    kept_vars: kept.vars.clone(),
                    gone: kept.gone.clone(),
                    came_in: kept.came_in.clone(),
                    states: kept.states.iter().map(|s| (s.name.to_ascii_lowercase(), s.clone())).collect(),
                    kept_maps: journey.as_ref().map_or_else(Default::default, |j| j.other_maps.clone()),
                    rusted_rivers: kept.rusted_rivers.clone(),
                    alt_lightmaps: kept.alt_lightmaps.clone(),
                    doors: kept.doors.iter().map(|d| (d.name.to_ascii_lowercase(), d.clone())).collect(),
                    chests: kept.chests.iter().map(|c| (c.name.to_ascii_lowercase(), c.clone())).collect(),
                    world_items: kept.world_items.clone(),
                    music_stack: kept.music_stack.clone(),
                    present_objects: kept.present_objects.clone(),
                    extra_item_kinds: journey
                        .as_ref()
                        .map(|j| j.items.iter().map(|i| i.kind.clone()).collect())
                        .unwrap_or_default(),
                    corpses: kept.corpses.clone(),
                    collision_overrides: kept.collision_overrides.clone(),
                    custom_homes: kept.custom_homes.clone(),
                    plain_hidden: kept.plain_hidden.clone(),
                    pushed_places: kept.pushed_places.clone(),
                    accepts_overrides: kept.accepts_overrides.clone(),
                    saved_health: kept.saved_health.clone(),
                    bmp_swaps: kept.bmp_swaps.clone(),
                    dither_overrides: kept.dither_overrides.clone(),
                    translucency_overrides: kept.translucency_overrides.clone(),
                    gravity_overrides: kept.gravity_overrides.clone(),
                    no_turn_overrides: kept.no_turn_overrides.clone(),
                    alarm_spoken: kept.alarm_spoken.clone(),
                    must_flee: kept.must_flee.clone(),
                })
            } else {
                None
            };
            let percent = Arc::new(AtomicU32::new(0));
            let (name, shared_log, thread_percent) = (request.world.clone(), log.clone(), percent.clone());
            // Use a dedicated log instance for the background reading thread so it
            // never holds the main thread's `shared.log` mutex during the ~2 s read
            // (which blocked `fit_screen` and froze the loading screen on a grey frame!).
            let read = std::thread::Builder::new().name("world read".into()).spawn(move || {
                let mut thread_log = Log::create("viewer").map_err(|e| e.to_string())?;
                let res = GameDir::open(&opts.game)
                    .map_err(|e| e.to_string())
                    .and_then(|game| read_world(&game, &name, &opts, arrival, Some(thread_percent), &mut thread_log));
                let _ = shared_log;
                res
            });
            let read = match read {
                Ok(handle) => handle,
                Err(e) => {
                    log.lock().unwrap().summary(format!("world change: the reading thread could not start ({e}); closing"));
                    world.write_message(AppExit::error());
                    return;
                }
            };
            let now = Instant::now();
            let meter = Meter { percent, started: now, last_frame: now, frames: 0, longest_frame_ms: 0.0, steps: vec![(0, 0)] };
            world.resource_mut::<WorldChange>().step = Step::Loading { request, from, journey, read, meter };
        }
        Step::Loading { request, from, journey, read, mut meter } => {
            // One frame of the loading screen.
            let now = Instant::now();
            meter.frames += 1;
            meter.longest_frame_ms = meter.longest_frame_ms.max((now - meter.last_frame).as_secs_f32() * 1000.0);
            meter.last_frame = now;
            let p = meter.percent.load(Ordering::Relaxed);
            if meter.steps.last().is_some_and(|(_, q)| *q != p) {
                meter.steps.push((meter.started.elapsed().as_millis(), p));
            }
            crate::loading_screen::set_meter(world, p);
            if !read.is_finished() {
                world.resource_mut::<WorldChange>().step = Step::Loading { request, from, journey, read, meter };
                return;
            }
            let read = read.join().unwrap_or_else(|_| Err("the reading thread stopped with a panic".into()));
            {
                let steps: Vec<String> = meter.steps.iter().map(|(ms, p)| format!("{p} % at {ms} ms")).collect();
                let mut log = log.lock().unwrap();
                log.summary(format!(
                    "world change: loading screen: {} frames in {} ms, longest frame {:.1} ms; meter: {}",
                    meter.frames,
                    meter.started.elapsed().as_millis(),
                    meter.longest_frame_ms,
                    steps.join(", ")
                ));
            }
            let sizes = crate::loading_screen::close(world);
            log.lock().unwrap().summary(format!("world change: loading screen closed: {sizes}"));
            let Some(opts) = world.resource::<WorldChange>().options.clone() else { return };
            let read = match read {
                Ok(r) => r,
                Err(e) if request.world != from => {
                    // Back to the world we came from (still no world in,
                    // so the game's systems keep waiting).
                    log.lock().unwrap().summary(format!("world change: {} could not be read ({e}); back to {from}", request.world));
                    let back = Request { world: from.clone(), at: request.at, why: "the asked world could not be read".into(), portal: None };
                    world.resource_mut::<WorldChange>().step = Step::Down { request: back, frames: 0, from, journey };
                    crate::loading_screen::open(world, &request.world, &log);
                    return;
                }
                Err(e) => {
                    log.lock().unwrap().summary(format!("world change: {} could not be read again ({e}); closing", request.world));
                    world.write_message(AppExit::error());
                    world.resource_mut::<WorldChange>().step = Step::Down { request, frames: u32::MAX, from, journey };
                    return;
                }
            };
            // `ObjectLight` is in `per_world!` (removed during teardown), so read
            // the authoritative brightness from the persistent `MenuView`.
            let prev_brightness = world
                .get_resource::<crate::menu_view::MenuView>()
                .map(|m| kq8_core::submenus::brightness_factor(m.options.brightness))
                .or_else(|| world.get_resource::<object_light::ObjectLight>().map(|l| l.brightness))
                .unwrap_or(1.0);
            let mut light = object_light(&read, &opts);
            light.brightness = prev_brightness;
            light.scene_lights = world.resource::<crate::scene_lights::SceneLights>().buffer.clone();
            light.anim = world.get_resource::<crate::anim_gpu::AnimBuffers>().cloned();
            let haze_buf = {
                let mut haze_res = world.resource_mut::<object_light::HazeBuffer>();
                haze_res.set_world(&request.world);
                haze_res.clone()
            };
            light.haze_buffer = haze_buf.clone();
            light.shadows = world.resource::<crate::shadow_map::Bindings>().clone();
            let (new_haze, new_haze_on) = (light.haze, light.haze_on);
            world.insert_resource(light);
            object_light::write_haze_buffer(
                world.resource_mut::<Assets<bevy::render::storage::ShaderBuffer>>().as_mut(),
                &haze_buf,
                &new_haze,
                new_haze_on,
                prev_brightness,
            );
            if let Some(mut q) = world.get_resource_mut::<object_light::SetHaze>() {
                q.0.clear();
            }
            // The portal's place on the ground (z -1, rule 20.1), else
            // the asked one.
            let new_game_lvl = world.resource_mut::<WorldChange>().new_game_combat_level.take();
            let restore_lvl = world.resource_mut::<WorldChange>().restore_combat_level.take();
            let _was_restoring = std::mem::take(&mut world.resource_mut::<WorldChange>().restoring);
            let restore_apply = world.resource_mut::<WorldChange>().pending_restore_apply.take();
            let audit_keep_at = std::mem::take(&mut world.resource_mut::<WorldChange>().audit_keep_at);
            let audit_item = world.resource_mut::<WorldChange>().audit_item.take();
            if audit_keep_at {
                world.resource_mut::<connor_view::StartAt>().0 = request.at;
            } else if new_game_lvl.is_some() || restore_apply.as_ref().is_some_and(|a| a.connor_pos.is_some()) {
                world.resource_mut::<connor_view::StartAt>().0 = None;
            } else if let Some(at) = request.portal.as_ref().and_then(|p| p.on_ground()).or(request.at) {
                world.resource_mut::<connor_view::StartAt>().0 = Some(at);
            }
            {
                let mut held = world.resource_mut::<crate::door_view::HeldItem>();
                // `--item` gives its item in the first world only (audit scenarios pass `audit_item`).
                held.0 = audit_item;
                // The combat level before the characters enter (rule 18;
                // fighting.md rule 3; main-menu.md rule 24).
                if let Some(lvl) = new_game_lvl.or(restore_lvl) {
                    held.1 = Some(lvl);
                } else if let Some(j) = &journey {
                    held.1 = combat_level_number(j.combat_level);
                }
            }
            world.resource_mut::<PendingWorld>().0 = Some((read, opts));
            build_pending(world);
            // Restore saved simulation clock BEFORE `give_journey` so restored
            // potion `next_tick` (`w.updates + until`) and `pickup_experience`
            // (`w.now() + t`) are anchored to the restored clock instead of 0.
            if let Some(apply) = restore_apply.as_ref() {
                if apply.current_time.is_some()
                    || !apply.pending_events.is_empty()
                    || !apply.active_talk.is_empty()
                {
                    if let Some(mut sim) = world.get_resource_mut::<crate::door_view::DoorSim>() {
                        if let Some(t) = apply.current_time {
                            sim.active.world.set_current_time(t);
                        }
                        if !apply.pending_events.is_empty() {
                            sim.active.world.restore_event_strings(&apply.pending_events);
                        }
                        if !apply.active_talk.is_empty() {
                            let now = sim.active.world.now();
                            for line in sim.active.world.talk.restore_active(&apply.active_talk, now) {
                                log.lock().unwrap().summary(format!("restore: {line}"));
                            }
                        }
                    }
                }
            }
            give_journey(world, journey.as_deref(), &request.world, &log);
            let kept_world = world
                .resource::<WorldChange>()
                .kept
                .get(&request.world.to_ascii_lowercase())
                .cloned();
            if let Some(kw) = kept_world {
                if !kw.lava_tiles.is_empty()
                    || !kw.dragon_heads.is_empty()
                    || kw.dragon_cauterize_spoken
                    || kw.dragon_regrow_spoken
                    || !kw.trap_visitors.is_empty()
                    || !kw.trap_masks.is_empty()
                    || !kw.swamp_tiles.is_empty()
                    || kw.saved_haze.is_some()
                    || !kw.end_loop_listeners.is_empty()
                    || !kw.notify_listeners.is_empty()
                    || !kw.make_active_overrides.is_empty()
                    || !kw.groups_near_overrides.is_empty()
                    || !kw.groups_far_overrides.is_empty()
                {
                    if let Some(mut sim) = world.get_resource_mut::<crate::door_view::DoorSim>() {
                        if !kw.lava_tiles.is_empty() {
                            sim.active.world.restore_lava_tiles(&kw.lava_tiles);
                        }
                        if !kw.dragon_heads.is_empty()
                            || kw.dragon_cauterize_spoken
                            || kw.dragon_regrow_spoken
                        {
                            sim.active.world.restore_dragon_heads(
                                &kw.dragon_heads,
                                kw.dragon_cauterize_spoken,
                                kw.dragon_regrow_spoken,
                            );
                        }
                        if !kw.trap_masks.is_empty() {
                            sim.active.world.apply_trap_masks(&kw.trap_masks);
                        }
                        if !kw.trap_visitors.is_empty() {
                            sim.active.world.apply_pending_trap_visitors(&kw.trap_visitors);
                        }
                        if !kw.swamp_tiles.is_empty() {
                            sim.active.world.restore_swamp_tiles(&kw.swamp_tiles);
                        }
                        if let Some(h) = kw.saved_haze {
                            sim.active.world.restore_haze(h);
                        }
                        if !kw.end_loop_listeners.is_empty() || !kw.notify_listeners.is_empty() {
                            sim.active.world.restore_listeners(&kw.end_loop_listeners, &kw.notify_listeners);
                        }
                        if !kw.make_active_overrides.is_empty()
                            || !kw.groups_near_overrides.is_empty()
                            || !kw.groups_far_overrides.is_empty()
                        {
                            sim.active.world.restore_active_rules(
                                &kw.make_active_overrides,
                                &kw.groups_near_overrides,
                                &kw.groups_far_overrides,
                            );
                        }
                    }
                }
            }
            if let Some(apply) = restore_apply {
                if let Some((pos, heading)) = apply.connor_pos {
                    if let Some(mut c) = world.get_resource_mut::<connor_view::ConnorSim>() {
                        let anim = apply
                            .connor_anim
                            .as_ref()
                            .map(|(n, p)| (n.as_str(), *p));
                        c.apply_exact_pose(pos, heading, anim);
                    }
                }
                if let Some(saved_t3) = &apply.tile3 {
                    let mut places = std::collections::BTreeMap::new();
                    if let Some(sim) = world.get_resource::<crate::door_view::DoorSim>() {
                        for r in 0..kq8_core::tile3::ROWS {
                            for c in 0..kq8_core::tile3::COLS {
                                let name = kq8_core::tile3::Cell3::new(r, c).tile_name();
                                if let Some(p) = sim.active.world.place_of(&name) {
                                    places.insert(name, p.position);
                                }
                            }
                        }
                    }
                    if let Some(mut c) = world.get_resource_mut::<connor_view::ConnorSim>() {
                        let line = c.restore_tile3(&|name| places.get(name).copied(), saved_t3);
                        log.lock().unwrap().summary(format!("restore: {line}"));
                    }
                }
                let connor_base = world
                    .get_resource::<connor_view::ConnorSim>()
                    .map(|c| (c.mover.position, c.walker.heading));
                if let Some(saved_cam) = &apply.camera {
                    if let Some(mut cam) = world.get_resource_mut::<crate::game_camera::GameCam>() {
                        cam.restore(saved_cam, connor_base);
                    }
                    if let Some(mut sim) = world.get_resource_mut::<crate::door_view::DoorSim>() {
                        sim.active.world.restore_fp_state(saved_cam.first_person, saved_cam.can_change_fp_mode);
                    }
                    if saved_cam.first_person {
                        if let Some(mut c) = world.get_resource_mut::<connor_view::ConnorSim>() {
                            c.pending_fp = Some((true, "save restore".to_string()));
                        }
                    }
                }
                if apply.rope.is_some() || apply.rope_climb.is_some() {
                    let is_hanging = apply
                        .rope_climb
                        .as_ref()
                        .is_some_and(|cl| cl.stage == kq8_core::rope::Stage::Hanging);
                    if let Some(mut sim) = world.get_resource_mut::<crate::door_view::DoorSim>() {
                        if let Some(saved_rope) = apply.rope {
                            sim.active.world.rope = saved_rope;
                        }
                        if apply.rope_climb.is_some() {
                            sim.active.world.connor_roping = true;
                            if is_hanging {
                                sim.active.world.connor_on_rope = true;
                                kq8_core::connor_inventory::rope_lock(
                                    &mut sim.active.world,
                                    true,
                                    "saved rope climb restore",
                                );
                            }
                        }
                    }
                    if let Some(cl) = apply.rope_climb {
                        if let Some(mut c) = world.get_resource_mut::<connor_view::ConnorSim>() {
                            c.mover.use_gravity = false;
                            if cl.saved_steps.is_some() {
                                c.mover.step_up = 0.0;
                                c.mover.step_down = 0.0;
                            }
                            let phase = apply
                                .connor_anim
                                .as_ref()
                                .map_or(0.5, |(_, p)| p.clamp(0.0, 1.0));
                            if cl.stage == kq8_core::rope::Stage::Hanging {
                                if let Some(name) =
                                    c.rope_movement(kq8_core::rope::Anim::Rope("climb"))
                                {
                                    c.walker.rope_hang_at(name, phase);
                                }
                                c.hands_off = false;
                            } else if cl.stage == kq8_core::rope::Stage::RopeModel {
                                c.hands_off = true;
                                if let Some(name) =
                                    c.rope_movement(kq8_core::rope::Anim::Rope("rope"))
                                {
                                    c.rope_model = Some((name, phase, phase));
                                }
                            } else {
                                if let Some(a) = kq8_core::rope::Climb::anim(cl.stage) {
                                    if let Some(name) = c.rope_movement(a) {
                                        c.walker.rope_play(name);
                                        c.walker.phase = phase;
                                    }
                                }
                                c.hands_off = true;
                            }
                            c.rope = Some(cl);
                            c.redraw_from_walker();
                        }
                    }
                }
            }
            // `savefile.md` rule 40 & `world-change.md` rule 9: `world.cs <World> Begin`
            // runs after `RestoreWorld` too; saved `WorldVar.cs` guards prevent cutscenes replaying.
            let skip_begin = std::mem::take(&mut world.resource_mut::<WorldChange>().audit_skip_begin);
            if !skip_begin {
                world.insert_resource(BeginNow(request.world.clone()));
            }
            if let Some(p) = request.portal {
                log.lock().unwrap().summary(format!("world change: arriving through {}: ConLoc {:?}, CamLoc {:?}, exitAnim {:?} ({:?}), exitScript {:?} (world-change.md rules 6, 20)", p.portal, p.con_loc, p.cam_loc, p.exit_anim, p.exit_list, p.exit_script));
                // Rule 20.1: he is loaded at the portal's place. Left at the
                // world's own start until the first update's move, the
                // first distance test (draw_distance) took the building
                // under the portal out of the collision world, and he fell
                // through its floor before it was back (the castle cave).
                if p.on_ground().is_none() {
                    if let Some(mut connor) = world.get_resource_mut::<connor_view::ConnorSim>() {
                        let [x, y, z, _, _, heading] = p.con_loc;
                        connor.put([x, y, z], heading);
                    }
                }
                world.insert_resource(crate::portal_view::ArrivalNow::new(*p));
            }
        }
    }
}

/// `setCombatLevel`'s number for a factor (`fighting.md` rule 3).
fn combat_level_number(factor: f32) -> Option<i64> {
    [(1, 0.66), (2, 1.0), (3, 1.5)].iter().find(|(_, f)| (factor - f).abs() < 0.01).map(|(n, _)| *n)
}

/// Gives the journey to the world just built (6e-3) and logs Connor's
/// things on arrival (`world.log`): the same as on leaving.
fn give_journey(world: &mut World, journey: Option<&Journey>, to: &str, log: &std::sync::Arc<std::sync::Mutex<Log>>) {
    let Some(j) = journey else { return };
    let Some(mut sim) = world.get_resource_mut::<crate::door_view::DoorSim>() else {
        log.lock().unwrap().summary("world change: no rules running in the new world: the journey is lost");
        return;
    };
    let active = &mut sim.active;
    let lines = j.give(&mut active.world, &mut active.scripts.vars);
    let allow_shadows = active.world.allow_shadows;
    let arrived = connor_summary(&active.world);
    if let Some(mut sw) = world.get_resource_mut::<crate::shadow_view::ShadowWorld>() {
        sw.allow = allow_shadows;
    }
    let after = Counts::of(world);
    let mut log = log.lock().unwrap();
    for line in &lines {
        log.summary(format!("world change: {line}"));
    }
    if let Ok(mut wl) = Log::create("world") {
        for line in &lines {
            wl.detail(line);
        }
        wl.detail(format!("Connor arriving in {to}: {arrived}"));
        wl.detail(format!("after building {to}: {}; {}", after.line(), crate::memory::line()));
    }
}

/// `world.cs <World> Begin` waiting for the world's first update (M6
/// 6e-5, `world-change.md` rule 9: on every arrival, first visit or not;
/// at launch only with `--begin`, ours).
#[derive(Resource)]
pub struct BeginNow(pub String);

/// The first update of a new world, before the portal arrival and the
/// doors: runs `world.cs <World> Begin` once (rule 9), and restores SFX and
/// speech after the first rendered frame (`interface.md` rule 26a, Q209 a).
pub fn begin_step(
    mut commands: Commands,
    begin: Option<Res<BeginNow>>,
    sim: Option<ResMut<crate::door_view::DoorSim>>,
    mut sound: Option<ResMut<sound_view::SoundSim>>,
    shared: Res<Shared>,
) {
    if let (Some(begin), Some(mut sim)) = (begin, sim) {
        let updates = sim.active.world.updates;
        let ran = sim.active.run_script("world.cs", &[begin.0.clone(), "Begin".into()]);
        shared.log.lock().unwrap().summary(format!(
            "update {updates}: world.cs {} Begin (world-change.md rule 9): {}",
            begin.0,
            if ran { "run" } else { "no world.cs in this world" }
        ));
        commands.remove_resource::<BeginNow>();
    }
    // Also runs when `BeginNow` is absent (e.g. CLI `--world <World>` without
    // `--begin`) so audio is never left permanently muted after frame 1.
    if let Some(sound) = sound.as_deref_mut() {
        if sound.is_world_load_muted() && sound.frames() >= 1 {
            sound.restore_after_world_load();
        }
    }
}

/// Takes the world down: despawns every [`WorldEntity`] and removes the
/// per-world resources (their logs close with them). Returns how many of
/// each.
fn take_down(world: &mut World) -> (usize, usize) {
    let marked: Vec<Entity> = world.query_filtered::<Entity, With<WorldEntity>>().iter(world).collect();
    let mut despawned = 0;
    for e in marked {
        // Children go with their parent; they may be gone already.
        despawned += usize::from(world.try_despawn(e).is_ok());
    }
    #[cfg(feature = "path-tracing")]
    world.remove_resource::<crate::path_tracing::DisplayScene>();
    (despawned, remove_world_resources(world))
}

/// The entities left that are not the world's, by their components, for
/// `viewer.log` (Bevy's own: the window, observers, ...).
fn list_unmarked(world: &mut World, log: &mut Log) {
    let left: Vec<Entity> = world.query_filtered::<Entity, Without<WorldEntity>>().iter(world).collect();
    let mut kinds: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for e in left {
        let names: Vec<String> = world.inspect_entity(e).map(|infos| infos.map(|(_, i)| short_name(&i.name().to_string())).collect()).unwrap_or_default();
        *kinds.entry(if names.is_empty() { "(no components)".into() } else { names.join(" + ") }).or_default() += 1;
    }
    log.detail(format!("world change: {} kinds of entities stay:", kinds.len()));
    for (k, n) in kinds {
        log.detail(format!("  {n} x {k}"));
    }
}

/// `bevy_ecs::observer::Observer` → `Observer`.
fn short_name(full: &str) -> String {
    full.split('<').next().unwrap_or(full).rsplit("::").next().unwrap_or(full).to_string()
}

/// Adds the marking of world entities to the app.
pub fn add(app: &mut App) {
    app.init_resource::<PendingWorld>()
        .init_resource::<WorldChange>()
        .init_schedule(BuildWorld)
        .add_observer(mark_world_entity)
        .add_systems(Last, world_change_step);
}

/// Every entity spawned with a `Transform` (drawn things, lights, the
/// camera) or a `Node` (panels, labels) belongs to the world, unless it
/// is marked [`Persistent`].
fn mark_world_entity(on: On<Add<(Transform, Node)>>, persistent: Query<(), With<Persistent>>, mut commands: Commands) {
    if !persistent.contains(on.entity) {
        if let Ok(mut e) = commands.get_entity(on.entity) {
            e.try_insert(WorldEntity);
        }
    }
}

/// The resources that belong to one world: put in by [`insert_world`] or
/// by the start-up systems. Taking a world down (6e-2) removes them.
macro_rules! per_world {
    ($($t:ty),* $(,)?) => {
        /// How many of the per-world resources are in the app now.
        fn world_resources(world: &World) -> (usize, usize) {
            let (mut present, mut total) = (0, 0);
            $(
                total += 1;
                present += usize::from(world.contains_resource::<$t>());
            )*
            (present, total)
        }

        /// Removes the per-world resources; returns how many there were.
        fn remove_world_resources(world: &mut World) -> usize {
            let mut removed = 0;
            $(
                removed += usize::from(world.remove_resource::<$t>().is_some());
            )*
            removed
        }
    };
}

per_world!(
    object_light::ObjectLight,
    talk_view::CaptionStyle,
    gui_view::Gui,
    map_view::MapSim,
    connor_view::FootSounds,
    sound_view::SoundSim,
    light_view::GroundLight,
    terrain_view::LoadedGround,
    crate::ground_anim_view::LoadedGroundAnim,
    terrain_view::FloorView,
    terrain_view::LoadedObjects,
    terrain_view::Fly,
    crate::door_view::LoadQueue,
    crate::door_view::Deleted,
    crate::door_view::CharacterColliders,
    talk_view::Speech,
    gui_view::GuiCover,
    gui_view::MapDrag,
    gui_view::BarActions,
    gui_view::CaptionPlace,
    object_light::HazeCheck,
    crate::game_camera::CameraChoice,
    // Put in by the start-up systems.
    crate::anim_view::AnimSim,
    connor_view::ConnorSim,
    crate::game_camera::GameCam,
    crate::copies_view::TemplateDraw,
    crate::door_view::DoorSim,
    crate::effects_view::EffectsSim,
    crate::ground_anim_view::GroundAnimSim,
    crate::item_view::ItemDraw,
    crate::item_view::CorpseDraw,
    crate::potion_view::OrbitDraw,
    terrain_view::GroundLookup,
    terrain_view::ViewBlockerSet,
    crate::shadow_view::ShadowWorld,
    terrain_view::ColliderOrder,
    terrain_view::ObjectColliders,
    terrain_view::Buildings,
    crate::shadow_view::BuildingShadows,
    crate::shadow_view::FrameSources,
    crate::anim_gpu::AnimGpu,
    // `draw_distance::add` and `object_light::add` (empty at the start).
    crate::draw_distance::ActivePoint,
    crate::draw_distance::ActivityLog,
    crate::draw_distance::ObjectActivity,
    crate::draw_distance::CharactersInRange,
    crate::draw_distance::CharactersSolid,
    crate::draw_distance::ActiveRules,
    crate::draw_distance::ColliderSwitches,
    crate::draw_distance::SwitchedOut,
    crate::scene_lights::LightsGroup,
    crate::scene_lights::GroundLights,
    crate::portal_view::ArrivalNow,
    BeginNow,
);

/// Entity and asset counts, for the logs (a round trip must give the
/// same numbers, 6e-2).
pub struct Counts {
    pub entities: usize,
    pub world_entities: usize,
    pub meshes: usize,
    pub images: usize,
    pub object_materials: usize,
    pub standard_materials: usize,
    pub ground_materials: usize,
    pub building_materials: usize,
    pub resources: (usize, usize),
}

impl Counts {
    pub fn of(world: &mut World) -> Counts {
        let entities = world.query::<Entity>().iter(world).count();
        let world_entities = world.query_filtered::<Entity, With<WorldEntity>>().iter(world).count();
        Counts {
            entities,
            world_entities,
            meshes: world.resource::<Assets<Mesh>>().len(),
            images: world.resource::<Assets<Image>>().len(),
            object_materials: world.resource::<Assets<object_light::ObjectMaterial>>().len(),
            standard_materials: world.resource::<Assets<StandardMaterial>>().len(),
            ground_materials: world.resource::<Assets<crate::ground_haze::GroundMaterial>>().len(),
            building_materials: world.resource::<Assets<crate::building_light::BuildingMaterial>>().len(),
            resources: world_resources(world),
        }
    }

    pub fn line(&self) -> String {
        format!(
            "entities {} ({} marked WorldEntity); meshes {}, images {}, materials: object {}, standard {}, ground {}, building {}; per-world resources {} of {}",
            self.entities,
            self.world_entities,
            self.meshes,
            self.images,
            self.object_materials,
            self.standard_materials,
            self.ground_materials,
            self.building_materials,
            self.resources.0,
            self.resources.1
        )
    }
}
