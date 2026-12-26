//! The world's active objects while the game plays (M3 step 3a): doors,
//! the event queue, the scripts they run, and Connor's clicks.
//!
//! Rules from `docs/behaviour/doors.md`; how one update is ordered is our
//! stand-in (docs/DESIGN.md M3 3a-2, Q45 d):
//!
//! 1. clicks (handled by [`Active::click`] before [`Active::update`]);
//! 2. events due by now, also those just sent with delay 0;
//! 3. each moving door moves (one started in this update waits for the
//!    next), its cues fire, and a finished `open` / `close` calls the
//!    script with `Open` / `Close`;
//! 4. the events sent meanwhile with delay 0 (M4 4e-10, `anim-scripts.md`
//!    rule 8, Q119: handled before the frame is drawn).
//!
//! Every line worth checking goes to [`WorldState::log`], which the caller
//! writes to `doors.log`.
//!
//! Traps (M3 step 3d-2, `docs/behaviour/traps.md`) share the variables,
//! scripts and event queue. Each trap's script gets `Init` at the start
//! (rule 13); after Connor's update, if he moved, every trap checks him
//! ([`Active::connor_moved`], `crate::trap`) and runs its script with `On`,
//! `Off` or `Cue` (rules 6-8); `KQCueEvent`s sent to a trap run it with
//! `Cue` (rule 14); `KQObject::collision` changes a trap's mask (rule 16).
//! Lines from trap calls go to [`WorldState::trap_log`] (`traps.log`).
//!
//! Items (M3 step 3e-2, `docs/behaviour/items.md`, `crate::item`): scripts
//! make them (`KQMonster::inventory`, `give`), ask for them
//! (`KQMonster::checkInventory`) and change them (`KQObject::setScript`,
//! `setDontLook`, `setHidden`, `deleteObject`); Connor picks a world item
//! up by clicking it in reach (rules 6-8). Item lines also go to
//! [`WorldState::item_log`] (`items.log`).
//!
//! Chests (M3 step 3e-4, `docs/behaviour/chests.md`, `crate::chest`):
//! clicked like doors (reach, "too far", "doesn't work"), but a click runs
//! the chest's own three steps instead of its script (rules 6-9); its
//! script gets `Init`, `EndLoop <movement>` and `Cue`.
//!
//! Scripted objects (M3 step 3e-5): clickable animated objects with a
//! script that are not doors, chests or items (`smlchst1`, `jar1`, the
//! mushroom baskets): a click runs `ConnorAction` as for doors (`chests.md`
//! rule 11, `doors.md` rules 12-14); `KQAnimPlayEvent` plays a movement
//! (`doors.md` rule 6); `Init` and `EndLoop` (Q64, `clicking.md` rules
//! 19-21).
//!
//! `EndLoop` (M3 step 3g-4, `clicking.md` rule 21): when a play-once
//! movement of a door, chest or scripted object ends, the object cues
//! itself 3333 through the queue (handled at the end of the same update,
//! Q119) and its
//! script gets `EndLoop <movement>`; doors get it after `Open`/`Close`.
//! `getEndLoop <from> <to> 1` makes `<to>` get `Cue 300 0 <movement>` at
//! the same moment. Cue 500 (projectile) is only logged.
//!
//! Other clickable objects with a script (M3 step 3f: the fish, the
//! swinging signs, still objects): clicked the same way, `Init` at the
//! start; `deleteObject` removes them (and 3e-5 objects) for good and asks
//! the viewer to hide them and drop their collision (Q64 d stand-in).
//!
//! The click line (M3 step 3g-2, `clicking.md` rules 1-12): only shapes
//! with the clickable bit 0x20 are tested, nearest wins; buildings are
//! clickable by default (type 0x28), so a wall in front takes the click
//! and, with no script, swallows it. The ground is never tested.


use std::collections::{BTreeMap, BTreeSet};

use kq8_data::msg::Tuple;
use kq8_data::world_script::Vars;

use crate::chest::ChestState;
use crate::click::{distance_to_box, ray_box, CLICKABLE};
use crate::collide::{Placement, CONNOR_MASK, CONNOR_TYPE};
use crate::door::turn_degrees;
use crate::events::{EventQueue, Pending};
use crate::item::{Accepts, ItemObject, Items, Place};
use crate::music::MusicRequest;
use crate::named_anim::NamedAnimPlayer;
use crate::script::{looks_like_number, number_value, ScriptHost, Scripts};
use crate::sound::Start;
use crate::stats::{ConnorStats, Stats};
use crate::talk::{Finished, Speak, Talk, CONNOR, NOT_CLOSE_ENOUGH, TOO_FAR, WONT_WORK};
use crate::trap::{Trap, Visitor};

mod click;
mod commands;
mod puzzles;
mod save_state;
mod spawn;
mod talk;
mod types;
mod update;

pub(crate) use talk::tuple_of;
pub use types::*;

#[cfg(test)]
mod talk_tests;
#[cfg(test)]
mod tests;


/// A `KQCueEvent` with this first number is an `EndLoop` call, not a `Cue`
/// (`clicking.md` rule 21).
pub const CUE_END_LOOP: &str = "3333";
/// A `KQCueEvent` with this first number launches the object's projectile
/// (combat, not studied; `clicking.md` rule 21).
pub const CUE_PROJECTILE: &str = "500";
/// What a `getEndLoop` listener is told: `Cue 300 0 <movement>`.
pub const CUE_HEARD_END: &str = "300";
/// The notice a trap posts itself when it enters the world (traps.md rule
/// 15a, D-9a): our own event kind, never sent by a script.
pub const TRAP_LOOKUP: &str = "TrapLookup";
/// K-1: a `KQMonster::add` prototype's name is the line's name plus this
/// (never a live name; each add copies the prototype).
pub const ADD_PROTOTYPE: &str = "@add";

/// Event types we know (doors.md "Commands door scripts use"). Any other
/// is an error and is not sent.
/// Script `KQMusic::push` / `pop` act this much game time later
/// (`sound.md` rule 57f).
pub const MUSIC_DELAY: f64 = 0.2;
/// The event queue's target for them (our name; no object is called this).
pub(super) const MUSIC_TARGET: &str = "<KQMusic>";

pub const EVENT_TYPES: [&str; 7] = [
    "KQDoorEvent",
    "KQAnimPlayEvent",
    "KQCueEvent",
    "KQStatsChangeRequestEvent",
    "KQMoveEvent",
    "KQAttackEvent",
    "KQPuzzleCommand",
];

/// `Die`'s `$3` (`anim-scripts.md` rule 20, Q86 e): the kind of the last
/// weapon hit the object took, `Normal` if it was never hit. Nothing is
/// hit by a weapon yet (fighting is M5), so always `Normal`.
pub const DIE_KIND: &str = "Normal";

/// The class with its own push (`pushing.md` rule 11a: Dead City's
/// `paddle2`).
pub const PADDLE_CLASS: &str = "KQPaddleObject";
/// Rule 11d: the pedestal pairs are split at this x (west below).
pub(super) const PADDLE_WEST_OF: f32 = 182_000.0;
/// Rule 11f: the paddle's type after its push, and the pedestals put to
/// type 0.
pub(super) const PADDLE_TYPE_AFTER: u32 = 0x21;
pub(super) const PADDLE_PEDESTALS: [&str; 4] = ["Scary2", "Scary3", "Scary4", "Scary5"];
/// Rule 11d: Connor's turn is the paddle's ± this (the original's own
/// 1.5708, kept as given).
#[allow(clippy::approx_constant)]
pub(super) const PADDLE_QUARTER: f32 = 1.5708;


/// Ground height at (x, y): the floor (`true`) or the surface (`false`).
pub type Heights = Box<dyn Fn(f32, f32, bool) -> Option<f32> + Send + Sync>;

/// Everything a script can touch, apart from the variables.
pub struct WorldState {
    pub doors: Vec<ActiveDoor>,
    pub chests: Vec<ActiveChest>,
    pub objects: Vec<ActiveObject>,
    /// The other animated objects (3i-4), in the viewer's order.
    pub anims: Vec<AnimObject>,
    pub traps: Vec<Trap>,
    /// Proximity haze zones (`classType=KQHazer`, `object-lighting.md` rules 23a–23e).
    pub hazers: Vec<crate::hazer::Hazer>,
    /// Current terrain `hazeDistance` (default `20,000`), tracked for `KQHazer` activation and ramps.
    pub current_haze_distance: f32,
    /// Initial terrain `hazeDistance` as loaded, used to detect runtime `setHaze` changes (`kw_haze`).
    pub start_haze_distance: f32,
    /// Runtime `makeActive <name> 0|1` overrides (lower-case name -> always near), persisted across saves.
    pub make_active_overrides: BTreeMap<String, bool>,
    /// Runtime `KQObject::setGroupsActive3D <name> <flags>` overrides (lower-case name -> flags).
    pub groups_near_overrides: BTreeMap<String, u32>,
    /// Runtime `KQObject::setGroupsActive3DFar <name> <flags>` overrides (lower-case name -> flags).
    pub groups_far_overrides: BTreeMap<String, u32>,
    pub clickables: Vec<Clickable>,
    /// Runtime `KQObject::collisionType` overrides on characters and plain
    /// static clickables (lower-case name -> type bits), persisted across saves.
    pub collision_overrides: BTreeMap<String, u32>,
    /// Runtime `KQMonster::setHome` overrides (lower-case name -> home position),
    /// persisted across saves so moved characters keep their new home.
    pub custom_homes: BTreeMap<String, [f32; 3]>,
    /// Runtime `KQObject::setAccepts` overrides (lower-case name -> full `Accepts`
    /// set), persisted across saves.
    pub accepts_overrides: BTreeMap<String, Accepts>,
    /// Current placements of pushed non-clickable boxes (e.g. Dead City's
    /// `girlbx.02`), so `checkDistance` / `getLoc` see their moved position.
    pub pushed_places: BTreeMap<String, Placement>,
    /// Runtime-spawned still copies with `useGravity=1` (e.g. Dead City's
    /// `sclfthr.kq` riding `scalelt`/`scalert`): `(name, collision_mask, mover)`.
    pub still_movers: Vec<(String, u32, Box<crate::connor_mover::Mover>)>,
    /// The buildings, in the caller's order (3g-2).
    pub buildings: Vec<ActiveBuilding>,
    /// Every loaded object's name, lower case (for "unknown object").
    pub known: BTreeSet<String>,
    /// The world's scripts by lower-case file name.
    sources: BTreeMap<String, Vec<u8>>,
    pub queue: EventQueue,
    /// Updates done; game time = updates / 15.
    pub updates: u64,
    /// Lines for `doors.log`, taken by the caller.
    pub log: Vec<String>,
    /// Lines for `traps.log`: everything while a trap's call runs.
    pub trap_log: Vec<String>,
    /// A trap's call is running: lines go to `trap_log`.
    in_trap: bool,
    /// Requests for Connor and the camera, taken by the caller.
    pub requests: Vec<Request>,
    /// Every item object and the item types (3e-2).
    pub items: Items,
    /// Lines about items for `items.log` (also in the other logs).
    pub item_log: Vec<String>,
    /// Sounds to start (M3 step 3h-2, `sound.md`), taken by the caller.
    pub sounds: Vec<Start>,
    /// Music requests now due (M3 step 3h-5, `sound.md` rule 57f), taken
    /// by the caller.
    pub music: Vec<MusicRequest>,
    /// For z -1 / -2 of a new world item; `None`: kept as written.
    pub heights: Option<Heights>,
    /// Variables a command set, for the script runner.
    vars_out: Vec<(String, String)>,
    /// Each object's accept list by lower-case name, read when it enters
    /// the world (or when first asked) and added to by
    /// `KQObject::setAccepts` (3g-3).
    accepts: BTreeMap<String, Accepts>,
    /// `getEndLoop <from> <to> 1`: lower-case `<from>` → `<to>` (one
    /// listener per object, `clicking.md` rule 21).
    pub end_loop_listeners: BTreeMap<String, String>,
    /// Every deleted object, lower case (`deleteObject`, 3g-5): events to
    /// it are dropped.
    pub(crate) deleted: BTreeSet<String>,
    /// Lower-case names already gone when this world loaded from a kept world
    /// or saved game, so re-saving continues skipping them (`world-change.md` rule 12).
    pub prior_gone: BTreeSet<String>,
    /// `KQObject::setHidden` on other placed objects (3k-2), by
    /// lower-case name: overrides their file's `hidden=`.
    pub plain_hidden: BTreeMap<String, bool>,
    /// Runtime `KQObject::dither` overrides (including `0` to override `.kq`
    /// `dithered=` on reload), persisted across saves.
    pub dither_overrides: BTreeMap<String, u8>,
    /// Runtime `KQObject::setUseGravity` / `KQMonster::setMonUseGravity`
    /// overrides on characters (lower-case name -> on), persisted across saves.
    pub gravity_overrides: BTreeMap<String, bool>,
    /// Runtime `KQMonster::setCanTurn` overrides on characters
    /// (lower-case name -> `no_turn`), persisted across saves.
    pub no_turn_overrides: BTreeMap<String, bool>,
    /// Lower-case names of characters that have already spoken their
    /// `AlarmMsg`…`AlarmEnd` line (`character-movement.md` rule 23;
    /// `savefile.md` `SaidAlarmMessage`).
    pub alarm_spoken: BTreeSet<String>,
    /// Global cooldown timestamp for `Surprise*` lines when hit unseen (`fighting.md` rule 25).
    pub last_surprise_at: Option<f64>,
    /// Initial health of `self.stats` entries as loaded (lower-case name -> HP),
    /// used to detect runtime damage worth saving (`kw_hp`).
    pub start_health: BTreeMap<String, i64>,
    /// Objects prepared for a script's `loadKQ` (3k-4): lower-case file
    /// name → the object's name and script.
    dormant: BTreeMap<String, (String, Option<String>)>,
    /// Dormant entries that have been brought in via `loadKQ`, keyed by
    /// lower-case object name → `(file_key, name, script)`, so `deleteObject`
    /// returns them to `dormant` for subsequent `loadKQ` calls (`shpyrmid.cs`
    /// placing/picking up `pyramid.kq`).
    loaded_dormant: BTreeMap<String, (String, String, Option<String>)>,
    /// Preloaded runtime `KQEmitter` files (`lucfire.kq` -> `"lucfire"`, T4-5).
    pub emitter_templates: BTreeMap<String, String>,
    /// K-2: the `KQMonster::add` prototypes, by the lower-case live name:
    /// the prototype's name.
    add_prototypes: BTreeMap<String, String>,
    /// The prepared files a script's `loadKQ` brought in, in order: file
    /// and object name (`world-change.md` rule 12: kept with the world).
    came_in: Vec<(String, String)>,
    /// Each animated (not a character) and scripted object as added, by
    /// lower-case name: movement name, place, collision type (K-1).
    start_states: BTreeMap<String, (String, Placement, Option<u32>)>,
    /// Lower-case names of objects loaded with a kept state from `Arrival`,
    /// so `kept_states()` continues keeping them across re-saves.
    pub prior_kept_states: BTreeSet<String>,
    /// Names deleted during the event running now: free only once it has
    /// finished (`clicking.md` rule 22, 3l-7).
    deleted_this_event: BTreeSet<String>,
    /// Last placements of objects deleted during the current event so
    /// subsequent commands in the same script (e.g. `potcr.cs` running
    /// `KQObject::tossItems $1` after `deleteObject $1`) can still locate
    /// them until `event_done` (`clicking.md` rule 22).
    deleted_this_event_places: BTreeMap<String, Placement>,
    /// Names a script's `loadKQ` brought in that the viewer has not yet
    /// handed over (it does so after the update, in `apply_loads`), lower
    /// case; and the events for them held meanwhile. `objects.md` "Where a
    /// world's objects come from" rule 6: the object is in the world at
    /// once, so a `sendEvent 0` on the next line reaches it in the same
    /// update (the Wizard's `magicmap` and its `Map1`).
    loading: BTreeSet<String>,
    held_for_load: Vec<Pending>,
    /// The files scripts may load while playing, by lower-case base name
    /// (M5 5d-2).
    pub(crate) templates: BTreeMap<String, Template>,
    /// Scripts a world command asked to run at once (`ScriptHost::take_calls`).
    calls_out: Vec<(String, Vec<String>)>,
    /// Whether Connor is currently in first-person mode (`first-person.md`).
    pub first_person: bool,
    /// `setThirdPerson` (`camera.md` "First person" rule 7): the
    /// first-person key is locked, and the variable
    /// `…::SetThirdPerson::WasFirstPerson`.
    first_person_locked: bool,
    was_first_person: bool,
    /// `setFirstPerson` (`camera.md` rule 8): mirror-image state for
    /// forcing first person (`SetFirstPerson::WasThirdPerson`).
    was_third_person: bool,
    pub(crate) forced_first_person: bool,
    /// Connor's 16-bit liquid immunity mask (`water.md` "Liquid damage" rule 5;
    /// `.kq` `immunities=` key + `KQConner::addImmunity <mask>`).
    pub connor_immunities: u16,
    /// Connor's jump, set by the caller before scripts run (M3 3m-1,
    /// `anim-scripts.md` rules 28–29): the jump movement (`jump`,
    /// `runJump`, `backJump`) while he is in the Jump state, else `None`.
    pub connor_jump: Option<&'static str>,
    /// Connor's stats and level (`Connor.kq`; 3i-6).
    pub connor_stats: Option<ConnorStats>,
    /// Objects whose script gets `ConnorCollision` (`conCollisionAction`
    /// not 0; lower case), and per object the game time of its last
    /// Connor touch in each of the six directions (`connor-collision.md`
    /// rules 7, 10; D-10a).
    pub con_collision: std::collections::BTreeSet<String>,
    pub con_touch_times: BTreeMap<String, [f64; 6]>,
    /// How many stats events Connor has had (M4 4c-2): the bottom bar
    /// sends its values after each (`interface.md` rule 24).
    pub connor_stats_events: u64,
    /// The panel commands of scripts since the caller last looked (M4
    /// 4c-2, `interface.md` rule 15).
    pub gui_orders: Vec<GuiOrder>,
    /// Applied items with a duration: the running potions and their
    /// whole-second timers (M5 5g-2, `potions.md` rules 33–34).
    pub potions: Vec<crate::potions::Running>,
    /// Experience due for an item added (`potions.md` rule 41; M5 5g-8):
    /// game time, amount, the item type.
    pub pickup_experience: Vec<(f64, i64, String)>,
    /// The help pop-ups of rule 41 already asked for (logged only).
    pub helps_asked: BTreeSet<&'static str>,
    /// Help popups (`doPopup`, `notStartingHelp`, `stopHelp`, F1 help book; `interface.md` rules 53–58).
    pub help: crate::help::HelpState,
    /// The objects whose `groupsAlways` has bit 2048 (`potions.md` rule
    /// 31), set by the loader (M5 5g-7).
    pub reveal_objects: Vec<String>,
    /// `Reveal True` / `False` script calls to make, taken by
    /// `Active::update` (M5 5g-7).
    pub reveal_calls: Vec<(String, bool)>,
    /// `KQObject::dither <name> 1` (lower case), for the viewer (M5 5g-7;
    /// STAND-IN, Q144).
    pub dithered: BTreeMap<String, u8>,
    /// `KQObject::changeBmp <name> <old> <new>` (lower-case name): the
    /// pair(s) remembered per object, for the viewer (`characters.md` rule
    /// 4a; batch 2 D-6; `tile-puzzle.md` rule 38 multi-pair `KQSwampTile`
    /// Reveal swaps). `normal` or `Reveal False` removes it.
    pub bmp_swaps: BTreeMap<String, Vec<(String, String)>>,
    /// Placed `KQSwampTile`s by lower-case object name (`tile-puzzle.md` rules 36–40).
    pub swamp_tiles: BTreeMap<String, crate::swamp_tile::SwampTile>,
    /// Queued 0-damage projectile/rock hits on `KQSwampTile`s (`(tile_name, shooter)`),
    /// drained against `Swamp::Tile::PowerOn` / `SwitchOn`.
    pub swamp_tile_hits: Vec<(String, String)>,
    /// Connor's handsOff is on (a cutscene), set by the caller before each
    /// update (M5 5g-9, `potions.md` rule 26).
    pub connor_hands_off: bool,
    /// `makeTranslucent Connor <n>` (characters.md rule 22): his see-through
    /// value (256 = solid), for the viewer; `None` = never set. Dead City's
    /// Shadow fight (`ShadBat.cs`) uses it: the Shadow is part of his model.
    pub connor_translucency: Option<f32>,
    /// The reason last logged by [`WorldState::note_connor_report`].
    connor_hidden_logged: Option<&'static str>,
    /// `setConnorFlag InTemple4 1` (M5 5g-4, `potions.md` rule 19).
    pub connor_in_temple4: bool,
    /// Barren's `Tile3` puzzle solved flag (`tile-puzzle.md` rule 46, Batch 5).
    pub solved_tile3: bool,
    /// Every `setConnorFlag` flag (M6 6e-3, `world-change.md` rule 17:
    /// they go with Connor from world to world).
    pub connor_flags: BTreeMap<String, bool>,
    /// Connor's rope settings and status (M6 6a-1, `ropeandhook.md`
    /// rules 1–6).
    pub rope: crate::rope::Rope,
    /// Connor hangs on the rope (rule 7: no hook icon), set by the caller
    /// (M6 6a-3).
    pub connor_on_rope: bool,
    /// Connor is in the rope state, from `away` to `out` (rules 8, 27–30),
    /// set by the caller (M6 6a-3).
    pub connor_roping: bool,
    /// The rope's own first-person lock (rules 9, 12, 13, 26; M6 6a-2):
    /// kept apart from `setThirdPerson`'s. We have no first person: only
    /// logged.
    pub rope_first_person_lock: bool,
    /// Lines for `rope.log` (M6 6a), taken by the caller.
    pub rope_log: Vec<String>,
    /// The current world's magic map (M6 6d, `magic-map.md` rule 3), set
    /// by the caller once loaded.
    pub map: Option<crate::magic_map::MapState>,
    /// Connor's per-map marks (rules 33, 37).
    pub map_marks: crate::magic_map::ConnorMapMarks,
    /// The map's view stored on Connor (rule 22), carried into the next
    /// world.
    pub map_view: crate::magic_map::View,
    /// Other worlds' maps by map index (rule 34): file, keys, where they
    /// came from (kept when Connor left the world, or the shipped file).
    pub other_maps: BTreeMap<usize, (String, kq8_data::magic_map::MapKeys, String)>,
    /// Whether Connor carried the `MagicMap` item at the last update
    /// (rule 2: arriving and leaving switch the map).
    pub map_item: Option<bool>,
    /// Lines for `map.log` (M6 6d), taken by the caller.
    pub map_log: Vec<String>,
    /// The world's portals by lower-case object name (M6 6e-6): their
    /// files' keys, set by the loader and by a `loadKQ` of a portal file.
    pub portals: BTreeMap<String, kq8_data::magic_map::PortalKeys>,
    /// Connor's Portal state (`world-change.md` rules 2-5), if he is in it.
    pub connor_portal: Option<crate::portal::PortalState>,
    /// Portal files a script may `loadKQ` while playing (M6 6e-6c).
    portal_files: BTreeMap<String, kq8_data::magic_map::PortalKeys>,
    /// The status icon places (M5 5g-3, `potions.md` rule 35).
    pub status_icons: [Option<crate::potions::StatusIcon>; crate::potions::ICON_PLACES],
    /// Item descriptions to play (M4 4c-3, `talking.md` rule 20).
    pub item_voices: Vec<crate::connor_inventory::ItemVoice>,
    /// The item Connor holds as the pointer (M4 4c-4, `inventory.md`
    /// rules 9, 12): its object's name.
    pub hand: Option<String>,
    /// `goldCoinPersists 1` (`inventory.md` rule 12).
    pub gold_persists: bool,
    /// When Connor last said the scroll can't be taken (game time; rule 9).
    pub scroll_remark_at: Option<f64>,
    /// Other objects' stats by lower-case name (`stats=`, doors 10,000
    /// health without one; 3i-6).
    pub stats: BTreeMap<String, Stats>,
    /// Objects whose collider is out of the collision world now (group
    /// bit 0x8 lost: far, off or hidden; `object-lighting.md` rule 41),
    /// lower case: clicks pass through them (M1 step 7b).
    switched_off: BTreeSet<String>,
    /// Remarks and speech (M4 4a-2, `talking.md`): every character's
    /// queue of lines.
    pub talk: Talk,
    /// `KQMonster::stateChangeNotify <recipient> <issuer>` (rule 13):
    /// lower-case issuer → its recipients, in the order registered.
    pub notify: BTreeMap<String, Vec<String>>,
    /// Connor can turn to face a listener now: he is in Wait or Move
    /// (`talking.md` rule 7). Set by the caller before scripts run.
    pub connor_can_turn: bool,
    /// Where Connor stands, set by the caller before scripts run.
    pub connor_at: Option<[f32; 3]>,
    /// Where the camera is, set by the caller before scripts run (U-2:
    /// the tower skeleton's greeting remembers it).
    pub camera_at: Option<[f32; 3]>,
    /// The camera's angles (`[tilt, roll, heading]`, matching `move
    /// KQCamera`'s `rx ry rz` convention, `camera.md`).
    pub camera_angles: [f32; 3],
    /// Preloaded alternate `.anm` movement lists for non-Connor characters'
    /// `State::Special` `AnimList=` / `AnimListOn` / `AnimListOff`
    /// (`characters.md` rule 22, `anim-scripts.md` rule 16).
    pub alt_anms: std::collections::BTreeMap<String, Vec<crate::door::DoorMovement>>,
    /// U-7: when Connor's last `poison<n>.aud` played (game time).
    pub poison_sound_at: f64,
    /// U-9c (`ranged-weapons.md` 8a): the aim a rock click on an
    /// accepting object kept for its script's `setState Connor ThrowRock`.
    pub rock_aim: Option<[f32; 3]>,
    /// His heading (the turn about z, as `move Connor … rz` sets it), set
    /// with `connor_at`: `getLoc Connor` gives it as his turn.
    pub connor_heading: f32,
    /// Connor's flinch settings from scripts (`fighting.md` rules 23, 29;
    /// batch 2 D-7): `normalReactPercent` (`None`: his own 0.5) and the
    /// special react movement with its percent.
    pub connor_react: (Option<f32>, Option<(String, f32)>),
    /// `KQConner::setRequiredWeaponMode` (`ranged-weapons.md` rule 9):
    /// the mode required (-1 none) and the script named.
    pub required_weapon_mode: (i64, Option<String>),
    /// Objects `KQObject::lightOnFire` set on fire (`object-lighting.md`
    /// rule 37: the group bit 0x1000; nothing reads it).
    pub on_fire: BTreeSet<String>,
    /// The world's `KQMonster` objects (`talking.md` rule 6).
    pub monsters: Vec<Monster>,
    /// Characters prepared for a script's `loadKQ`: they join `monsters`
    /// when loaded (2026-10-22, the Castle's Lucreto).
    pub dormant_monsters: Vec<Monster>,
    /// Animated objects and characters prepared for a script's `loadKQ`
    /// (`objects.md` rule 6): pushed into `anims` synchronously during
    /// `loadKQ` so commands on the very next script line see them.
    pub(crate) dormant_anims: BTreeMap<String, AnimObject>,
    /// Characters near or far now (lower case), set by the caller before
    /// each update (`characters.md` rule 11): on the active list.
    pub characters_in_range: BTreeSet<String>,
    /// U-3 (`object-lighting.md` rule 37, `character-movement.md` rule
    /// 21): animated objects and characters with no update tick now (far
    /// or off; lower case), set by the caller: drawn, not updated. Empty =
    /// all updated.
    pub frozen: BTreeSet<String>,
    /// Characters whose collider is on now (lower case): near, not far,
    /// off or hidden (`characters.md` rule 33), set by the caller before
    /// each update (M4 4d-12-2).
    pub characters_solid: BTreeSet<String>,
    /// The characters solid for Connor where they stand now, rebuilt by
    /// [`WorldState::characters_gravity`] (M4 4d-12-2).
    pub character_colliders: Vec<crate::collide::CylinderCollider>,
    /// Solid characters with `collisionShape != 1` (e.g. Swamp's `Protree`,
    /// `collisionShape=2`) as rotated `BOUNDS.KQ` boxes
    /// (`connor-collision.md` rules 17a–17b, Q224).
    pub character_box_colliders: Vec<crate::collide::BoxCollider>,
    /// Lines for `characters.log` (M4 4d-3), taken by the caller.
    pub character_log: Vec<String>,
    /// Lines for `fight.log` (M5 5c), taken by the caller.
    pub fight_log: Vec<String>,
    /// The active characters, lower case, in the order they joined
    /// (`character-movement.md` rule 20; M5 5a-4).
    pub active_list: Vec<String>,
    /// `KQWorld::MaxMonsters` (rule 20), set by the caller.
    pub max_monsters: usize,
    /// `allowShadows 0|1` (`characters.md` rule 36): whether terrain/building shadows are drawn.
    pub allow_shadows: bool,
    /// Whether `world.cs` explicitly set `allowShadows` on load (so `Journey` preserves world settings).
    pub allow_shadows_from_world: bool,
    /// Per-interior `useAlternateLightmap` flags (`object-lighting.md` rule 12; lower-case name -> alt).
    pub alt_lightmaps: BTreeMap<String, bool>,
    /// Connor's forward or back key is held now (`character-movement.md`
    /// rule 25, Q133 b; a scripted walk sends no key), set by the caller.
    pub connor_move_key: bool,
    /// Connor's back key is held now (`fighting.md` rule 13: the reach is
    /// 1.25 × then; M5 5c-3), set by the caller.
    pub connor_back_key: bool,
    /// What `Connor.kq` gives the fight (M5 5c-4), set by the caller.
    pub connor_fight: Option<crate::fight::ConnorFight>,
    /// Connor is in his dying state: hits are ignored (`fighting.md` rule
    /// 29).
    pub connor_dying: bool,
    /// The one-off tips of rule 29 were sent (logged only).
    pub connor_tips: [bool; 2],
    /// The fight's random draws (the rolls, M5 5c).
    pub fight_rng: crate::emitter::Rng,
    /// The weapon Connor has ready (its type name; `inventory.md` rule 9,
    /// `fighting.md` rule 39; M5 5c-5), `None` = none drawn; since M5 5f-3
    /// the hand or the ranged one, as `weapon_mode` says.
    pub weapon_ready: Option<String>,
    /// What is ready: hand, ranged or none (`ranged-weapons.md` rule 1;
    /// M5 5f-3).
    pub weapon_mode: crate::weapons::WeaponMode,
    /// The last weapon put away was the ranged one (rule 2's Delete).
    pub last_away_ranged: bool,
    /// Requests for a new mode, taken by the viewer, which knows his
    /// state (rules 1, 5, 9).
    pub weapon_requests: Vec<crate::weapons::Request>,
    /// Full-motion AVI movie requests (`(filename, allow_skip)`, `submenus.md` rule 27).
    pub movie_requests: Vec<(String, bool)>,
    /// The bolt file Connor shoots and his shoot offset (own space): the
    /// start values of `Connor.kq`, then the last ranged item's
    /// (`ranged-weapons.md` rules 17, 21; M5 5f-4), set by
    /// [`WorldState::set_connor_fight`].
    pub connor_projectile: Option<String>,
    pub connor_shoot_offset: [f32; 3],
    /// The ready weapon was swapped by picking up another (5d fix 11):
    /// Connor takes its stance at once, nothing plays. Taken by the viewer.
    pub weapon_swapped: bool,
    /// The combat level's factor (`fighting.md` rule 3): 1.0 by default.
    pub combat_level: f32,
    /// Test switch (ours, not in the original): no character is alarmed,
    /// so none chases or attacks Connor; the alarmed ones give up.
    pub ai_off: bool,
    /// Test switch (ours, not in the original): god mode. Hits on Connor
    /// do nothing (no health lost, no flinch, no death); the viewer also
    /// switches off his fall death (`Mover::no_fall_death`).
    pub god_mode: bool,
    /// Bodies left by the dead (`fighting.md` rule 32; M5 5c-7).
    pub corpses: Vec<crate::fight::Corpse>,
    /// Scripts of the dead to call with `Die <kind>` (rule 32.3), taken
    /// by `Active::update`.
    pub die_calls: Vec<(String, &'static str)>,
    /// Scripts to call with `ProjImmune`: a bolt hit them and their type
    /// has bit 0x4000 (`ranged-weapons.md` rule 30; M5 5f-1).
    pub immune_calls: Vec<String>,
    /// Scripts to call with `ConnorAction`: Azriel's Hammer touched the
    /// Dead City lever (`azriel-hammer.md` rule 8; M6 6b-2).
    pub hammer_calls: Vec<String>,
    /// Azriel's Hammer came back (rule 9): the thrower and a log text,
    /// taken by the viewer (Connor plays `catch`).
    pub hammers_back: Vec<(String, String)>,
    /// The first-kill tip was sent (rule 33; logged only).
    pub kill_tip: bool,
    /// Daventry's first-kill remark (`1000 0 0 62 1`) was queued (`talking.md` rule 19, once per game).
    pub first_kill_remark: bool,
    /// Current world's stem (`Daventry`, `DeadCity`, ...).
    pub world_name: String,
    /// Thrown items in the air (`items.md` rule 12; M5 5c-8).
    pub flights: Vec<crate::item::Flight>,
    /// Weapons laid where a death left them, waiting for their line test
    /// (`fighting.md` rule 31a; C-2): done with the thrown items' step.
    pub laid_checks: Vec<crate::fight::LaidCheck>,
    /// The item a death made last (`fighting.md` rules 31, 31a: the
    /// script variable `NewInvItem`), set before the next `Die` calls.
    pub new_inv_item: Option<String>,
    /// T-3: script lines a tower skeleton's fall asks for (run by
    /// `Active` at its next update), with where they came from.
    pub tower_lines: Vec<(String, String)>,
    /// Projectile files by lower-case name (`fighting.md` rule 36; M5
    /// 5c-9), set by the caller.
    pub projectiles: std::collections::BTreeMap<String, kq8_data::characters::ProjectileKeys>,
    /// Placed objects that launch projectiles on `KQCueEvent 500` (`ranged-weapons.md` rules 34–37, Q200).
    pub object_launchers: BTreeMap<String, crate::fight::ObjectLauncher>,
    /// Explicit `ouchSound=` from placed `.kq` files (absent => `DEFAULT_OUCH` `sword.aud`, Q201).
    pub object_ouch_sounds: BTreeMap<String, String>,
    /// Game clock (`clock`) of each non-character target's last `ouchSound` (`1.0 s` cooldown, Q201).
    pub object_last_ouch: BTreeMap<String, f64>,
    /// Bolts in the air (M5 5c-9), and how many were shot (their names).
    pub bolts: Vec<crate::fight::Bolt>,
    pub bolts_shot: u64,
    /// Projectiles that ended on contact/range/floor with a `script=` to call `Die Normal` (`rule 37`).
    pub bolt_die_calls: Vec<(String, String, [f32; 3])>,
    /// Final impact/expiry position of the projectile currently running its `Die` script (`KQObject::getLoc`).
    pub dead_bolt_pos: Option<(String, [f32; 3])>,
    /// U-9b (`ranged-weapons.md` 8c-8d): this update's thrown-rock moves
    /// (for the traps) and landings (for their `Die` script).
    pub rock_moves: Vec<(String, [f32; 3], [f32; 3])>,
    pub rock_landings: Vec<(String, [f32; 3], Option<String>)>,
    /// Moving characters' sweeps this update for `KQTrap` checks (`traps.md`
    /// rule 4): `(name, collision_type, from, to, min, max)`.
    pub(crate) character_trap_moves: Vec<(String, u32, [f32; 3], [f32; 3], [f32; 3], [f32; 3])>,
    /// Where Connor was at the last update (his speed for the aim, rule
    /// 36).
    pub connor_was: Option<[f32; 3]>,
    /// The conversation info objects (M4 4e-3, `conversation.md` rule 3).
    pub conv_infos: Vec<kq8_data::conv_info::ConvInfo>,
    /// The conversation going on or asked for (`crate::conversation`).
    pub conversation: Option<crate::conversation::Conversation>,
    /// Connor is to leave his talk state (why), at the next
    /// `Active::conversation_tick` (rule 15).
    pub connor_leave: Option<String>,
    /// Lines for `conversation.log` (M4 4e-3), taken by the caller.
    pub conversation_log: Vec<String>,
    /// Connor's lip-sync codes 8–16 of this update (gestures,
    /// `conversation.md` rule 18; M4 4e-7), taken by the caller.
    pub connor_gestures: Vec<u16>,
    /// Connor's state number now (`characters.md` rule 16), set by the
    /// caller after his update; `None` = not known (no Connor).
    pub connor_state: Option<u32>,
    /// The state number last seen per character (lower case), for the
    /// `StateChange` messages (rules 14-16).
    state_seen: BTreeMap<String, u32>,
    /// The script command `random`'s draws (`anim-scripts.md` rule 36).
    script_rng: crate::emitter::Rng,
    /// Dead City's `RiverControl` click boxes and any dip under way (U-10).
    pub river_controls: Vec<RiverControl>,
    river_dip: Option<RiverDip>,
    /// U-11 (`KQWeepBolt`): handle-based loop sound orders, active drains,
    /// and unique ids for loop sounds and chain pieces.
    pub loop_sounds: Vec<crate::sound::LoopOrder>,
    loop_sound_id: u64,
    pub weep_drains: Vec<crate::fight::WeeperDrain>,
    weep_piece_seq: u64,
    /// IceWorld Ice Dragon encounter (`fighting.md` 7c, Batch 6): how many
    /// heads have been cauterized with Flame Sword and one-time speech flags.
    pub dragon_cauterized_count: u32,
    pub dragon_cauterize_spoken: bool,
    pub dragon_regrow_spoken: bool,
    /// `checkSave` (`script-commands.md` rule 12l, Batch 7): true once the player saved in this session.
    pub saved_this_session: bool,
}

/// A placed `KQMonster` (M4 4a-2): monsters don't move or fight yet (M5);
/// for speech only their name, place and script.
#[derive(Debug, Clone, PartialEq)]
pub struct Monster {
    pub name: String,
    pub position: [f32; 3],
    pub script: Option<String>,
    /// Its goodbye and welcome-back lines (`conversation.md` rule 20).
    pub goodbye: Option<Tuple>,
    pub welcome_back: Option<Tuple>,
}


/// The scripts and the world they act on.
pub struct Active {
    pub scripts: Scripts,
    pub world: WorldState,
}

impl WorldState {
    pub fn now(&self) -> f64 {
        self.updates as f64 / crate::UPDATES_PER_SECOND
    }

    /// Restores the world clock (`setCurrentTime <seconds>` in `newWorld.cs`, `savefile.md` rule 39).
    pub fn set_current_time(&mut self, secs: f64) {
        self.updates = (secs.max(0.0) * crate::UPDATES_PER_SECOND).round() as u64;
    }

    /// `potions.md` rule 26 (M5 5g-6, 5g-9): where the characters are
    /// told Connor is: 100,000 below his place while Invisible runs, he is
    /// in the rope state (`ropeandhook.md` rule 29, M6 6a-6) or a cutscene
    /// has handsOff on.
    /// `potions.md` rules 31, 32: the reveal objects in the world now (a
    /// copy prepared for a script's `loadKQ` only once it came in; not
    /// one deleted). Batch 2 D-6: Dead City's `tileshow`.
    pub fn reveal_objects_here(&self) -> Vec<String> {
        self.reveal_objects.iter().filter(|n| self.known.contains(&n.to_ascii_lowercase()) && !self.deleted.contains(&n.to_ascii_lowercase())).cloned().collect()
    }

    pub fn connor_reported(&self) -> Option<[f32; 3]> {
        let p = self.connor_at?;
        Some(if self.connor_hidden_why().is_some() { [p[0], p[1], p[2] - crate::potions::HIDDEN_DROP] } else { p })
    }

    /// Why the characters are told Connor is far below (rule 26), if they
    /// are.
    pub fn connor_hidden_why(&self) -> Option<&'static str> {
        if self.connor_invisible() {
            Some("the Invisible potion")
        } else if self.connor_roping {
            // ropeandhook.md rule 29 (M6 6a-6).
            Some("the rope state")
        } else if self.connor_hands_off {
            Some("a cutscene (handsOff)")
        } else if self.connor_state == Some(crate::character::state_number::TALK) {
            // potions.md rule 26 (Q146): only his talk state, not remarks.
            Some("his talk state (a conversation)")
        } else {
            None
        }
    }

    /// Rule 26: logs each change of what the characters are told
    /// (`characters.log`), once per update.
    pub(crate) fn note_connor_report(&mut self) {
        let why = self.connor_hidden_why();
        if why == self.connor_hidden_logged {
            return;
        }
        self.connor_hidden_logged = why;
        let line = match why {
            Some(w) => format!("characters are told Connor is 100,000 below where he is: {w} (potions.md rule 26)"),
            None => "characters are told where Connor really is again (potions.md rule 26)".to_string(),
        };
        self.character_log.push(format!("update {}: Connor: {line}", self.updates));
        self.note(line);
    }

    /// The Invisible potion runs (rule 28: `KQConner::checkInvisible`).
    pub fn connor_invisible(&self) -> bool {
        self.potions.iter().any(|r| r.effect == crate::potions::Effect::Invisible)
    }

    /// A line about the fight (M5 5c): `fight.log`, `characters.log` and
    /// the current log.
    pub fn fight_note(&mut self, who: &str, line: impl AsRef<str>) {
        self.fight_log.push(format!("update {}: {who}: {}", self.updates, line.as_ref()));
        self.character_note(who, line);
    }

    /// A line about a character: the current log and `characters.log`.
    pub(crate) fn character_note(&mut self, who: &str, line: impl AsRef<str>) {
        let line = format!("{who}: {}", line.as_ref());
        self.character_log.push(format!("update {}: {line}", self.updates));
        self.note(line);
    }

    /// The character called `name` (not deleted): its index in `anims`.
    pub fn character_index(&self, name: &str) -> Option<usize> {
        self.anims.iter().position(|a| !a.gone && a.character.is_some() && a.player.name.eq_ignore_ascii_case(name))
    }

    /// Inserts one animated object or character into `self.anims`
    /// (shared by `Active::add_anims` and synchronous dormant `loadKQ`).
    pub(crate) fn push_anim(&mut self, mut a: AnimObject) {
        self.known.insert(a.player.name.to_ascii_lowercase());
        {
            let p = &a.player;
            let start_col = a.character.as_deref().map(|c| c.collision_type);
            self.start_states.insert(p.name.to_ascii_lowercase(), (p.movement_name().to_string(), p.base, start_col));
        }
        // fighting.md rule 2 (M5 5c-1): what it brings to the fight.
        // fighting.md rule 34 (M5 5c-9): holding a LongWeapon, doMode 1.
        let ranged = a.character.as_deref_mut().is_some_and(|c| {
            let r = c.fight.as_ref().is_some_and(|f| f.ranged());
            if let (true, Some(ai)) = (r, c.ai.as_mut()) {
                ai.settings.do_mode = 1;
            }
            r
        });
        // fighting.md rule 3 (M5 5c-10): the combat level on entry.
        let factor = self.combat_level;
        let scaled = a.character.as_deref_mut().and_then(|c| c.fight.as_mut()).filter(|f| f.combat_scaled).map(|f| f.apply_combat_level(factor));
        if let Some(f) = a.character.as_deref().and_then(|c| c.fight.as_ref()) {
            let mut line = format!("fights (rule 2): {}; from {}", f.settings.describe(), f.settings.from);
            line.push_str(&match scaled {
                Some(s) => format!("; {s}"),
                None => "; loaded while applyCombatLevel was off: not scaled (rule 3)".to_string(),
            });
            if ranged {
                line.push_str("; ranged: doMode 1 (rule 34)");
            }
            let name = a.player.name.clone();
            self.anims.push(a);
            self.fight_note(&name, line);
            return;
        }
        self.anims.push(a);
    }

    pub fn note(&mut self, line: impl AsRef<str>) {
        let line = format!("update {}: {}", self.updates, line.as_ref());
        if self.in_trap {
            self.trap_log.push(line);
        } else {
            self.log.push(line);
        }
    }

    /// A line about items: `items.log` and the current log.
    /// A line about the rope (M6 6a): `rope.log` and the current log.
    pub fn rope_note(&mut self, line: impl AsRef<str>) {
        self.rope_log.push(format!("update {}: {}", self.updates, line.as_ref()));
        self.note(line);
    }

    /// Connor carries an item of category `Rope` (`ropeandhook.md` rule
    /// 4): its object's name.
    pub fn connor_rope(&self) -> Option<String> {
        self.items.objects.iter().filter(|o| o.carried_by(CONNOR)).find(|o| self.items.kind(&o.kind).is_some_and(|t| t.category == crate::rope::ROPE_CATEGORY)).map(|o| o.name.clone())
    }

    /// Rule 7: the hook icon for the status now (and rule 4: none without
    /// the rope; none while on the rope), each change logged.
    pub fn rope_icon_step(&mut self) {
        let wanted = self.rope.icon(self.connor_rope().is_some(), self.connor_on_rope);
        for line in crate::rope::sync_icon(&mut self.status_icons, wanted) {
            self.rope_note(format!("hook icon: {line}"));
        }
    }

    pub(crate) fn item_note(&mut self, line: impl AsRef<str>) {
        self.item_log.push(format!("update {}: {}", self.updates, line.as_ref()));
        self.note(line);
    }

    /// The animated object `name`: the live one when a deleted copy of
    /// the same name is still listed (Dead City's `tikip3.kq` loaded as
    /// `UniqueTikiName2` on every push), else the listed one.
    pub fn anim_index(&self, name: &str) -> Option<usize> {
        let same = |a: &AnimObject| a.player.name.eq_ignore_ascii_case(name);
        self.anims.iter().position(|a| !a.gone && same(a)).or_else(|| self.anims.iter().position(same))
    }

    /// The scripted object `name`, the live one first (as `anim_index`).
    pub fn object_index(&self, name: &str) -> Option<usize> {
        let same = |o: &ActiveObject| o.name().eq_ignore_ascii_case(name);
        self.objects.iter().position(|o| !o.gone && same(o)).or_else(|| self.objects.iter().position(same))
    }

    pub fn chest_index(&self, name: &str) -> Option<usize> {
        self.chests.iter().position(|c| c.chest.name.eq_ignore_ascii_case(name))
    }

    /// Makes a world item at `position` (z -1 / -2: floor / surface,
    /// `objects.md` Q17 rule 2) and returns its name.
    /// What Connor's inventory plays when an item of type `kind` goes in
    /// (items.md rule 7, Q61: every add, not placed in the world): a plain
    /// one-shot in group 0 (`sound.md` rule 42).
    pub(super) fn pickup_sound(&mut self, kind: &str) -> String {
        let sound = self.items.kind(kind).and_then(|t| t.pickup_sound.clone());
        if let Some(name) = &sound {
            self.sounds.push(Start::plain_one_shot(name, format!("pickup of {kind}")));
        }
        format!("pickup sound {}", sound.as_deref().unwrap_or("none"))
    }

    /// A `playsound` cue of an animated object at `position` (`sound.md`
    /// rule 35): a placed one-shot, 5,000 / 25,000, group 0. Returns what
    /// the log line says about it.
    pub(super) fn cue_sound(&mut self, what: &str, cue: &str, position: [f32; 3]) -> &'static str {
        let mut words = cue.split_whitespace();
        let first = words.next().unwrap_or("");
        // anim-scripts.md rule 7 (M5 5c-2): done by the player itself.
        if first.eq_ignore_ascii_case("interruptable") {
            return if words.next().and_then(|n| n.parse::<f64>().ok()).is_some_and(|n| n != 0.0) { "can be cut short from here, anim-scripts.md rule 7" } else { "can't be cut short from here, anim-scripts.md rule 7" };
        }
        if !first.eq_ignore_ascii_case("playsound") {
            return "cue action not done";
        }
        match words.next() {
            Some(name) => {
                self.sounds.push(Start::placed_one_shot(name, position, format!("{what} cue")));
                "sound started"
            }
            None => "playsound without a file name; nothing",
        }
    }

    /// From `p` to the nearest point of object `name`'s box (`click.rs`),
    /// for the rock click (U-9c): objects, doors, chests, buildings'
    /// clickables, characters; `None` without a box.
    pub(crate) fn box_distance(&self, name: &str, p: [f32; 3]) -> Option<f32> {
        use crate::click::distance_to_box;
        if let Some(i) = self.object_index(name) {
            let o = &self.objects[i];
            return o.bounds.map(|(min, max)| distance_to_box(p, &o.player.placement(), min, max));
        }
        if let Some(i) = self.door_index(name) {
            let d = &self.doors[i];
            return d.bounds.map(|(min, max)| distance_to_box(p, &d.door.placement(), min, max));
        }
        if let Some(i) = self.chest_index(name) {
            let c = &self.chests[i];
            return c.bounds.map(|(min, max)| distance_to_box(p, &c.chest.placement(), min, max));
        }
        if let Some(j) = self.character_index(name) {
            let a = &self.anims[j];
            return a.character.as_ref()?.bounds.map(|(min, max)| distance_to_box(p, &a.player.placement(), min, max));
        }
        if let Some(i) = self.river_control_index(name) {
            let r = &self.river_controls[i];
            return (!r.gone).then(|| distance_to_box(p, &r.placement, r.min, r.max));
        }
        self.live_clickable(name).map(|i| &self.clickables[i]).map(|c| distance_to_box(p, &c.placement, c.min, c.max))
    }

    pub fn river_control_index(&self, name: &str) -> Option<usize> {
        self.river_controls.iter().position(|r| r.name.eq_ignore_ascii_case(name))
    }

    /// Names of `RiverControl` boxes whose `rustedOne` switch is set (U-10).
    pub fn rusted_rivers(&self) -> Vec<String> {
        self.river_controls.iter().filter(|r| r.rusted_one).map(|r| r.name.clone()).collect()
    }

    pub(crate) fn next_loop_sound_id(&mut self) -> u64 {
        self.loop_sound_id += 1;
        self.loop_sound_id
    }

    pub(crate) fn next_weep_piece_name(&mut self) -> String {
        self.weep_piece_seq += 1;
        format!("weep_suck_{}", self.weep_piece_seq)
    }

    pub(super) fn resolve_world_position(&mut self, mut position: [f32; 3], at: &str) -> [f32; 3] {
        if position[2] == -1.0 || position[2] == -2.0 {
            let floor = position[2] == -1.0;
            match self.heights.as_ref().and_then(|h| h(position[0], position[1], floor)) {
                Some(z) => position[2] = z,
                None => self.note(format!("{at}: z {} at ({:.0}, {:.0}): no ground height known; kept", position[2], position[0], position[1])),
            }
        }
        position
    }

    pub(super) fn make_world_item(&mut self, kind: &str, quantity: i64, position: [f32; 3], angles: [f32; 3], at: &str) -> Result<String, String> {
        let position = self.resolve_world_position(position, at);
        let name = self.items.make(kind, quantity, Place::World { position, angles })?.name.clone();
        self.known.insert(name.to_ascii_lowercase());
        self.item_placed_in_traps(&name, at);
        Ok(name)
    }

    pub fn door_index(&self, name: &str) -> Option<usize> {
        self.doors.iter().position(|d| d.door.name.eq_ignore_ascii_case(name))
    }

    pub fn trap_index(&self, name: &str) -> Option<usize> {
        self.traps.iter().position(|t| t.settings.name.eq_ignore_ascii_case(name))
    }

    /// Exact, case-sensitive lookup of a live `KQTrap` (`script-commands.md`
    /// rule 12o, `traps.md` rule 8c, Q213).
    pub fn trap_index_exact(&self, name: &str) -> Option<usize> {
        self.traps.iter().position(|t| !t.gone && t.settings.name == name)
    }

    /// The current `colliderType` of a door, chest, scripted object or
    /// clickable object.
    /// The box object `name`: the live one when a deleted copy of the
    /// same name is still listed (Dead City's second `paddle2`), else the
    /// listed one.
    pub(crate) fn live_clickable(&self, name: &str) -> Option<usize> {
        let same = |c: &Clickable| c.name.eq_ignore_ascii_case(name);
        self.clickables.iter().position(|c| !c.gone && same(c)).or_else(|| self.clickables.iter().position(same))
    }

    pub fn collision_type_of(&self, name: &str) -> Option<u32> {
        if let Some(i) = self.object_index(name) {
            return Some(self.objects[i].collision_type);
        }
        if let Some(i) = self.door_index(name) {
            return Some(self.doors[i].collision_type);
        }
        if let Some(i) = self.chest_index(name) {
            return Some(self.chests[i].collision_type);
        }
        self.live_clickable(name).map(|i| self.clickables[i].collision_type)
    }

    /// The movement player of the door, chest or scripted object `name`
    /// (not deleted).
    pub(super) fn player_mut(&mut self, name: &str) -> Option<&mut NamedAnimPlayer> {
        if self.is_gone(name) {
            return None;
        }
        if let Some(i) = self.object_index(name) {
            return Some(&mut self.objects[i].player);
        }
        if let Some(i) = self.chest_index(name) {
            return Some(&mut self.chests[i].chest.player);
        }
        if let Some(i) = self.anim_index(name) {
            return Some(&mut self.anims[i].player);
        }
        let i = self.door_index(name)?;
        Some(&mut self.doors[i].door.player)
    }

    /// Whether any help popup (`doPopup` or F1 help book) is open (`interface.md` rules 55–56).
    pub fn help_open(&self) -> bool {
        self.help.is_open()
    }

}

impl Active {
    /// `vars`: the variables the start-up scripts left; `sources`: every
    /// `.cs` of the world (name, bytes); `known`: every loaded object's
    /// name.
    pub fn new(
        vars: Vars,
        doors: Vec<ActiveDoor>,
        clickables: Vec<Clickable>,
        known: impl IntoIterator<Item = String>,
        sources: impl IntoIterator<Item = (String, Vec<u8>)>,
    ) -> Self {
        let mut known: BTreeSet<String> = known.into_iter().map(|n| n.to_ascii_lowercase()).collect();
        known.extend(doors.iter().map(|d| d.door.name.to_ascii_lowercase()));
        known.extend(clickables.iter().map(|c| c.name.to_ascii_lowercase()));
        let sources = sources.into_iter().map(|(n, b)| (n.to_ascii_lowercase(), b)).collect();
        Active {
            scripts: Scripts::new(vars),
            world: WorldState {
                doors,
                chests: Vec::new(),
                objects: Vec::new(),
                anims: Vec::new(),
                traps: Vec::new(),
                hazers: Vec::new(),
                current_haze_distance: crate::hazer::DEFAULT_HAZE_DISTANCE,
                start_haze_distance: crate::hazer::DEFAULT_HAZE_DISTANCE,
                make_active_overrides: BTreeMap::new(),
                groups_near_overrides: BTreeMap::new(),
                groups_far_overrides: BTreeMap::new(),
                clickables,
                collision_overrides: BTreeMap::new(),
                custom_homes: BTreeMap::new(),
                accepts_overrides: BTreeMap::new(),
                pushed_places: BTreeMap::new(),
                still_movers: Vec::new(),
                buildings: Vec::new(),
                known,
                sources,
                queue: EventQueue::default(),
                updates: 0,
                log: Vec::new(),
                trap_log: Vec::new(),
                in_trap: false,
                requests: Vec::new(),
                items: Items::default(),
                item_log: Vec::new(),
                sounds: Vec::new(),
                music: Vec::new(),
                heights: None,
                vars_out: Vec::new(),
                accepts: BTreeMap::new(),
                end_loop_listeners: BTreeMap::new(),
                deleted: BTreeSet::new(),
                prior_gone: BTreeSet::new(),
                prior_kept_states: BTreeSet::new(),
                switched_off: BTreeSet::new(),
                connor_stats: None,
                tower_lines: Vec::new(),
                con_collision: Default::default(),
                con_touch_times: BTreeMap::new(),
                connor_stats_events: 0,
                gui_orders: Vec::new(),
                potions: Vec::new(),
                status_icons: Default::default(),
                rope: Default::default(),
                connor_on_rope: false,
                connor_roping: false,
                rope_first_person_lock: false,
                rope_log: Vec::new(),
                map: None,
                map_marks: Default::default(),
                map_view: Default::default(),
                other_maps: BTreeMap::new(),
                map_item: None,
                map_log: Vec::new(),
                portals: BTreeMap::new(),
                connor_portal: None,
                portal_files: BTreeMap::new(),
                connor_in_temple4: false,
                solved_tile3: false,
                connor_flags: BTreeMap::new(),
                connor_hands_off: false,
                connor_translucency: None,
                connor_hidden_logged: None,
                reveal_objects: Vec::new(),
                pickup_experience: Vec::new(),
                helps_asked: BTreeSet::new(),
                help: crate::help::HelpState::default(),
                reveal_calls: Vec::new(),
                dithered: BTreeMap::new(),
                bmp_swaps: BTreeMap::new(),
                swamp_tiles: BTreeMap::new(),
                swamp_tile_hits: Vec::new(),
                item_voices: Vec::new(),
                hand: None,
                gold_persists: false,
                scroll_remark_at: None,
                stats: BTreeMap::new(),
                plain_hidden: BTreeMap::new(),
                dither_overrides: BTreeMap::new(),
                gravity_overrides: BTreeMap::new(),
                no_turn_overrides: BTreeMap::new(),
                alarm_spoken: BTreeSet::new(),
                last_surprise_at: None,
                start_health: BTreeMap::new(),
                dormant: BTreeMap::new(),
                loaded_dormant: BTreeMap::new(),
                emitter_templates: BTreeMap::new(),
                add_prototypes: BTreeMap::new(),
                came_in: Vec::new(),
                start_states: BTreeMap::new(),
                deleted_this_event: BTreeSet::new(),
                deleted_this_event_places: BTreeMap::new(),
                loading: BTreeSet::new(),
                held_for_load: Vec::new(),
                calls_out: Vec::new(),
                templates: BTreeMap::new(),
                first_person: false,
                first_person_locked: false,
                was_first_person: false,
                was_third_person: false,
                forced_first_person: false,
                connor_immunities: 0,
                alt_lightmaps: BTreeMap::new(),
                connor_jump: None,
                talk: Talk::default(),
                notify: BTreeMap::new(),
                connor_state: None,
                state_seen: BTreeMap::new(),
                script_rng: crate::emitter::Rng::new(0x5C41_9700),
                connor_can_turn: false,
                connor_at: None,
                camera_at: None,
                camera_angles: [0.0; 3],
                alt_anms: Default::default(),
                poison_sound_at: f64::NEG_INFINITY,
                rock_aim: None,
                connor_heading: 0.0,
                connor_react: (None, None),
                required_weapon_mode: (-1, None),
                on_fire: BTreeSet::new(),
                monsters: Vec::new(),
                dormant_monsters: Vec::new(),
                dormant_anims: BTreeMap::new(),
                characters_in_range: BTreeSet::new(),
                frozen: BTreeSet::new(),
                characters_solid: BTreeSet::new(),
                character_colliders: Vec::new(),
                character_box_colliders: Vec::new(),
                character_log: Vec::new(),
                fight_log: Vec::new(),
                active_list: Vec::new(),
                max_monsters: crate::character_ai::DEFAULT_MAX_MONSTERS,
                allow_shadows: true,
                allow_shadows_from_world: false,
                connor_move_key: false,
                connor_back_key: false,
                connor_fight: None,
                connor_dying: false,
                connor_tips: [false; 2],
                fight_rng: crate::emitter::Rng::new(0x5EED_F1647),
                weapon_ready: None,
                weapon_mode: crate::weapons::WeaponMode::None,
                last_away_ranged: false,
                weapon_requests: Vec::new(),
                movie_requests: Vec::new(),
                connor_projectile: None,
                connor_shoot_offset: [0.0; 3],
                weapon_swapped: false,
                combat_level: 1.0,
                ai_off: false,
                god_mode: false,
                corpses: Vec::new(),
                die_calls: Vec::new(),
                immune_calls: Vec::new(),
                hammer_calls: Vec::new(),
                hammers_back: Vec::new(),
                kill_tip: false,
                first_kill_remark: false,
                world_name: String::new(),
                flights: Vec::new(),
                laid_checks: Vec::new(),
                new_inv_item: None,
                projectiles: Default::default(),
                object_launchers: BTreeMap::new(),
                object_ouch_sounds: BTreeMap::new(),
                object_last_ouch: BTreeMap::new(),
                bolts: Vec::new(),
                bolts_shot: 0,
                bolt_die_calls: Vec::new(),
                dead_bolt_pos: None,
                rock_moves: Vec::new(),
                rock_landings: Vec::new(),
                character_trap_moves: Vec::new(),
                connor_was: None,
                conv_infos: Vec::new(),
                conversation: None,
                connor_leave: None,
                conversation_log: Vec::new(),
                connor_gestures: Vec::new(),
                river_controls: Vec::new(),
                river_dip: None,
                loop_sounds: Vec::new(),
                loop_sound_id: 0,
                weep_drains: Vec::new(),
                weep_piece_seq: 0,
                dragon_cauterized_count: 0,
                dragon_cauterize_spoken: false,
                dragon_regrow_spoken: false,
                saved_this_session: false,
            },
        }
    }

    /// Adds the world's chests (before [`Active::start`]).
    pub fn add_chests(&mut self, chests: impl IntoIterator<Item = ActiveChest>) {
        for c in chests {
            self.world.known.insert(c.chest.name.to_ascii_lowercase());
            self.world.chests.push(c);
        }
    }

    /// Adds the buildings (before [`Active::start`]), in the order the
    /// caller's [`ClickWalls`] uses.
    pub fn add_buildings(&mut self, buildings: impl IntoIterator<Item = ActiveBuilding>) {
        for b in buildings {
            self.world.known.insert(b.name.to_ascii_lowercase());
            self.world.buildings.push(b);
        }
    }

    /// Whether building `i` takes clicks now (bit 0x20, `clicking.md`
    /// rules 3-4; not while its collider is out, `object-lighting.md` rule
    /// 41).
    pub fn clickable_building(&self, i: usize) -> bool {
        self.world.buildings.get(i).is_some_and(|b| b.collision_type & CLICKABLE != 0 && !self.world.is_switched_off(&b.name))
    }

    /// The collider switch (`object-lighting.md` rule 41): `on` = `name`'s
    /// collider is in the collision world. Returns whether it changed.
    pub fn switch_collider(&mut self, name: &str, on: bool) -> bool {
        let key = name.to_ascii_lowercase();
        if on { self.world.switched_off.remove(&key) } else { self.world.switched_off.insert(key) }
    }

    pub(super) fn building_index(&self, name: &str) -> Option<usize> {
        self.world.buildings.iter().position(|b| b.name.eq_ignore_ascii_case(name))
    }

    /// The objects prepared for a script's `loadKQ` (3k-4): file name,
    /// object name and its script. Their names are not known to the
    /// scripts until loaded.
    /// K-2: the prototypes the loader prepared for the scripts'
    /// `KQMonster::add` (prototype name, file, script): never live, never
    /// known; each add copies one.
    pub fn set_add_prototypes(&mut self, list: impl IntoIterator<Item = (String, String, Option<String>)>) {
        for (proto, _, _) in list {
            let Some(live) = proto.strip_suffix(ADD_PROTOTYPE) else { continue };
            self.world.known.remove(&proto.to_ascii_lowercase());
            for a in self.world.anims.iter_mut().filter(|a| a.player.name.eq_ignore_ascii_case(&proto)) {
                a.gone = true;
            }
            self.world.add_prototypes.insert(live.to_ascii_lowercase(), proto);
        }
    }

    pub fn set_dormant(&mut self, files: impl IntoIterator<Item = (String, String, Option<String>)>) {
        for (file, name, script) in files {
            let live = self.world.anims.iter().any(|a| !a.gone && a.player.name.eq_ignore_ascii_case(&name))
                || self.world.objects.iter().any(|o| !o.gone && o.name().eq_ignore_ascii_case(&name))
                || self.world.doors.iter().any(|d| !d.gone && d.door.name.eq_ignore_ascii_case(&name))
                || self.world.chests.iter().any(|c| !c.gone && c.chest.name.eq_ignore_ascii_case(&name))
                || self.world.traps.iter().any(|t| !t.gone && t.settings.name.eq_ignore_ascii_case(&name))
                || self.world.clickables.iter().any(|c| !c.gone && c.name.eq_ignore_ascii_case(&name));
            if !live {
                self.world.known.remove(&name.to_ascii_lowercase());
            }
            self.world.dormant.insert(file.to_ascii_lowercase(), (name, script));
        }
    }

    /// Registers startup-loaded objects that scripts also target with
    /// `loadKQ` (e.g. Swamp's `weedsnd.kq` / `WeedGarbledSound`, deleted and
    /// reloaded by `weedtest.cs`). Call after restoring `prior_gone` so an
    /// object already deleted in a saved game is immediately ready to reload.
    pub fn set_reloadable_live(&mut self, files: impl IntoIterator<Item = (String, String, Option<String>)>) {
        for (file, name, script) in files {
            let file_key = file.to_ascii_lowercase();
            let lower = name.to_ascii_lowercase();
            self.world.loaded_dormant.insert(lower, (file_key.clone(), name.clone(), script.clone()));
            if self.world.is_deleted(&name) {
                self.world.dormant.entry(file_key).or_insert((name, script));
            }
        }
    }

    /// Connor's starting stats and level (`Connor.kq`).
    pub fn set_connor_stats(&mut self, c: ConnorStats) {
        self.world.connor_stats = Some(c);
    }

    /// An object's starting stats (its `stats=` line).
    pub fn set_stats(&mut self, name: &str, s: Stats) {
        let key = name.to_ascii_lowercase();
        self.world.start_health.insert(key.clone(), s.0[0]);
        self.world.stats.insert(key, s);
    }

    /// Registers animated objects and characters prepared for a script's
    /// `loadKQ` so they become live synchronously (`objects.md` rule 6).
    pub fn set_dormant_anims(&mut self, anims: impl IntoIterator<Item = AnimObject>) {
        for a in anims {
            self.world.dormant_anims.insert(a.player.name.to_ascii_lowercase(), a);
        }
    }

    /// Adds the other animated objects (3i-4), in the viewer's order.
    pub fn add_anims(&mut self, anims: impl IntoIterator<Item = AnimObject>) {
        for a in anims {
            self.world.push_anim(a);
        }
    }

    /// Adds the scripted objects (before [`Active::start`]).
    pub fn add_objects(&mut self, objects: impl IntoIterator<Item = ActiveObject>) {
        for o in objects {
            self.world.known.insert(o.name().to_ascii_lowercase());
            let p = &o.player;
            self.world.start_states.insert(p.name.to_ascii_lowercase(), (p.movement_name().to_string(), p.base, Some(o.collision_type)));
            self.world.objects.push(o);
        }
    }

    /// Adds the world's traps (before [`Active::start`]).
    pub fn add_traps(&mut self, traps: impl IntoIterator<Item = Trap>) {
        for t in traps {
            self.world.known.insert(t.settings.name.to_ascii_lowercase());
            self.world.traps.push(t);
        }
    }

    /// Adds Dead City's `RiverControl` boxes (before [`Active::start`]).
    pub fn add_river_controls(&mut self, controls: impl IntoIterator<Item = RiverControl>) {
        for r in controls {
            self.world.known.insert(r.name.to_ascii_lowercase());
            self.world.river_controls.push(r);
        }
    }

    /// Adds `KQHazer` proximity haze zones (`object-lighting.md` rules 23a–23e).
    pub fn add_hazers(&mut self, hazers: impl IntoIterator<Item = crate::hazer::Hazer>) {
        for h in hazers {
            self.world.known.insert(h.name.to_ascii_lowercase());
            self.world.hazers.push(h);
        }
    }

    /// Rule 22: each door's script gets `Init` as it enters the world.
    /// Every object's accept list is read first (`clicking.md` rule 21:
    /// before `Init`).
    pub fn start(&mut self) {
        let w = &self.world;
        let names: Vec<String> = (w.doors.iter().map(|d| d.door.name.clone()))
            .chain(w.objects.iter().map(|o| o.name().to_string()))
            .chain(w.clickables.iter().map(|c| c.name.clone()))
            .chain(w.buildings.iter().map(|b| b.name.clone()))
            .collect();
        for name in names {
            let a = self.world.accepts_entry(&name).clone();
            if a.all || !a.types.is_empty() {
                self.world.note(format!("{name} accepts {}", describe_accepts(&a)));
            }
        }
        for i in 0..self.world.doors.len() {
            self.call_door(i, &["Init"]);
        }
        // chests.md rule 6 (after the doors: our order).
        for i in 0..self.world.chests.len() {
            self.call_chest(i, &["Init"]);
        }
        // Scripted objects (Q64 stand-in; after the chests: our order).
        for i in 0..self.world.objects.len() {
            self.call_object(i, &["Init"]);
        }
        // One object, one script slot (anim-scripts.md rule 33): a
        // character's click box takes the script a start-up `setScript`
        // gave the character.
        let mut synced = Vec::new();
        for a in self.world.anims.iter().filter(|a| a.character.is_some() && a.script.is_some()) {
            if let Some(c) = self.world.clickables.iter_mut().find(|c| c.name.eq_ignore_ascii_case(&a.player.name) && c.script != a.script) {
                synced.push(format!("{}: its click box's script {:?} -> {:?} (the character's, set by setScript)", c.name, c.script, a.script));
                c.script = a.script.clone();
            }
        }
        for line in synced {
            self.world.note(line);
        }
        // Other scripted clickables (3f, Q64 c stand-in).
        for i in 0..self.world.clickables.len() {
            // A character a script loads later gets its Init then (loadKQ).
            if self.world.clickables[i].script.is_some() && !self.world.clickables[i].gone {
                self.call_clickable(i, &["Init"]);
            }
        }
        // anim-scripts.md rule 33 (Q154), clicking.md rule 21: characters
        // without a scripted click box and items with a script get `Init`
        // too (after the clickables: our order). A character's script set by
        // a start-up `setScript` is the one called (the original called its
        // type's `Init` first, then the new one's; no Daventry type script
        // does anything on `Init`).
        let mut more: Vec<(String, String)> = Vec::new();
        for a in self.world.anims.iter().filter(|a| a.character.is_some() && !a.gone) {
            let clicked = self.world.clickables.iter().any(|c| c.script.is_some() && c.name.eq_ignore_ascii_case(&a.player.name));
            if let (Some(s), false) = (&a.script, clicked) {
                more.push((s.clone(), a.player.name.clone()));
            }
        }
        for o in self.world.items.objects.iter().filter(|o| o.place != Place::Gone) {
            if let Some(s) = &o.script {
                more.push((s.clone(), o.name.clone()));
            }
        }
        for (script, name) in more {
            self.world.note(format!("script {script} {name} Init (anim-scripts.md rule 33)"));
            self.scripts.call(&script, &[name, "Init".into()], &mut self.world);
        }
        // traps.md rule 13 (after the doors, chests, objects: our order).
        for i in 0..self.world.traps.len() {
            // A trap a script loads later gets its Init then (loadKQ).
            if self.world.traps[i].gone {
                continue;
            }
            self.call_trap(i, &["Init"]);
            self.post_lookup(i, "the start");
        }
        // pushing.md rule 12b (B4-3): KQBoulder starts forced active,
        // unfreezes/advances 1 update, and queues KQCueEvent 50 at +0.5 s.
        let now = self.world.now();
        for i in 0..self.world.anims.len() {
            if self.world.anims[i].gone || self.world.anims[i].boulder.is_none() {
                continue;
            }
            let name = self.world.anims[i].player.name.clone();
            let pos = self.world.anims[i].player.base.position;
            if let Some(b) = self.world.anims[i].boulder.as_mut() {
                b.prev_pos = pos;
                b.forced_active = true;
                b.frozen = false;
            }
            self.world.frozen.remove(&name.to_ascii_lowercase());
            let _ = self.world.anims[i].player.advance(1.0 / crate::UPDATES_PER_SECOND as f32);
            let (phase, frame) = (self.world.anims[i].player.phase, self.world.anims[i].player.frame());
            self.world.requests.push(Request::MakeActive {
                name: name.clone(),
                on: true,
                at: "KQBoulder add (pushing.md rule 12b)".into(),
            });
            self.world.queue.send(now, 0.5, &name, "KQCueEvent", &["50".into()], "KQBoulder add (pushing.md rule 12b)");
            self.world.note(format!(
                "{name}: KQBoulder added: forced active, advanced 1 update to phase {phase:.4} frame {frame}, freezing on Cue 50 in 0.5 s (pushing.md rule 12b)"
            ));
        }
    }

    /// Lines for `items.log` since the last call.
    pub fn take_item_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.world.item_log)
    }

    /// Lines for the log since the last call.
    pub fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.world.log)
    }

    /// Lines for the trap log since the last call.
    pub fn take_trap_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.world.trap_log)
    }
}

/// The `dirX dirY dirZ` angles of a rotation, the reverse of
/// `kq8_data::objects::rotation` (y, then x, then z, row vectors): the
/// second row is (−cos x sin z, cos x cos z, sin x).
pub fn angles_of(r: &[[f32; 3]; 3]) -> [f32; 3] {
    let x = r[1][2].clamp(-1.0, 1.0).asin();
    let z = (-r[1][0]).atan2(r[1][1]);
    let y = (-r[0][2]).atan2(r[2][2]);
    [x, y, z]
}

/// A word read as C's `atof` (`camera.md` rule 4b, Q180): leading spaces
/// skipped, an optional sign, digits with an optional decimal point (a
/// leading `.` and a trailing one are fine) and an optional exponent;
/// reading stops at the first character that doesn't fit; no number at
/// the start gives 0. (C's `inf`, `nan` and hex forms: not read, ours.)
pub fn c_atof(word: &str) -> f64 {
    let s = word.trim_start().as_bytes();
    let mut i = 0;
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        i += 1;
    }
    let digits = |i: &mut usize| {
        let from = *i;
        while *i < s.len() && s[*i].is_ascii_digit() {
            *i += 1;
        }
        *i - from
    };
    let mut seen = digits(&mut i);
    if i < s.len() && s[i] == b'.' {
        i += 1;
        seen += digits(&mut i);
    }
    if seen == 0 {
        return 0.0;
    }
    let mantissa = i;
    if i < s.len() && (s[i] == b'e' || s[i] == b'E') {
        let mut j = i + 1;
        if j < s.len() && (s[j] == b'+' || s[j] == b'-') {
            j += 1;
        }
        if digits(&mut j) > 0 {
            i = j;
        }
    }
    let text = std::str::from_utf8(&s[..i]).unwrap_or("0");
    text.parse::<f64>().or_else(|_| std::str::from_utf8(&s[..mantissa]).unwrap_or("0").parse::<f64>()).unwrap_or(0.0)
}

