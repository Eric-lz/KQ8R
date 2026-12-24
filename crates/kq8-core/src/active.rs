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

use kq8_data::world_script::Vars;

use crate::chest::{Chest, ChestState};
use crate::click::{distance_to_box, ray_box, CLICKABLE};
use crate::collide::{pair_collides, BoxCollider, ColliderKind, Placement, CONNOR_MASK, CONNOR_TYPE};
use crate::door::{turn_degrees, Door, DoorState};
use crate::events::{EventQueue, Pending};
use crate::item::{Accepts, ItemObject, Items, Place};
use crate::music::MusicRequest;
use crate::named_anim::{NamedAnimPlayer, Request as AnimRequest, Started};
use crate::script::{looks_like_number, number_value, ScriptHost, Scripts};
use crate::sound::Start;
use crate::stats::{ConnorStats, Stats};
use crate::talk::{Finished, Speak, Talk, CONNOR, NOT_CLOSE_ENOUGH, TOO_FAR, WONT_WORK};
use kq8_data::msg::Tuple;
use crate::trap::{Trap, Visitor};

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
const MUSIC_TARGET: &str = "<KQMusic>";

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
const PADDLE_WEST_OF: f32 = 182_000.0;
/// Rule 11f: the paddle's type after its push, and the pedestals put to
/// type 0.
const PADDLE_TYPE_AFTER: u32 = 0x21;
const PADDLE_PEDESTALS: [&str; 4] = ["Scary2", "Scary3", "Scary4", "Scary5"];
/// Rule 11d: Connor's turn is the paddle's ± this (the original's own
/// 1.5708, kept as given).
#[allow(clippy::approx_constant)]
const PADDLE_QUARTER: f32 = 1.5708;

/// What a script asked of Connor or the camera, for the caller to apply
/// (M3 step 3d-3). `at` is where in which script.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    /// `KQConner::setRun 0|1` (connor-movement.md rule 4).
    SetRun { run: bool, at: String },
    /// `KQCamera::setRange <min> <max>` (camera.md "Distance" rule 2),
    /// already checked: min < max.
    SetRange { min: f32, max: f32, at: String },
    /// `deleteObject` on a placed object (3f): hide it, drop its
    /// collision and view box.
    Delete { name: String, at: String },
    /// `setActiveCamera <n>` (`object-lighting.md` rule 42): the draw
    /// distance is measured from the camera (`true`) or Connor.
    ActiveCamera { camera: bool, at: String },
    /// `makeActive <name> <n>` (rule 42): `name` always near (`true`) or
    /// back to the distance test.
    MakeActive { name: String, on: bool, at: String },
    /// `KQMonster::setState Connor special <list>` (`anim-scripts.md`
    /// rule 16): the comma-separated items as written. `hold`: stay in
    /// `Special` holding the last frame until `ConnorWait` (U-11).
    ConnorSpecial { items: String, hold: bool, at: String },
    /// `KQMonster::preSpecial Connor` (`script-commands.md` rule 12b):
    /// marks Connor's playing movement interruptable and resets wanted to `"Stop"`.
    ConnorPreSpecial { at: String },
    /// `KQMandragorRoot` proximity knock-back (`fighting.md` 7b): pushes Connor
    /// horizontally away from the tree keeping Z, faces tree, plays `Special reactback`.
    ConnorRepel { position: [f32; 3], heading: f32, at: String },
    /// `setHaze <n>` (`object-lighting.md` rule 33a, Q161): the caller
    /// sets `hazeDistance` n and `visibleDistance` 1.5 n at once.
    /// `quiet`: continuous `KQHazer` ramp updates stay in detail logs only.
    SetHaze { haze: f32, at: String, quiet: bool },
    /// `terAnimSwitch <animator> [flag]` (`emitters.md` "`terAnimSwitch`",
    /// D-8a): the named ground animator swaps its cycles; `flag` = the
    /// second word read as a number, not 0 (ours, not the original's).
    TerAnimSwitch { name: String, flag: Option<bool>, at: String },
    /// `matchHeights minX minY maxX maxY frames` (`terrain.md`
    /// "`matchHeights`", D-8b): the five words as whole numbers.
    MatchHeights { words: [i64; 5], at: String },
    /// `tileExit 0|1` (`tile-puzzle.md` rule 21): the tile state's exit
    /// switch; with 1 Connor goes to Wait at once. Nothing outside it.
    TileExit { can_exit: bool, at: String },
    /// `KQMonster::setState Connor Tile` (`tile-puzzle.md` rule 7).
    ConnorTile { at: String },
    /// `KQMonster::setState Connor Tile2` (`tile-puzzle.md` rules 29–35).
    ConnorTile2 { at: String },
    /// `KQMonster::setState Connor Tile3` (`tile-puzzle.md` rules 43–46).
    ConnorTile3 { at: String },
    /// `KQMonster::setState Connor Scales` (`tile-puzzle.md` rule 23, U-8b).
    ConnorScales { at: String },
    /// `ThrowRock` (`ranged-weapons.md` 8a-8b, U-9c): toward `aim` (`None`:
    /// a script asked with no rock click before it).
    ConnorThrowRock { aim: Option<[f32; 3]>, at: String },
    /// `deadHallTeleport <from> <to>` (`tile-puzzle.md` rule 22): Connor
    /// and the camera moved by the two buildings' offset.
    HallTeleport { from: String, to: String, at: String },
    /// `KQMonster::setState Connor Wait` (`characters.md` rule 22, Q160):
    /// his walker enters Wait afresh and asks for `Stop`.
    ConnorWait { at: String },
    /// A script's `KQAnimPlayEvent <movement>` to Connor (`anim-scripts.md`
    /// rules 4-5): asked of his walker.
    ConnorAnim { movement: String, at: String },
    /// `KQMonster::setState Connor Choice <list>` (`characters.md` rules
    /// 1-5, Q155): the caller puts him into the Choice state at once and
    /// runs the list's script with `StartChoice`.
    ConnorChoice { list: crate::choice::ChoiceList, at: String },
    /// Connor straight to standing (M6 6e: after No to the Portal state's
    /// question).
    ConnorStandNow { at: String },
    /// A hit took health from Connor and he lives (`fighting.md` rule 29;
    /// M5 5c-4): he flinches if `roll_over` (*R* > 0.9 *D*), his movement
    /// can be cut short and his last flinch ended over 2 s ago, else his
    /// ouch sound plays (at most once a second). The caller decides: it
    /// has his movement.
    ConnorHurt { roll_over: bool, special: Option<String>, at: String, terrain: bool },
    /// Connor's health fell below 0 (rules 18, 29) or `KQMonster::setState Connor Die [Now]`
    /// (`script-commands.md` rule 12m): `now` skips the death animation.
    ConnorDies { kind: crate::fight::HitKind, now: bool, at: String },
    /// Switch first-person mode on (`true`) or off (`false`) (`first-person.md`, `camera.md` rules 7–8).
    SetFirstPersonMode { on: bool, at: String },
    /// `move <who> <flags> x y z rx ry rz` (`objects.md` "(d)") for
    /// Connor, the camera or a plain placed object: the caller moves it.
    Move { who: String, flags: u32, position: [f32; 3], turn: [f32; 3], at: String },
    /// `KQCamera::follow Connor|none|<object> [1]` (`camera.md` rule 1,
    /// "Camera flights and cuts"): `connor = true` follows Connor;
    /// `other = Some(name)` enables `aims` (and `places` unless `aim_only`);
    /// `none` turns both off.
    CameraFollow { connor: bool, other: Option<String>, aim_only: bool, at: String },
    /// The player swings and zooms the camera around `point` instead of
    /// Connor (`conversation.md` rule 14, the right button; M4 4e-5);
    /// `None`: around Connor again. `KQCamera::follow` ends it too.
    CameraAround { point: Option<[f32; 3]>, at: String },
    /// `ropeandhook.md` rule 9 (M6 6a-2): the camera goes to `spot` and
    /// looks at `aim` (no roll), as a `move KQCamera` does while it
    /// follows; Connor's first move after is not followed (Q147 c).
    RopeCamera { spot: [f32; 3], aim: [f32; 3], at: String },
    /// `handsOff 1|0` (Q89 a stand-in): the player's movement keys, Jump
    /// and clicks are ignored while on.
    HandsOff { on: bool, at: String },
    /// `loadKQ <file>` while playing (M3 3k-4, Q90 stand-in): the copy
    /// of `name` prepared at the start comes into the world.
    Load { file: String, name: String, at: String },
    /// `loadKQ` while playing made a new copy of a template (M5 5d-2):
    /// the viewer draws it there.
    Spawn { file: String, name: String, placement: Placement, at: String },
    /// K-2: `KQMonster::add`: the viewer copies prototype `prototype` (its
    /// player and character, kept there) as `name`, hands it to `anims`
    /// and draws it from the prototype's recipe.
    SpawnCharacter { prototype: String, name: String, at: String },
    /// `KQConner::walkTo` / `runTo` / `pointAndCue` (`anim-scripts.md`
    /// rules 24–25, M3 3l-2): a scripted walk or turn; a walk also
    /// switches `handsOff` on.
    ConnorAuto { auto: crate::connor_auto::AutoMove, at: String },
    /// `walkExit`: a scripted walk ends now, with its cue (rule 24).
    WalkExit { at: String },
    /// `KQConner::endJump` while Connor is in the Jump state
    /// (`anim-scripts.md` rule 28, M3 3m-1): the jump is finished as a
    /// crash finishes it (gravity on, steps 325, cut short), no state
    /// change.
    EndJump { at: String },
    /// `KQCamera::addCamLoc x y z [newlist]` (`camera.md` "Camera flights
    /// and cuts" rule 1, M3 3m-4): a spot for the camera's list.
    CamSpot { spot: [f32; 3], newlist: bool, at: String },
    /// `KQCamera::flyToCamLoc x y z [seconds [endRoll]]` (rule 4).
    CamFly { aim: [f32; 3], seconds: Option<f32>, end_roll: Option<f32>, at: String },
    /// `KQCamera::cutToCamLoc x y z [roll]` (rule 3).
    CamCut { aim: [f32; 3], roll: f32, at: String },
    /// `Clicking` turn (`clicking.md` rules 25–33, M4 4a-8): after
    /// a `ConnorAction` call Connor turns to face `target` (the clicked
    /// object's position) with the automatic turn, if his state allows it
    /// (rule 28). Queued after the script's own requests, so the caller
    /// looks at his state after those (rule 27).
    ClickTurn { name: String, target: [f32; 2], at: String },
    /// `allowShadows 0|1` (`characters.md` rule 36): world-wide shadow toggle.
    AllowShadows { allow: bool, at: String },
    /// `KQCamera::shake <seconds> <xMax> <xPeriod> <zMax> <zPeriod>` (`camera.md`).
    CamShake { seconds: f32, x_max: f32, x_period: f32, z_max: f32, z_period: f32, at: String },
    /// `useAlternateLightmap <interiorName> <0|1>` (`object-lighting.md` rule 12).
    UseAlternateLightmap { name: String, alt: bool, at: String },
    /// `KQObject::setGroupsActive3D[Far] <object> <flags>` (`script-commands.md` rule 12f).
    SetGroupsActive3D { name: String, far: bool, flags: u32, at: String },
    /// `KQPuzzleCommand <cmd>` to a `KQTerrainAnimator` (`emitters.md` `"KQPuzzleCommand"`).
    GroundAnimPuzzle { name: String, cmd: i32, at: String },
    /// `KQDragonHead` fire breath (`fighting.md` 7c) or runtime `loadKQ` of a `KQEmitter` (`lucfire.kq`).
    SpawnEmitter { file: String, follow: String, at: String },
    /// Stops and despawns a running runtime `KQEmitter` (`deleteObject lucfire`, T4-5).
    StopEmitter { name: String, at: String },
    /// `KQMonster::changeAnmFile <name> <file>` (`characters.md` rule 22,
    /// stand-in pending `Q214`): swap a character's `.anm` movement list.
    ChangeAnmFile { name: String, file: String, at: String },
    /// `KQPushTile` collider update (`pushing.md` 13b/13e, Batch 7): updates collider_type in viewer.
    CollisionType { name: String, collision_type: u32, at: String },
    /// `KQObject::setFootStepSound <obj> <int>` (`script-commands.md` rule 12i, Batch 7).
    SetFootStepSound { name: String, sound: i64, at: String },
    /// `KQCamera::setHeight2 <height>` (`script-commands.md` rule 12j, Batch 7).
    SetCameraHeight2 { height: f32, at: String },
    /// `KQCamera::setHeight <0|1>` (`script-commands.md` rule 12j, Batch 7).
    SetCameraHeight { use_alt: bool, at: String },
    /// `killGame` (`script-commands.md` rule 12l, Batch 7): clears running-game flag on Main Menu.
    KillGame { at: String },
    /// `doCredits` (`script-commands.md` rule 12l, Batch 7): opens Credits screen (after pending movie if playing).
    DoCredits { at: String },
}

/// A panel command of a script (`interface.md` rule 15, M4 4c-2).
#[derive(Debug, Clone, PartialEq)]
pub enum GuiOrder {
    /// `setLowerGui` / `setUpperGui` / `setMapGui` 0|1.
    Set { group: crate::panels::Group, on: bool, at: String },
    /// `getGuiStatus`.
    Status { at: String },
    /// A conversation starts (`true`) or ends (`interface.md` rule 16,
    /// `conversation.md` rules 2, 15; M4 4e-3).
    Conversation { start: bool, at: String },
}

/// A placement moved by `move` (`objects.md` "(d)", Q21): flags 1 and 3
/// add the position along the world axes, 0 and 2 set it; flags 2 and 3
/// add the turn, 0 and 1 set it. Adding turns is done only about Z (all
/// cases in the game); otherwise the turn stays, and the note says so.
pub fn moved_placement(p: Placement, flags: u32, position: [f32; 3], turn: [f32; 3]) -> (Placement, Option<&'static str>) {
    let position = if flags & 1 != 0 { std::array::from_fn(|k| p.position[k] + position[k]) } else { position };
    let (rotation, note) = if flags & 2 == 0 {
        (kq8_data::objects::rotation(turn), None)
    } else if turn == [0.0; 3] {
        (p.rotation, None)
    } else if turn[..2] == [0.0; 2] {
        // Row vectors: the old turn, then a turn about Z.
        let z = kq8_data::objects::rotation([0.0, 0.0, turn[2]]);
        (std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| p.rotation[i][k] * z[k][j]).sum())), None)
    } else {
        (p.rotation, Some("a relative turn not about Z: not applied (not traced)"))
    };
    (Placement { rotation, position }, note)
}

/// A door and what clicking and collision need to know about it.
#[derive(Debug, Clone)]
pub struct ActiveDoor {
    pub door: Door,
    /// `script=`, if any.
    pub script: Option<String>,
    /// Its `BOUNDS.KQ` box (own space); `None` = no box (never clicked,
    /// never collides).
    pub bounds: Option<([f32; 3], [f32; 3])>,
    /// `colliderType` now (scripts change it).
    pub collision_type: u32,
    pub collision_mask: u32,
    /// `acceptsInventory=<item type>`.
    pub accepts_inventory: Option<String>,
    /// `acceptAllItems=1`.
    pub accept_all_items: bool,
    /// `tooFarAwayAction` (default 0).
    pub too_far_away_action: i64,
    /// `doNotPointAt` set.
    pub do_not_point_at: bool,
    /// Deleted (`deleteObject`, 3g-5): no collider, not clicked, not drawn.
    pub gone: bool,
}

impl ActiveDoor {
    /// Its collision settings now (3j).
    pub fn kind(&self) -> ColliderKind {
        ColliderKind { collision_type: self.collision_type, collision_mask: self.collision_mask, ..Default::default() }
    }

    /// Its collider where it stands now (the box turns with the door);
    /// `None` once deleted.
    pub fn collider(&self) -> Option<BoxCollider> {
        let (min, max) = self.bounds.filter(|_| !self.gone)?;
        Some(BoxCollider { name: self.door.name.clone(), min, max, placement: self.door.placement(), kind: self.kind() })
    }

    /// Collides with Connor by the type and mask rule.
    pub fn collides_with_connor(&self) -> bool {
        self.bounds.is_some() && pair_collides(CONNOR_TYPE, CONNOR_MASK, self.collision_type, self.collision_mask)
    }
}

/// A chest and what clicking and collision need to know about it.
#[derive(Debug, Clone)]
pub struct ActiveChest {
    pub chest: Chest,
    pub script: Option<String>,
    /// Its `BOUNDS.KQ` box (own space); `None`: never clicked.
    pub bounds: Option<([f32; 3], [f32; 3])>,
    /// 0x8021 unless `colliderType` (chests.md rule 2); scripts change it.
    pub collision_type: u32,
    pub collision_mask: u32,
    /// `hidden=1` / `KQObject::setHidden`: not drawn, can't be clicked.
    pub hidden: bool,
    pub do_not_point_at: bool,
    /// Deleted (`deleteObject`, 3g-5).
    pub gone: bool,
}

impl ActiveChest {
    /// Its collision settings now (3j).
    pub fn kind(&self) -> ColliderKind {
        ColliderKind { collision_type: self.collision_type, collision_mask: self.collision_mask, ..Default::default() }
    }

    /// `None` once deleted.
    pub fn collider(&self) -> Option<BoxCollider> {
        let (min, max) = self.bounds.filter(|_| !self.gone)?;
        Some(BoxCollider { name: self.chest.name.clone(), min, max, placement: self.chest.placement(), kind: self.kind() })
    }

    pub fn collides_with_connor(&self) -> bool {
        self.bounds.is_some() && pair_collides(CONNOR_TYPE, CONNOR_MASK, self.collision_type, self.collision_mask)
    }
}

/// A clickable animated object with a script that is not a door, chest or
/// item (3e-5).
#[derive(Debug, Clone)]
pub struct ActiveObject {
    pub player: NamedAnimPlayer,
    pub script: Option<String>,
    pub bounds: Option<([f32; 3], [f32; 3])>,
    pub collision_type: u32,
    pub collision_mask: u32,
    pub accepts_inventory: Option<String>,
    pub accept_all_items: bool,
    pub too_far_away_action: i64,
    pub do_not_point_at: bool,
    pub hidden: bool,
    /// Deleted (`deleteObject`, 3f): never comes back.
    pub gone: bool,
    /// `setDeleteWhenDone <name> 1` on a `KQAnimOnce` (`anim-scripts.md`
    /// rules 11.3, 13): deleted when its movement ends.
    pub delete_when_done: bool,
}

impl ActiveObject {
    /// Its collision settings now (3j).
    pub fn kind(&self) -> ColliderKind {
        ColliderKind { collision_type: self.collision_type, collision_mask: self.collision_mask, ..Default::default() }
    }

    pub fn name(&self) -> &str {
        &self.player.name
    }

    pub fn collider(&self) -> Option<BoxCollider> {
        self.bounds.map(|(min, max)| BoxCollider { name: self.player.name.clone(), min, max, placement: self.player.placement(), kind: self.kind() })
    }

    pub fn collides_with_connor(&self) -> bool {
        self.bounds.is_some() && pair_collides(CONNOR_TYPE, CONNOR_MASK, self.collision_type, self.collision_mask)
    }
}

/// Any other animated object (M3 step 3i-4): the ones the viewer's
/// `anim_view` draws (`water`, the waterfall, torches, the windmill...).
/// Its movements follow `anim-scripts.md` rules 1–10 like the others;
/// clicking it is as before (a `Clickable` by the same name, if any).
#[derive(Debug, Clone)]
pub struct AnimObject {
    pub player: NamedAnimPlayer,
    /// `script=`: gets `EndLoop` and `Cue` when no clickable by that name
    /// has it.
    pub script: Option<String>,
    /// Deleted (`deleteObject`).
    pub gone: bool,
    /// A character's states (M4 4d-3, `characters.md`); `None` for other
    /// animated objects.
    pub character: Option<Box<crate::character::Character>>,
    /// `makeTranslucent` (characters.md rule 22): the see-through value a
    /// script set (256 = solid), for the viewer; `None` = as loaded.
    pub translucency: Option<f32>,
    /// `KQBoulder` rolling state (`pushing.md` rules 12a–12d); `None` for non-boulders.
    pub boulder: Option<BoulderState>,
    /// `KQLavaTile` cycling/locking state (`tile-puzzle.md` rule 42, Batch 5).
    pub lava_tile: Option<crate::lava_tile::LavaTileState>,
    /// `KQPushTile` sliding tile state (`pushing.md` rules 13a–13e, Batch 7).
    pub push_tile: Option<crate::push_tile::PushTile>,
}

/// Push-roll state for `classType=KQBoulder` (`pushing.md` rules 12a–12d).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoulderState {
    pub prev_pos: [f32; 3],
    pub forced_active: bool,
    /// Stays frozen after `KQCueEvent 50` even when draw-distance `FrozenNow` syncs `world.frozen`.
    pub frozen: bool,
}

/// What a kept world keeps of an animated or scripted object whose state
/// changed while Connor was there (`world-change.md` rules 12, 15; DESIGN
/// "kept worlds keep animated objects' state", K-1): put back into its
/// `.kq` values (`currAnimName`, `animPos`, its place, `colliderType`)
/// when it loads on a return.
#[derive(Debug, Clone, PartialEq)]
pub struct KeptState {
    pub name: String,
    /// The current movement's name.
    pub movement: String,
    /// Where in that movement, 0–1 (`animPos`).
    pub phase: f32,
    /// The waiting movement (`nextAnimName`), if any.
    pub waiting: Option<String>,
    pub placement: Placement,
    /// Scripted objects only (`objects`); animated objects' collision
    /// type is not tracked.
    pub collision_type: Option<u32>,
    /// Visibility override (`KQObject::setHidden` / `hidden=`).
    pub hidden: Option<bool>,
    /// True while a character is mid-death-animation (`f.dying.is_some()`),
    /// so loading restores its dying state and lets its `Die` script finish.
    pub dying: bool,
}

/// Saved/kept state of a `KQDoor` (`savefile.md` rule 25, M4 step 4h-2).
#[derive(Debug, Clone, PartialEq)]
pub struct KeptDoorState {
    pub name: String,
    pub state: DoorState,
    pub movement: String,
    pub phase: f32,
    pub waiting: Option<String>,
    pub placement: Placement,
    pub collision_type: u32,
}

/// Saved/kept state of a `KQChest` (`savefile.md` rule 26, M4 step 4h-2).
#[derive(Debug, Clone, PartialEq)]
pub struct KeptChestState {
    pub name: String,
    pub state: ChestState,
    pub remembered: Option<String>,
    pub movement: String,
    pub phase: f32,
    pub waiting: Option<String>,
    pub placement: Placement,
    pub hidden: bool,
    pub collision_type: u32,
}

/// A `KQCueEvent`'s script arguments (`doors.md` rule 23): `Cue`, its first
/// two numbers, and the third only if it is not zero. A word there (the
/// movement name of a `getEndLoop` relay, `clicking.md` rule 21) counts as
/// not zero.
/// `connor-collision.md` rule 10: a touch in the same direction runs the
/// script again only after more than this many seconds.
pub const CON_TOUCH_REPEAT: f64 = 0.2;

/// `connor-collision.md` rule 9: the direction number of a touch's
/// surface direction: 1 any upward part, 6 any downward part; level: 2 or
/// 3 for x ≥ 0, 4 or 5 for x < 0 (3 / 5 when |x| < |y|). The original
/// bumps x = 0 from 3 / 5 to 4 / 6; that quirk is not copied ("Do not
/// reproduce": only 1 is tested by any script).
pub fn direction_number(n: [f32; 3]) -> usize {
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    let [x, y, z] = if len > 0.0 { n.map(|v| v / len) } else { n };
    if z > 0.0 {
        1
    } else if z < 0.0 {
        6
    } else if x >= 0.0 {
        if x.abs() < y.abs() { 3 } else { 2 }
    } else if x.abs() < y.abs() {
        5
    } else {
        4
    }
}

fn cue_args(data: &[String]) -> Vec<String> {
    let n = |k: usize| data.get(k).cloned().unwrap_or_else(|| "0".into());
    let mut args = vec!["Cue".to_string(), n(0), n(1)];
    if let Some(v) = data.get(2).filter(|v| !looks_like_number(v) || number_value(v) != 0.0) {
        args.push(v.clone());
    }
    args
}

/// `KQAnimPlayEvent <movement>` to an object's player (`anim-scripts.md`
/// rule 4), and its log line.
fn anim_request(player: &mut NamedAnimPlayer, data: &[String], what: &str, from: &str) -> String {
    let Some(m) = data.first() else {
        return format!("KQAnimPlayEvent to {what}{from}: no movement named; nothing");
    };
    let before = format!("current '{}' phase {:.4}", player.movement_name(), player.phase);
    let outcome = match player.request(m) {
        AnimRequest::AtOnce(s) => format!("starts at once: {}", s.describe(&player.movements)),
        AnimRequest::Waiting => "waiting (the running movement can't be cut short; starts when it ends)".to_string(),
        AnimRequest::WaitingForever => "waiting forever (rule 6: a stopped movement that can't be cut short never ends)".to_string(),
        AnimRequest::Transition(t) => format!("transition '{}' chosen: waits for phase {} of '{}', then '{}' at {} (rule 4.2)", t.via, t.from, player.movement_name(), t.to, t.to_phase),
    };
    format!("KQAnimPlayEvent {m} to {what}{from}: {before}: {outcome}")
}

/// The line for a waiting movement that started in an update (rules 3, 8).
fn started_line(what: &str, s: &Started, movements: &[crate::door::DoorMovement], why: &str) -> String {
    format!("{what}: waiting movement starts ({why}): {}", s.describe(movements))
}

/// A building (`KQInterior`) as a click target (`clicking.md` rules 3, 4,
/// 10, 12). Its solid space is tested by the caller ([`ClickWalls`]).
#[derive(Debug, Clone)]
pub struct ActiveBuilding {
    pub name: String,
    /// `colliderType`, default 0x28 (clickable); 136 = not clickable.
    pub collision_type: u32,
    pub script: Option<String>,
    pub accepts_inventory: Option<String>,
    pub accept_all_items: bool,
    /// Default **1** for buildings (rule 10; other objects 0).
    pub too_far_away_action: i64,
    /// `doNotPointAt=1`: no turn after a click (`clicking.md` rule 36, Q105
    /// c; M4 4c-5).
    pub do_not_point_at: bool,
    /// Its `.dig` header box, in its own axes, and its placement: reach is
    /// measured to this box in the building's own axes (`clicking.md`
    /// rule 9, Q75; M1 7i).
    pub bounds: ([f32; 3], [f32; 3]),
    pub placement: Placement,
}

/// A building's `tooFarAwayAction` when its file gives none (`clicking.md`
/// rule 10).
pub const BUILDING_TOO_FAR_AWAY_ACTION: i64 = 1;

/// How far the click line reaches. `clicking.md` rule 1: a fixed length
/// from the camera's view, which setting is not identified (open question
/// 1); our stand-in: far beyond any world.
pub const CLICK_LINE_LENGTH: f32 = 1_000_000.0;

/// The clickable buildings' solid space, for the click line (the BSP line
/// test the camera uses, `clicking.md` rule 2). The caller tests only the
/// buildings whose type has bit 0x20 ([`Active::clickable_building`]).
pub trait ClickWalls {
    /// The nearest clickable building the line from `from` to `to` enters:
    /// its name and the distance from `from`.
    fn first_hit(&self, from: [f32; 3], to: [f32; 3]) -> Option<(String, f32)>;
}

/// What decides a click's script call (`doors.md` rules 12-14): the
/// object's name (for its accept list, `clicking.md` rules 13-18) and its
/// `tooFarAwayAction`.
struct ClickRules<'a> {
    name: &'a str,
    too_far_away_action: i64,
}

/// An accept list for the log.
fn describe_accepts(a: &Accepts) -> String {
    match (a.all, a.types.is_empty()) {
        (true, _) => "everything".into(),
        (false, true) => "nothing".into(),
        (false, false) => a.types.join(","),
    }
}

/// A file a script may load while playing (M5 5d-2; `objects.md` "Where
/// a world's objects come from" rules 2, 6): what the viewer read from it
/// at the start, to make new copies of.
#[derive(Debug, Clone)]
pub struct Template {
    /// Its section name (kept with `same` or no name word).
    pub name: String,
    pub script: Option<String>,
    /// The file's own place (used when the line gives none).
    pub placement: Placement,
    pub kind: TemplateKind,
    /// Its file's `dithered=` (`objects.md` "Dithered objects" rule 8:
    /// applied when a copy is added to the world).
    pub dithered: u8,
    /// Its file's `classType` (a still copy's class: Dead City's
    /// `paddle2` is a `KQPaddleObject`, `pushing.md` rule 11a).
    pub class: String,
}

#[derive(Debug, Clone)]
pub enum TemplateKind {
    /// An animated object (`KQAnimOnce`, `KQAnimObject`): its player.
    Anim(Box<NamedAnimPlayer>),
    /// A still model: its `BOUNDS.KQ` box, if any, and collision type.
    Still { bounds: Option<([f32; 3], [f32; 3])>, collision_type: u32 },
    /// A trigger box (`KQTrap`) loaded at runtime (`temple4`'s `firetrap.0..3`).
    Trap(Box<crate::trap::TrapSettings>),
}

/// Any other object that can be clicked: never moves in this step.
#[derive(Debug, Clone)]
pub struct Clickable {
    pub name: String,
    pub class: String,
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub placement: Placement,
    pub collision_type: u32,
    /// `script=` (3f): clicking it runs `ConnorAction`.
    pub script: Option<String>,
    pub accepts_inventory: Option<String>,
    pub accept_all_items: bool,
    pub too_far_away_action: i64,
    pub do_not_point_at: bool,
    /// Deleted (`deleteObject`, 3f).
    pub gone: bool,
}

impl Clickable {
    /// A clickable object with no script and the default click keys.
    pub fn plain(name: &str, class: &str, min: [f32; 3], max: [f32; 3], placement: Placement, collision_type: u32) -> Self {
        Clickable {
            name: name.into(),
            class: class.into(),
            min,
            max,
            placement,
            collision_type,
            script: None,
            accepts_inventory: None,
            accept_all_items: false,
            too_far_away_action: 0,
            do_not_point_at: false,
            gone: false,
        }
    }
}

/// An inventory item in Connor's hand (only a test option sets one; no
/// inventory yet).
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// The item object's name (`$3`).
    pub object: String,
    /// Its type name, e.g. `INVITEM_KeepKey` (`$4`).
    pub kind: String,
}

/// What a click led to.
#[derive(Debug, Clone, PartialEq)]
pub enum ClickResult {
    /// No such object, or it is not clickable.
    Nothing,
    /// A clickable object that is not a door: logged only (doors only in
    /// this step).
    NotADoor,
    /// The door's script ran with these arguments.
    Script(Vec<String>),
    /// Out of reach, `tooFarAwayAction` 0: Connor's remark, nothing sent.
    TooFar,
    /// The item is not accepted: Connor's remark, no script.
    Refused,
    /// A picked building with no script: the call is dropped, nothing
    /// happens, Connor doesn't turn (`clicking.md` rule 10).
    Swallowed,
    /// A world item went into Connor's inventory (items.md rule 7).
    PickedUp(String),
    /// A chest's own click steps ran (chests.md rules 7-9).
    Chest { before: ChestState, after: ChestState },
    /// Dead City's `RiverControl` started a river dip (`objects.md` "River controls").
    RiverDip,
}

/// Class name for Dead City's river-dipping boxes (`objects.md` U-10, Q193).
pub const RIVER_CONTROL_CLASS: &str = "RiverControl";
/// Default reach (`stretchDist`) and facing offset toward the river, units.
pub const RIVER_REACH: f32 = 1300.0;
/// Experience awarded the first time Connor dips at each river box.
pub const RIVER_EXP: i64 = 2000;
const RIVER_EMPTY: Tuple = Tuple { file: 2000, noun: 13, verb: 14, case: 0, seq: 1 };
const RIVER_PART1: Tuple = Tuple { file: 2000, noun: 8, verb: 7, case: 16, seq: 1 };
const RIVER_PART2: Tuple = Tuple { file: 2000, noun: 8, verb: 7, case: 16, seq: 2 };

/// One invisible `RiverControl` box (`objects.md` rules 1–6, U-10).
#[derive(Debug, Clone)]
pub struct RiverControl {
    pub name: String,
    pub placement: Placement,
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub stretch_dist: f32,
    pub accepts_inventory: Option<String>,
    /// `rustedOne`: already gave +2,000 XP (persisted across world changes).
    pub rusted_one: bool,
    pub gone: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum RiverStage {
    WaitingPart1,
    WaitingSpecial { special_at: f64, part2_at: f64 },
    WaitingPart2 { part2_at: f64 },
    WaitingOut,
}

#[derive(Debug, Clone)]
struct RiverDip {
    river: usize,
    item_object: String,
    is_lock: bool,
    stage: RiverStage,
    was_fp: bool,
}

/// What the click line picked (M3 step 3g-2, `clicking.md` rules 1-8).
#[derive(Debug, Clone, PartialEq)]
pub enum Pick {
    /// The nearest clickable box, `t` units along the line.
    Seen { name: String, t: f32 },
    /// A clickable building's wall, floor or ceiling, `t` units along the
    /// line, nearer than any clickable box; `behind`: the box it hides.
    Building { name: String, t: f32, behind: Option<(String, f32)> },
    /// Nothing clickable on the line.
    Nothing,
}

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
    pub clickables: Vec<Clickable>,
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
    pub(crate) end_loop_listeners: BTreeMap<String, String>,
    /// Every deleted object, lower case (`deleteObject`, 3g-5): events to
    /// it are dropped.
    pub(crate) deleted: BTreeSet<String>,
    /// Lower-case names already gone when this world loaded from a kept world
    /// or saved game, so re-saving continues skipping them (`world-change.md` rule 12).
    pub prior_gone: BTreeSet<String>,
    /// `KQObject::setHidden` on other placed objects (3k-2), by
    /// lower-case name: overrides their file's `hidden=`.
    pub plain_hidden: BTreeMap<String, bool>,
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
    notify: BTreeMap<String, Vec<String>>,
    /// Connor can turn to face a listener now: he is in Wait or Move
    /// (`talking.md` rule 7). Set by the caller before scripts run.
    pub connor_can_turn: bool,
    /// Where Connor stands, set by the caller before scripts run.
    pub connor_at: Option<[f32; 3]>,
    /// Where the camera is, set by the caller before scripts run (U-2:
    /// the tower skeleton's greeting remembers it).
    pub camera_at: Option<[f32; 3]>,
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

impl WorldState {
    /// The objects that have left this world (M6 6e-8, `world-change.md`
    /// rule 12: deleted objects are not in the kept world): deleted ones,
    /// items carried by Connor or used up, characters dead or gone. Lower
    /// case. On a return they are not loaded again.
    pub fn gone_names(&self) -> Vec<String> {
        let mut out: BTreeSet<String> = self.deleted.union(&self.prior_gone).cloned().collect();
        for o in &self.items.objects {
            if o.carried_by(crate::talk::CONNOR) || matches!(o.place, crate::item::Place::Gone) {
                out.insert(o.name.to_ascii_lowercase());
            }
        }
        for a in &self.anims {
            if a.gone {
                out.insert(a.player.name.to_ascii_lowercase());
            }
        }
        out.into_iter().collect()
    }

    /// The animated (not characters) and scripted objects still here whose
    /// movement, place or collision type changed since they were added
    /// (K-1, `world-change.md` rule 12). **Ours:** unchanged ones are
    /// left out (the original keeps every object): they load as on a
    /// first visit.
    pub fn kept_states(&self) -> Vec<KeptState> {
        let anims = self.anims.iter().filter(|a| !a.gone).map(|a| {
            let dying = a.character.as_deref().and_then(|c| c.fight.as_ref()).is_some_and(|f| f.dying.is_some());
            (&a.player, None, true, dying)
        });
        let objects = self.objects.iter().filter(|o| !o.gone).map(|o| (&o.player, Some(o.collision_type), false, false));
        anims
            .chain(objects)
            .filter(|(p, collision_type, _, dying)| {
                let key = p.name.to_ascii_lowercase();
                *dying
                    || self.prior_kept_states.contains(&key)
                    || self.plain_hidden.contains_key(&key)
                    || self.start_states.get(&key).is_some_and(|(movement, placement, start_type)| {
                        !p.movement_name().eq_ignore_ascii_case(movement) || p.base != *placement || collision_type != start_type
                    })
            })
            .map(|(p, collision_type, is_anim, dying)| {
                let key = p.name.to_ascii_lowercase();
                let hidden = if is_anim {
                    self.plain_hidden.get(&key).copied()
                } else {
                    self.objects.iter().find(|o| !o.gone && o.player.name.eq_ignore_ascii_case(&p.name)).map(|o| o.hidden)
                };
                KeptState {
                    name: p.name.clone(),
                    movement: p.movement_name().to_string(),
                    phase: p.phase,
                    waiting: p.waiting.clone(),
                    placement: p.base,
                    collision_type,
                    hidden,
                    dying,
                }
            })
            .collect()
    }

    /// Restores a character saved mid-death-animation so it finishes its die
    /// movement and runs its `Die` script (skipping `KQDragonHead`, which uses
    /// [`Self::restore_dragon_heads`]).
    pub fn restore_dying_character(&mut self, name: &str, movement: &str, phase: f32) {
        let Some(i) = self.anims.iter().position(|a| !a.gone && a.player.name.eq_ignore_ascii_case(name)) else {
            return;
        };
        let a = &mut self.anims[i];
        let Some(c) = a.character.as_deref_mut() else {
            return;
        };
        if c.dragon_head.is_some() {
            return;
        }
        c.state = crate::character::State::Die;
        c.gravity = false;
        c.collision_type = 0;
        c.collision_mask = 0;
        c.turn_to = None;
        c.special_hold = false;
        if let Some(ai) = c.ai.as_mut() {
            ai.active = false;
            ai.alarmed = false;
            ai.hunting = false;
            ai.on_way_home = false;
        }
        if let Some(f) = c.fight.as_mut() {
            f.stats.0[0] = 0;
            f.dying = Some(Some(movement.to_string()));
            f.flinching = None;
        }
        a.player.start_at_phase_with_speed(movement, phase, 1.0);
        a.player.started_this_update = false;
        let dead_name = a.player.name.clone();
        self.active_list.retain(|n| !n.eq_ignore_ascii_case(&dead_name));
    }

    /// The prepared files a script's `loadKQ` brought into this world
    /// while playing whose object is still here, in the order they came
    /// (M6 6e-8, `world-change.md` rules 12, 14.5: kept with the world and
    /// loaded again on a return; Daventry's `waterfa2.kq` from `bricks.cs`).
    /// Lower-case file names.
    pub fn came_in_files(&self) -> Vec<String> {
        let gone: BTreeSet<String> = self.gone_names().into_iter().collect();
        self.came_in.iter().filter(|(_, name)| !gone.contains(&name.to_ascii_lowercase())).map(|(file, _)| file.clone()).collect()
    }

    /// Seeds runtime-loaded `loadKQ` `(file, object_name)` pairs restored from a
    /// kept world or saved game so re-saving preserves `came_in`.
    pub fn seed_came_in(&mut self, pairs: impl IntoIterator<Item = (String, String)>) {
        for (file, name) in pairs {
            let entry = if file.contains(char::is_whitespace) { file } else { file.to_ascii_lowercase() };
            self.came_in.push((entry, name));
        }
    }

    pub fn now(&self) -> f64 {
        self.updates as f64 / crate::UPDATES_PER_SECOND
    }

    /// Restores the world clock (`setCurrentTime <seconds>` in `newWorld.cs`, `savefile.md` rule 39).
    pub fn set_current_time(&mut self, secs: f64) {
        self.updates = (secs.max(0.0) * crate::UPDATES_PER_SECOND).round() as u64;
    }

    /// Current door states for save/kept-world snapshots (`savefile.md` rule 25).
    pub fn kept_doors(&self) -> Vec<KeptDoorState> {
        self.doors
            .iter()
            .filter(|d| !d.gone)
            .map(|d| KeptDoorState {
                name: d.door.name.clone(),
                state: d.door.state,
                movement: d.door.movement_name().to_string(),
                phase: d.door.player.phase,
                waiting: d.door.player.waiting.clone(),
                placement: d.door.player.base,
                collision_type: d.collision_type,
            })
            .collect()
    }

    /// Current chest states for save/kept-world snapshots (`savefile.md` rule 26).
    pub fn kept_chests(&self) -> Vec<KeptChestState> {
        self.chests
            .iter()
            .filter(|c| !c.gone)
            .map(|c| KeptChestState {
                name: c.chest.name.clone(),
                state: c.chest.state,
                remembered: c.chest.remembered.clone(),
                movement: c.chest.movement_name().to_string(),
                phase: c.chest.player.phase,
                waiting: c.chest.player.waiting.clone(),
                placement: c.chest.player.base,
                hidden: c.hidden,
                collision_type: c.collision_type,
            })
            .collect()
    }

    /// Barren `KQLavaTile` runtime states that differ from their untouched `stop`/hidden state (`tile-puzzle.md` rule 42).
    pub fn kept_lava_tiles(&self) -> Vec<crate::save_game::SavedLavaTile> {
        let mut out = Vec::new();
        for a in &self.anims {
            let Some(lt) = a.lava_tile else { continue };
            if a.gone {
                continue;
            }
            let lower = a.player.name.to_ascii_lowercase();
            let hidden = self.hidden_now(&a.player.name, true);
            let bmp = self.bmp_swaps.get(&lower).and_then(|v| v.first()).map(|(_, dst)| dst.clone());
            let speed = a.player.speed();
            let mv = a.player.movement_name().to_string();
            let untouched = lt.mode == 0
                && lt.active_count == 0
                && !lt.force_down
                && !lt.use_alt_anim
                && !lt.reversing
                && hidden
                && bmp.is_none()
                && mv.eq_ignore_ascii_case("stop")
                && (a.player.base.position[2] + 700.0).abs() <= 0.5;
            if untouched {
                continue;
            }
            out.push(crate::save_game::SavedLavaTile {
                name: a.player.name.clone(),
                mode: lt.mode,
                active_count: lt.active_count,
                force_down: lt.force_down,
                use_alt_anim: lt.use_alt_anim,
                reversing: lt.reversing,
                hidden,
                speed,
                bmp,
                movement: mv,
                phase: a.player.phase,
                placement: a.player.base,
            });
        }
        out
    }

    /// Restores Barren `KQLavaTile` runtime states, hidden flags, texture swaps, and placements (`tile-puzzle.md` rule 42).
    pub fn restore_lava_tiles(&mut self, tiles: &[crate::save_game::SavedLavaTile]) {
        let mut restored = 0usize;
        for t in tiles {
            let Some(i) = self.anim_index(&t.name).filter(|&i| !self.anims[i].gone && self.anims[i].lava_tile.is_some()) else {
                continue;
            };
            let canonical = self.anims[i].player.name.clone();
            let lower = canonical.to_ascii_lowercase();
            self.anims[i].lava_tile = Some(crate::lava_tile::LavaTileState {
                mode: t.mode,
                active_count: t.active_count,
                force_down: t.force_down,
                use_alt_anim: t.use_alt_anim,
                reversing: t.reversing,
            });
            self.plain_hidden.insert(lower.clone(), t.hidden);
            if let Some(bmp) = &t.bmp {
                self.bmp_swaps.insert(lower.clone(), vec![("lvtile01.bmp".to_string(), bmp.clone())]);
            }
            self.anims[i].player.base = t.placement;
            let default_speed = self.anims[i]
                .player
                .movements
                .iter()
                .find(|m| m.name.eq_ignore_ascii_case(&t.movement))
                .map_or(t.speed, |m| m.speed);
            // Stationary movements (stop/stopup/stop1/stopup1) have default speed 0.0 and
            // repeat=1 with loops_move_base=1; never let a stale override keep them playing.
            let effective_speed = if default_speed == 0.0 { 0.0 } else { t.speed };
            self.anims[i].player.start_at_phase_with_speed(&t.movement, t.phase, effective_speed);
            if (effective_speed - default_speed).abs() <= 1e-6 {
                self.anims[i].player.speed_override = None;
            }
            self.anims[i].player.started_this_update = false;
            if let Some(c) = self.clickables.iter_mut().find(|c| !c.gone && c.name.eq_ignore_ascii_case(&canonical)) {
                c.placement = t.placement;
            }
            restored += 1;
        }
        if restored > 0 {
            self.note(format!("restore: restored {restored} KQLavaTile state(s) (tile-puzzle.md rule 42)"));
        }
    }

    /// IceWorld `KQDragonHead` runtime states for save/kept-world snapshots (`fighting.md` 7c).
    pub fn kept_dragon_heads(&self) -> Vec<crate::save_game::SavedDragonHead> {
        let mut out = Vec::new();
        for a in &self.anims {
            if a.gone {
                continue;
            }
            let Some(c) = a.character.as_deref() else { continue };
            let Some(dh) = c.dragon_head.as_ref() else { continue };
            let health = c.fight.as_ref().map_or(dh.orig_health, |f| f.stats.0[0]);
            let dying = c.fight.as_ref().is_some_and(|f| f.dying.is_some());
            out.push(crate::save_game::SavedDragonHead {
                name: a.player.name.clone(),
                health,
                dying,
                cauterized: dh.cauterized,
                cut_pending: dh.cut_pending,
                regrow_at: dh.regrow_at,
                rebirthing: dh.rebirthing,
                movement: a.player.movement_name().to_string(),
                phase: a.player.phase,
            });
        }
        out
    }

    /// Restores IceWorld `KQDragonHead` states, cauterize counter, and non-cauterized regrowth (`fighting.md` 7c).
    pub fn restore_dragon_heads(
        &mut self,
        heads: &[crate::save_game::SavedDragonHead],
        cauterize_spoken: bool,
        regrow_spoken: bool,
    ) {
        self.dragon_cauterize_spoken = cauterize_spoken;
        self.dragon_regrow_spoken = regrow_spoken;
        self.dragon_cauterized_count = 0;
        let now = self.now();
        for s in heads {
            let Some(i) = self.anim_index(&s.name).filter(|&i| !self.anims[i].gone) else {
                continue;
            };
            let (name, regrow_scheduled) = {
                let a = &mut self.anims[i];
                let name = a.player.name.clone();
                let Some(c) = a.character.as_deref_mut() else { continue };
                let Some(dh) = c.dragon_head.as_mut() else { continue };
                dh.cauterized = s.cauterized;
                dh.cut_pending = false;
                dh.rebirthing = s.rebirthing;
                dh.regrow_at = s.regrow_at;
                if s.dying {
                    if let Some(f) = c.fight.as_mut() {
                        f.stats.0[0] = 0;
                        f.dying = Some(None);
                        f.flinching = None;
                    }
                    c.state = crate::character::State::Die;
                    c.gravity = false;
                    c.collision_type = 0;
                    c.collision_mask = 0;
                    c.turn_to = None;
                    c.special_hold = false;
                    if let Some(ai) = c.ai.as_mut() {
                        ai.active = false;
                        ai.alarmed = false;
                        ai.hunting = false;
                        ai.on_way_home = false;
                        a.player.base.position = ai.home;
                    }
                    if s.cauterized {
                        self.dragon_cauterized_count += 1;
                        a.player.start_at_phase_with_speed("synge", s.phase, 1.0);
                    } else {
                        if dh.regrow_at.is_none() {
                            dh.regrow_at = Some(now + f64::from(dh.dead_pause));
                        }
                        let anim = if s.rebirthing { "rebirth" } else { "lopt" };
                        a.player.start_at_phase_with_speed(anim, s.phase, 1.0);
                    }
                    a.player.started_this_update = false;
                } else {
                    if let Some(f) = c.fight.as_mut() {
                        f.stats.0[0] = s.health;
                        f.dying = None;
                    }
                    if s.rebirthing {
                        c.collision_type = 0;
                        c.collision_mask = 0;
                    }
                    a.player.start_at_phase_with_speed(&s.movement, s.phase, 1.0);
                    a.player.started_this_update = false;
                }
                (name, dh.regrow_at)
            };
            if s.dying {
                self.active_list.retain(|n| !n.eq_ignore_ascii_case(&name));
            }
            self.fight_note(
                &name,
                format!(
                    "restored KQDragonHead (fighting.md 7c): dying={} cauterized={} regrow_at={regrow_scheduled:?} rebirthing={} cauterized_count={}",
                    s.dying, s.cauterized, s.rebirthing, self.dragon_cauterized_count
                ),
            );
        }
    }

    /// All loose/dropped items currently in the world (`WorldInventory.kq`, `savefile.md` rule 16).
    pub fn world_items(&self) -> Vec<ItemObject> {
        self.items
            .objects
            .iter()
            .filter(|o| o.in_world())
            .cloned()
            .collect()
    }

    /// Pending timed events in `worldState.kq` string form (`savefile.md` rule 11).
    pub fn pending_event_strings(&self) -> Vec<String> {
        self.queue
            .pending()
            .iter()
            .map(crate::events::format_kq_event)
            .collect()
    }

    /// Re-queues saved `worldState.kq` event strings (`savefile.md` rule 11).
    pub fn restore_event_strings(&mut self, events: &[String]) {
        for raw in events {
            if let Some((due, target, kind, data)) = crate::events::parse_kq_event(raw) {
                self.queue
                    .push_raw(due, target, kind, data, "worldState.kq restore".into());
            }
        }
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

    /// `characters.md` rule 12 (M4 4d-9): the start-up runs before a
    /// character's first movement request (`why`), whatever its range.
    pub(crate) fn start_up_character(&mut self, i: usize, why: &str) {
        let now = self.now();
        let a = &mut self.anims[i];
        let Some(c) = a.character.as_mut() else { return };
        if let Some(line) = c.start_up(&mut a.player, now, why) {
            let name = a.player.name.clone();
            self.character_note(&name, line);
        }
    }

    /// Rule 12.2: each character's queued Wait, if due (after each pass
    /// over the event queue; whatever its range).
    fn characters_due(&mut self, now: f64) {
        for i in 0..self.anims.len() {
            if self.anims[i].gone {
                continue;
            }
            let a = &mut self.anims[i];
            let Some(c) = a.character.as_mut() else { continue };
            if let Some(line) = c.wait_due(&mut a.player, now) {
                let name = a.player.name.clone();
                self.character_note(&name, line);
            }
        }
    }

    /// `characters.md` rule 8 (M4 4d-6b-2): every character's mover, once
    /// per update after the characters' own update.
    ///
    /// M5 5a-3 (`character-movement.md` rules 6, 33–35, Q128): each
    /// character's move sees the terrain, the buildings (mask bit 0x8),
    /// and as obstacles the plain objects, the other characters (their
    /// cylinders where they stand now, while solid) and Connor whose type
    /// its mask covers in the bits of its own touch table; `colliderMask=0`
    /// sees nothing but the ground check.
    pub fn characters_gravity(&mut self, ground: &dyn crate::connor_mover::GroundLookup, buildings: &[crate::collide::BuildingCollider], objects: &[crate::collide::BoxCollider]) {
        use crate::collide::CylinderCollider;
        let now = self.now();
        // The objects each mask meets (most characters share 0x281F).
        let mut by_mask: BTreeMap<u32, Vec<crate::collide::BoxCollider>> = BTreeMap::new();
        for i in 0..self.anims.len() {
            if self.anims[i].gone {
                continue;
            }
            let Some(c) = self.anims[i].character.as_deref() else { continue };
            let (mask, hits_buildings) = (c.collision_mask, c.hits_buildings);
            let obstacle = |t: u32| mask & t & crate::character::OWN_TOUCH_OBSTACLES != 0;
            let objs = by_mask.entry(mask).or_insert_with(|| objects.iter().filter(|o| obstacle(o.kind.collision_type)).cloned().collect());
            // The others where they stand now (those already moved in this
            // pass, at their new place).
            let mut others: Vec<CylinderCollider> = self
                .anims
                .iter()
                .enumerate()
                .filter(|(j, a)| *j != i && !a.gone && self.characters_solid.contains(&a.player.name.to_ascii_lowercase()))
                .filter_map(|(_, a)| {
                    let o = a.character.as_deref()?;
                    let (min, max) = o.bounds?;
                    (!o.unborn && obstacle(o.collision_type)).then(|| CylinderCollider::from_box(&a.player.name, a.player.base.position, min, max, o.collision_type, o.collision_mask))
                })
                .collect();
            // Q132 (c) stand-in: Connor as the same cylinder, from his box.
            if let (true, Some(at)) = (obstacle(crate::collide::CONNOR_TYPE), self.connor_at) {
                let (min, max) = crate::connor_mover::CONNOR_BOX;
                others.push(CylinderCollider::from_box("Connor", at, min, max, crate::collide::CONNOR_TYPE, CONNOR_MASK));
            }
            let mut world = crate::connor_mover::Scene::new(ground, if hits_buildings { buildings } else { &[] }, if mask == 0 { &[] } else { objs });
            if mask != 0 {
                world.characters = &others;
            }
            let a = &mut self.anims[i];
            let Some(c) = a.character.as_deref_mut() else { continue };
            let from = a.player.base.position;
            let stepped = c.walk.step != [0.0; 3];
            let trap_info = (!c.unborn).then_some((c.collision_type, c.bounds));
            let notes = c.gravity_step(&mut a.player, &world, now);
            let to = a.player.base.position;
            let name = a.player.name.clone();
            let at = a.player.placement();
            if let Some(k) = self.clickables.iter_mut().find(|k| k.name.eq_ignore_ascii_case(&name)) {
                k.placement = at;
            }
            for n in notes {
                self.character_note(&name, n);
            }
            if (to != from || stepped) && self.characters_solid.contains(&name.to_ascii_lowercase()) {
                if let Some((ctype, Some((min, max)))) = trap_info {
                    self.character_trap_moves.push((name, ctype, from, to, min, max));
                }
            }
        }
        self.update_character_colliders();
    }

    /// M4 4d-12-2: the characters solid for Connor, as cylinders where they
    /// stand now (`connor-collision.md` rules 2, 4, 18; `characters.md`
    /// rules 9, 16, 33): not deleted, with a box, not in Birth, its
    /// collider on, and Connor's mask covering its type (so he is told and
    /// it is a wall for him). Logs each change to solid / not solid.
    pub fn update_character_colliders(&mut self) {
        let mut now = Vec::new();
        let mut why_not = Vec::new();
        for a in &self.anims {
            let Some(c) = a.character.as_deref() else { continue };
            let name = &a.player.name;
            let why = if a.gone {
                Some("deleted")
            } else if c.unborn {
                // characters.md rule 16; a sinking zombie stays solid
                // until its `hide` ends (character-movement.md rule 30).
                Some("underground (rule 16)")
            } else if !self.characters_solid.contains(&name.to_ascii_lowercase()) {
                Some("its collider is off (far, off or hidden, rule 33)")
            } else if CONNOR_MASK & !crate::trap::TRAP_TYPE & c.collision_type == 0 {
                // Rule 4: he ignores type 0x10 (traps).
                Some("Connor's mask does not cover its type (traps' 0x10 ignored)")
            } else {
                None
            };
            match (why, c.bounds) {
                (None, Some((min, max))) => now.push(crate::collide::CylinderCollider::from_box(name, a.player.base.position, min, max, c.collision_type, c.collision_mask)),
                (None, None) => why_not.push((name.clone(), "no box (rule 9)")),
                (Some(w), _) => why_not.push((name.clone(), w)),
            }
        }
        let was: Vec<String> = self.character_colliders.iter().map(|c| c.name.clone()).collect();
        for c in now.iter().filter(|c| !was.contains(&c.name)) {
            let p = c.position;
            let line = format!(
                "solid for Connor: cylinder radius {:.0} (+ his ball radius), height {:.0} from ({:.0}, {:.0}, {:.0}); type {:#x} mask {:#x}{} (connor-collision.md rule 18)",
                c.radius,
                c.height,
                p[0],
                p[1],
                p[2],
                c.collision_type,
                c.collision_mask,
                if c.collision_type & crate::collide::CREATURE_BITS != 0 { "; a creature: starting inside is no hit" } else { "; not a creature: starting inside is a hit" }
            );
            self.character_note(&c.name.clone(), line);
        }
        for (name, why) in why_not.into_iter().filter(|(n, _)| was.contains(n)) {
            self.character_note(&name, format!("not solid for Connor: {why}"));
        }
        self.character_colliders = now;
    }

    /// The character called `name` (not deleted): its index in `anims`.
    pub fn character_index(&self, name: &str) -> Option<usize> {
        self.anims.iter().position(|a| !a.gone && a.character.is_some() && a.player.name.eq_ignore_ascii_case(name))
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

    /// The six `KQConner::setRope*` commands (M6 6a-1, rules 2–6).
    fn rope_command(&mut self, words: &[String], at: &str) -> Option<String> {
        let carries = self.connor_rope().is_some();
        let now = self.now();
        let d = self.rope.command(words, carries, now)?;
        let mut line = format!("{at}: {}", d.line);
        if d.put_back {
            // Rule 6: a held rope goes back.
            let held = self.hand.as_ref().filter(|h| self.items.get(h).and_then(|o| self.items.kind(&o.kind)).is_some_and(|t| t.category == crate::rope::ROPE_CATEGORY)).cloned();
            if let Some(h) = held {
                self.hand = None;
                line += &format!("; {h} was in hand: put back, the play pointer again (rule 6)");
                self.item_note(format!("{h}: put back by setRope None (ropeandhook.md rule 6)"));
            }
        }
        self.rope_note(line);
        self.rope_icon_step();
        Some(d.result.to_string())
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
    fn pickup_sound(&mut self, kind: &str) -> String {
        let sound = self.items.kind(kind).and_then(|t| t.pickup_sound.clone());
        if let Some(name) = &sound {
            self.sounds.push(Start::plain_one_shot(name, format!("pickup of {kind}")));
        }
        format!("pickup sound {}", sound.as_deref().unwrap_or("none"))
    }

    /// A `playsound` cue of an animated object at `position` (`sound.md`
    /// rule 35): a placed one-shot, 5,000 / 25,000, group 0. Returns what
    /// the log line says about it.
    fn cue_sound(&mut self, what: &str, cue: &str, position: [f32; 3]) -> &'static str {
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

    /// `KQSound::play <file>` (`sound.md` rule 40): a plain one-shot in
    /// group 0 (group 1 only while the game is paused; there is no pause
    /// yet).
    fn play_sound(&mut self, words: &[String], at: &str) -> String {
        match words.get(1) {
            Some(name) => {
                self.sounds.push(Start::plain_one_shot(name, format!("KQSound::play, {at}")));
                self.note(format!("{at}: KQSound::play {name}: plain sound started"));
                "0".into()
            }
            None => {
                self.note(format!("{at}: KQSound::play without a file name; nothing"));
                "1".into()
            }
        }
    }

    fn connor_carries_any(&self, categories: &[&str]) -> bool {
        self.items
            .objects
            .iter()
            .filter(|o| o.carried_by(crate::talk::CONNOR))
            .filter_map(|o| self.items.kind(&o.kind))
            .any(|t| categories.iter().any(|c| t.category.eq_ignore_ascii_case(c)))
    }

    fn clear_dropped_connor_item(&mut self, k: usize, stack: &str, canonical_kind: &str) -> String {
        let mut note = String::new();
        if self.items.objects[k].third != -1 {
            note.push_str(&crate::connor_inventory::unapply(self, stack, "KQMonster::dropItem"));
        }
        if self.hand.as_deref().is_some_and(|h| h.eq_ignore_ascii_case(stack)) {
            self.hand = None;
        }
        if self.weapon_ready.as_deref().is_some_and(|r| r.eq_ignore_ascii_case(canonical_kind)) {
            self.set_weapon(crate::weapons::WeaponMode::None, None);
        }
        note
    }

    /// `KQMonster::dropItem <who> <type> x y z [rx ry rz]` (`items.md` rule
    /// 11, `inventory.md` rules 17 & 23, `ranged-weapons.md` 8f): takes one
    /// `<type>` out of `<who>`'s inventory and places it in the world there
    /// (using `rx ry rz` when given, `0 0 0` otherwise, and `z −1 / −2` as
    /// floor / surface), setting `NewInvItem` to the dropped object's name.
    /// Stacking items or stacks of more than 1 drop a new item object; a
    /// single non-stacking item (`WarHammer`, armour, etc.) is un-applied
    /// first and moved as the same object (`items.md` rule 9), restoring
    /// Connor's placeholder (`INVITEM_Fists`, `INVITEM_NoRanged`,
    /// `INVITEM_NoArmor`) when that slot becomes empty (stand-in matching
    /// rule 23).
    fn drop_item_command(&mut self, words: &[String], at: &str) -> String {
        let [_, who, kind, x, y, z, rest @ ..] = words else {
            self.note(format!("{at}: usage: KQMonster::dropItem <who> <type> x y z [rx ry rz]: '{}'", words.join(" ")));
            return "1".into();
        };
        let resolved = self.items.kind(kind).map(|t| (t.name.clone(), t.category.clone()));
        let canonical_kind = resolved.as_ref().map_or_else(|| kind.to_string(), |(n, _)| n.clone());
        let category = resolved.map(|(_, c)| c);
        let held = self.items.objects.iter().position(|o| o.carried_by(who) && o.kind.eq_ignore_ascii_case(&canonical_kind) && o.quantity > 0);
        let Some(k) = held else {
            self.note(format!("{at}: KQMonster::dropItem: {who} is not carrying {kind}; nothing (ranged-weapons.md 8f)"));
            return "1".into();
        };
        let position = [number_value(x) as f32, number_value(y) as f32, number_value(z) as f32];
        let angles = match rest {
            [rx, ry, rz, ..] => [number_value(rx) as f32, number_value(ry) as f32, number_value(rz) as f32],
            _ => [0.0; 3],
        };
        let before = self.items.objects[k].quantity;
        let stack = self.items.objects[k].name.clone();
        let stacking = category.as_deref().is_some_and(crate::connor_inventory::stacks);
        let is_connor = who.eq_ignore_ascii_case(crate::talk::CONNOR);
        if !stacking && before == 1 {
            let mut extra = if is_connor { self.clear_dropped_connor_item(k, &stack, &canonical_kind) } else { String::new() };
            let pos = self.resolve_world_position(position, at);
            self.items.objects[k].place = Place::World { position: pos, angles };
            self.item_placed_in_traps(&stack, "KQMonster::dropItem");
            if is_connor {
                if category.as_deref() == Some("LongWeapon") && self.ranged_weapon().is_none() {
                    let line = self.take_ranged_item(crate::weapons::NO_RANGED);
                    extra.push_str(&format!("; {line}"));
                }
                let placeholder = match category.as_deref() {
                    Some("ShortWeapon") if !self.connor_carries_any(&["ShortWeapon"]) => Some("INVITEM_Fists"),
                    Some("LongWeapon") if !self.connor_carries_any(&["LongWeapon"]) => Some("INVITEM_NoRanged"),
                    Some("Armor") if !self.connor_carries_any(&["Armor", "FullArmor", "GodArmor"]) => Some("INVITEM_NoArmor"),
                    _ => None,
                };
                if let Some(ph) = placeholder {
                    if let Ok(made) = self.items.make(ph, 1, Place::Carried(crate::talk::CONNOR.into())) {
                        let ph_name = made.name.clone();
                        self.known.insert(ph_name.to_ascii_lowercase());
                        extra.push_str(&format!("; placeholder {ph_name} ({ph}) restored (inventory.md rule 23, stand-in)"));
                    }
                }
            }
            self.vars_out.push(("NewInvItem".into(), stack.clone()));
            self.connor_stats_events += 1;
            self.note(format!(
                "{at}: KQMonster::dropItem: {who} moves {stack} ({canonical_kind}) to ({:.0}, {:.0}, {:.0}) turned ({}, {}, {}); NewInvItem = {stack}{extra} (items.md rules 9, 11)",
                pos[0], pos[1], pos[2], angles[0], angles[1], angles[2]
            ));
            return "0".into();
        }
        if before == 1 && is_connor {
            let _ = self.clear_dropped_connor_item(k, &stack, &canonical_kind);
        }
        self.items.objects[k].quantity -= 1;
        if self.items.objects[k].quantity == 0 {
            // Ours: an empty stack leaves the inventory.
            self.items.objects[k].place = crate::item::Place::Gone;
        }
        let made = self.make_world_item(&canonical_kind, 1, position, angles, at);
        self.connor_stats_events += 1;
        match made {
            Ok(name) => {
                self.vars_out.push(("NewInvItem".into(), name.clone()));
                let p = self.items.get(&name).and_then(|o| o.placement()).map_or(position, |pl| pl.position);
                self.note(format!("{at}: KQMonster::dropItem: {who}'s {stack} x{before} -> x{}; {name} ({canonical_kind} x1) put still at ({:.0}, {:.0}, {:.0}); NewInvItem = {name} (ranged-weapons.md 8f)", before - 1, p[0], p[1], p[2]));
                "0".into()
            }
            Err(e) => {
                self.note(format!("{at}: KQMonster::dropItem: {kind}: {e}; not made"));
                "1".into()
            }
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

    fn resolve_world_position(&mut self, mut position: [f32; 3], at: &str) -> [f32; 3] {
        if position[2] == -1.0 || position[2] == -2.0 {
            let floor = position[2] == -1.0;
            match self.heights.as_ref().and_then(|h| h(position[0], position[1], floor)) {
                Some(z) => position[2] = z,
                None => self.note(format!("{at}: z {} at ({:.0}, {:.0}): no ground height known; kept", position[2], position[0], position[1])),
            }
        }
        position
    }

    fn make_world_item(&mut self, kind: &str, quantity: i64, position: [f32; 3], angles: [f32; 3], at: &str) -> Result<String, String> {
        let position = self.resolve_world_position(position, at);
        let name = self.items.make(kind, quantity, Place::World { position, angles })?.name.clone();
        self.known.insert(name.to_ascii_lowercase());
        self.item_placed_in_traps(&name, at);
        Ok(name)
    }

    /// Removes a deleted or picked-up visitor from every trap (`traps.md` rules 8a–8b).
    /// Queues any resulting `Off` or `Cue 302` script call onto `calls_out`.
    pub(crate) fn trap_visitor_deleted(&mut self, name: &str, why: &str) -> Vec<String> {
        let mut calls = Vec::new();
        for i in 0..self.traps.len() {
            let shrunk_before = self.traps[i].shrunk;
            let Some(args) = self.traps[i].remove_visitor(name) else { continue };
            let t = &self.traps[i];
            let trap_name = t.settings.name.clone();
            let script = t.settings.script.clone();
            let inside_list = t.inside.join(", ");
            let change = if !shrunk_before && t.shrunk { "; shrinks again" } else { "" };
            let was = std::mem::replace(&mut self.in_trap, true);
            self.note(format!("trap {trap_name}: {} ({why}, traps.md rules 8a-8b){change}; inside now: [{inside_list}]", args.join(" ")));
            self.in_trap = was;
            if let Some(script) = script {
                let mut all = vec![trap_name.clone()];
                all.extend(args.iter().cloned());
                self.calls_out.push((script, all));
            }
            calls.push(format!("{trap_name} {}", args.join(" ")));
        }
        calls
    }

    /// Tests a world item just placed at a position for immediate overlap with matching
    /// traps (`traps.md` rule 8b). Queues any resulting `On` or `Cue 301` call onto `calls_out`.
    pub(crate) fn item_placed_in_traps(&mut self, name: &str, why: &str) -> Vec<String> {
        let Some(o) = self.items.get(name).cloned() else { return Vec::new() };
        let Place::World { position, .. } = o.place else { return Vec::new() };
        if o.hidden {
            return Vec::new();
        }
        let (min, max) = self.items.click_box(&o).unwrap_or(([0.0; 3], [0.0; 3]));
        let balls = if min == max {
            crate::collide::BallStack { radius: 0.0, heights: vec![0.0] }
        } else {
            crate::collide::BallStack::from_box(min, max)
        };
        let v = Visitor {
            name: &o.name,
            collision_type: crate::item::ITEM_TYPE,
            from: position,
            position,
            min,
            max,
            balls: &balls,
        };
        let mut calls = Vec::new();
        for i in 0..self.traps.len() {
            let shrunk_before = self.traps[i].shrunk;
            let c = self.traps[i].check(&v);
            if !c.notes.is_empty() {
                let trap_name = self.traps[i].settings.name.clone();
                let was = std::mem::replace(&mut self.in_trap, true);
                for note in &c.notes {
                    self.note(format!("trap {trap_name}: {note} ({why})"));
                }
                self.in_trap = was;
            }
            let Some(args) = c.call else { continue };
            let t = &self.traps[i];
            let trap_name = t.settings.name.clone();
            let script = t.settings.script.clone();
            let gone = t.gone;
            let inside_list = t.inside.join(", ");
            let change = match (shrunk_before, t.shrunk) {
                (true, false) => "; grows to full",
                (false, true) => "; shrinks again",
                _ => "",
            };
            let was = std::mem::replace(&mut self.in_trap, true);
            self.note(format!(
                "trap {trap_name}: {} ({why}, traps.md rule 8b) at ({:.0}, {:.0}, {:.0}): touching {}, box ({:.0}, {:.0}, {:.0})..({:.0}, {:.0}, {:.0}){change}; inside now: [{inside_list}]",
                args.join(" "),
                position[0],
                position[1],
                position[2],
                c.touching,
                c.min[0],
                c.min[1],
                c.min[2],
                c.max[0],
                c.max[1],
                c.max[2],
            ));
            if gone {
                self.note(format!("trap {trap_name}: one-shot, deleted after its On (rule 11)"));
            }
            self.in_trap = was;
            if let Some(script) = script {
                let mut all = vec![trap_name.clone()];
                all.extend(args.iter().cloned());
                self.calls_out.push((script, all));
            }
            calls.push(format!("{trap_name} {}", args.join(" ")));
        }
        calls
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

    /// Returns `(trap_name, inside_names)` for every live trap with at least
    /// one visitor currently inside (`traps.md` rule 8c, `savefile.md` rule 30).
    pub fn kept_trap_visitors(&self) -> Vec<(String, Vec<String>)> {
        self.traps
            .iter()
            .filter(|t| !t.gone && !t.inside.is_empty())
            .map(|t| (t.settings.name.clone(), t.inside.clone()))
            .collect()
    }

    /// Applies saved/pending `trappedObject` visitor lists to live traps,
    /// matching trap names ignoring ASCII case (`traps.md` rule 8c, Q213).
    pub fn apply_pending_trap_visitors(&mut self, saved: &[(String, Vec<String>)]) {
        for (name, visitors) in saved {
            if let Some(t) = self.traps.iter_mut().find(|t| !t.gone && t.settings.name.eq_ignore_ascii_case(name)) {
                t.set_pending(visitors.clone());
            }
        }
    }

    /// `KQConner::inTrap <trapName>` (`script-commands.md` rule 12o,
    /// `traps.md` rule 8c, Q213): exact case-sensitive `KQTrap` lookup;
    /// checks only the live visitor list (`inside`) for Connor, ignoring
    /// `pending_trapped` and performing no geometric test.
    fn connor_in_trap(&mut self, words: &[String], at: &str) -> String {
        let [_, trap_name] = words else {
            self.note(format!("{at}: usage: KQConner::inTrap <trapName>; 0"));
            return "0".into();
        };
        let Some(i) = self.trap_index_exact(trap_name) else {
            self.note(format!("{at}: ERROR KQConner::inTrap: trap '{trap_name}' not found (exact case-sensitive); 0"));
            return "0".into();
        };
        let inside = self.traps[i].has_visitor(CONNOR);
        let r = if inside { "1" } else { "0" };
        self.note(format!("{at}: KQConner::inTrap {trap_name}: {r} (live visitor list only; traps.md rule 8c)"));
        r.into()
    }

    /// `KQConner::removeFromTrap <trapName>` (`script-commands.md` rule 12o,
    /// `traps.md` rule 8c, Q213): exact case-sensitive `KQTrap` lookup;
    /// removes Connor (ignoring ASCII case) only from `pending_trapped`.
    /// Does not touch `inside`, `shrunk`, or emit `Off`/`Cue 302`. Always
    /// returns `"0"`.
    fn connor_remove_from_trap(&mut self, words: &[String], at: &str) -> String {
        let [_, trap_name] = words else {
            self.note(format!("{at}: usage: KQConner::removeFromTrap <trapName>; 0"));
            return "0".into();
        };
        let Some(i) = self.trap_index_exact(trap_name) else {
            self.note(format!("{at}: ERROR KQConner::removeFromTrap: trap '{trap_name}' not found (exact case-sensitive); 0"));
            return "0".into();
        };
        let removed = self.traps[i].remove_pending(CONNOR);
        let left = self.traps[i].pending_trapped.len();
        self.note(format!(
            "{at}: KQConner::removeFromTrap {trap_name}: removed={removed}, pending_left={left} (pending list only; traps.md rule 8c)"
        ));
        "0".into()
    }

    /// `KQObject::collision <name> <+-bits>`: adds or removes bits of an
    /// object's collision mask (traps.md rule 16; traps and doors).
    fn collision_mask(&mut self, words: &[String], at: &str) -> String {
        let (Some(name), Some(bits)) = (words.get(1), words.get(2)) else {
            self.note(format!("{at}: usage: KQObject::collision <name> <bits>"));
            return "1".into();
        };
        let Ok(bits) = bits.parse::<i64>() else {
            self.note(format!("{at}: collision {name} {bits}: not a whole number"));
            return "1".into();
        };
        let change = |m: u32| if bits >= 0 { m | bits as u32 } else { m & !(bits.unsigned_abs() as u32) };
        let (old, new, inside) = if let Some(i) = self.trap_index(name) {
            let t = &mut self.traps[i];
            let old = t.settings.mask;
            t.settings.mask = change(old);
            (old, t.settings.mask, t.inside.clone())
        } else if let Some(i) = self.door_index(name) {
            let d = &mut self.doors[i];
            let old = d.collision_mask;
            d.collision_mask = change(old);
            (old, d.collision_mask, Vec::new())
        } else {
            let why = if self.known.contains(&name.to_ascii_lowercase()) { "object kind not tracked yet" } else { "unknown object" };
            self.note(format!("{at}: collision {name} {bits}: {why}; not changed"));
            return "1".into();
        };
        let mut line = format!("{at}: collision {name} {bits:+}: mask {old:#x} -> {new:#x}");
        if !inside.is_empty() {
            // traps.md rule 16: nothing sent now; they get Off when they leave.
            line.push_str(&format!("; inside now: {} (stay inside, Off when they leave)", inside.join(", ")));
        }
        self.note(line);
        "0".into()
    }

    /// `KQObject::collisionType <name> <±bits>`.
    fn collision_type(&mut self, words: &[String], at: &str) -> String {
        let (Some(name), Some(bits)) = (words.get(1), words.get(2)) else {
            self.note(format!("{at}: usage: KQObject::collisionType <name> <bits>"));
            return "1".into();
        };
        let Ok(bits) = bits.parse::<i64>() else {
            self.note(format!("{at}: collisionType {name} {bits}: not a whole number"));
            return "1".into();
        };
        if bits == 0 {
            self.note(format!("{at}: collisionType {name} 0: refused"));
            return "1".into();
        }
        let change = |t: u32| if bits > 0 { t | bits as u32 } else { t & !(bits.unsigned_abs() as u32) };
        let (old, new) = if let Some(i) = self.door_index(name) {
            let d = &mut self.doors[i];
            let old = d.collision_type;
            d.collision_type = change(old);
            (old, d.collision_type)
        } else if let Some(i) = self.object_index(name) {
            let o = &mut self.objects[i];
            let old = o.collision_type;
            o.collision_type = change(old);
            (old, o.collision_type)
        } else if let Some(i) = self.chest_index(name) {
            let c = &mut self.chests[i];
            let old = c.collision_type;
            c.collision_type = change(old);
            (old, c.collision_type)
        } else if let Some(c) = self.live_clickable(name).map(|i| &mut self.clickables[i]) {
            let old = c.collision_type;
            c.collision_type = change(old);
            (old, c.collision_type)
        } else if let Some(i) = self.character_index(name) {
            let c = self.anims[i].character.as_deref_mut().unwrap();
            let old = c.collision_type;
            c.collision_type = change(old);
            (old, c.collision_type)
        } else {
            let why = if self.known.contains(&name.to_ascii_lowercase()) { "object kind not tracked yet" } else { "unknown object" };
            self.note(format!("{at}: collisionType {name} {bits}: {why}; not changed"));
            return "1".into();
        };
        self.note(format!(
            "{at}: collisionType {name} {bits:+}: {old:#x} -> {new:#x} (clickable {} -> {})",
            old & CLICKABLE != 0,
            new & CLICKABLE != 0
        ));
        if (old ^ new) & CONNOR_MASK != 0 {
            // No Daventry door script does this; the collider list is not
            // rebuilt in this step.
            self.note(format!("{at}: NOTE bits Connor collides with changed on {name}; not applied to his collision (not done)"));
        }
        "0".into()
    }

    /// `KQConner::setRun 0|1`: the run switch (connor-movement.md rule 4;
    /// any number but 0 counts as on: our reading).
    fn set_run(&mut self, words: &[String], at: &str) -> String {
        match words.get(1).filter(|w| looks_like_number(w)) {
            Some(v) => {
                let run = number_value(v) != 0.0;
                self.note(format!("{at}: setRun {v}: Connor's run switch {}", if run { "on" } else { "off" }));
                self.requests.push(Request::SetRun { run, at: at.to_string() });
                "0".into()
            }
            None => {
                self.note(format!("{at}: usage: KQConner::setRun 0|1: '{}'", words.join(" ")));
                "1".into()
            }
        }
    }

    /// `KQConner::setLevel <n>` (every world's `conStart.cs`;
    /// `interface.md` rule 30a, Q149 a): only the level number is set;
    /// nothing is sent to the meters (the next stats change shows it).
    fn set_level(&mut self, words: &[String], at: &str) -> String {
        let level = words.get(1).filter(|w| looks_like_number(w)).map(|v| number_value(v) as i64).filter(|l| *l >= 1);
        match (level, self.connor_stats.as_mut()) {
            (Some(l), Some(c)) => {
                let (was, stats) = (c.level, c.stats.0);
                c.level = l;
                self.note(format!("{at}: setLevel {l}: Connor's level {was} -> {l}; stats unchanged {stats:?}; nothing sent to the meters (interface.md rule 30a)"));
                "0".into()
            }
            (Some(_), None) => {
                self.note(format!("{at}: setLevel: Connor's stats unknown (no Connor.kq); nothing"));
                "1".into()
            }
            (None, _) => {
                self.note(format!("{at}: usage: KQConner::setLevel <level from 1>: '{}'", words.join(" ")));
                "1".into()
            }
        }
    }

    /// `KQCamera::setRange <min> <max>`: refused unless min < max
    /// (camera.md "Distance" rule 2).
    fn set_range(&mut self, words: &[String], at: &str) -> String {
        let (Some(a), Some(b)) = (words.get(1), words.get(2)) else {
            self.note(format!("{at}: usage: KQCamera::setRange <min> <max>: '{}'", words.join(" ")));
            return "1".into();
        };
        if !looks_like_number(a) || !looks_like_number(b) {
            self.note(format!("{at}: setRange {a} {b}: not numbers; refused"));
            return "1".into();
        }
        let (min, max) = (number_value(a) as f32, number_value(b) as f32);
        if min >= max {
            self.note(format!("{at}: setRange {min} {max}: min not below max; refused (camera.md)"));
            return "1".into();
        }
        self.note(format!("{at}: setRange {min} {max}: camera range"));
        self.requests.push(Request::SetRange { min, max, at: at.to_string() });
        "0".into()
    }

    /// `KQMonster::inventory <who> <type> [qty] [x y z [rx ry rz]]`
    /// (items.md rule 9); `give <type> [qty]` is the same for Connor.
    /// Result 0 and `NewInvItem` = the new object's name, or 1 on an error.
    fn make_item(&mut self, words: &[String], at: &str) -> String {
        let m = match crate::item::read_make(words) {
            Ok(m) => m,
            Err(e) => {
                self.note(format!("{at}: {e}; nothing made"));
                return "1".into();
            }
        };
        let made = match m.position.filter(|_| m.in_world()) {
            Some(p) => self.make_world_item(&m.kind, m.quantity, p, m.angles, at),
            None => {
                if !self.known.contains(&m.who.to_ascii_lowercase()) {
                    self.note(format!("{at}: ERROR {}: unknown character '{}'; nothing made", words.join(" "), m.who));
                    return "1".into();
                }
                let made = self.items.make(&m.kind, m.quantity, Place::Carried(m.who.clone())).map(|o| o.name.clone());
                if let Ok(name) = &made {
                    self.known.insert(name.to_ascii_lowercase());
                }
                made
            }
        };
        match made {
            Ok(name) => {
                let sound = if m.who.eq_ignore_ascii_case("Connor") && !m.in_world() { format!("; {}", self.pickup_sound(&m.kind)) } else { String::new() };
                let line = format!("{at}: made {}; NewInvItem = {name}{sound}", self.items.describe(&name));
                self.vars_out.push(("NewInvItem".into(), name.clone()));
                self.item_note(line);
                // M4 4c-3: Connor's inventory rules (inventory.md rule 8).
                if m.who.eq_ignore_ascii_case("Connor") && !m.in_world() {
                    crate::connor_inventory::receive(self, &name, None, &format!("{at}: {}", words[0]));
                }
                "0".into()
            }
            Err(e) => {
                self.item_note(format!("{at}: ERROR {}: {e}; nothing made", words.join(" ")));
                "1".into()
            }
        }
    }

    /// `KQMonster::checkInventory <who> <type> [variable]` (items.md rule
    /// 10): 1 if found, 0 if not or on any error; the variable gets the
    /// found object's name.
    fn check_inventory(&mut self, words: &[String], at: &str) -> String {
        let (Some(who), Some(kind)) = (words.get(1), words.get(2)) else {
            self.note(format!("{at}: usage: KQMonster::checkInventory <who> <type> [variable]"));
            return "0".into();
        };
        if self.items.kind(kind).is_none() {
            self.item_note(format!("{at}: ERROR checkInventory {who} {kind}: no such item type; 0"));
            return "0".into();
        }
        match self.items.find(who, kind).map(|o| o.name.clone()) {
            Some(name) => {
                let into = words.get(3).map_or(String::new(), |v| format!(" (into {v})"));
                if let Some(var) = words.get(3) {
                    self.vars_out.push((var.clone(), name.clone()));
                }
                self.item_note(format!("{at}: checkInventory {who} {kind}: found {name}{into}: 1"));
                "1".into()
            }
            None => {
                self.item_note(format!("{at}: checkInventory {who} {kind}: none: 0"));
                "0".into()
            }
        }
    }

    /// `getConInventory` (`inventory.md` rules 20–26, Q166): nine
    /// `ConInv::` variables, each the `ID #` of the first carried item
    /// whose category is exactly that place (placeholders count), else 0;
    /// what he carries, not what is drawn. Always 0; the nine lines go to
    /// the log (our console). Our Connor and his list always exist, so the
    /// "can't find Connor" errors (rule 26) never happen here.
    fn get_con_inventory(&mut self, at: &str) -> String {
        const PLACES: [(&str, &str); 9] = [
            ("Long", "LongWeapon"),
            ("Short", "ShortWeapon"),
            ("Armor", "Armor"),
            ("FullArmor", "FullArmor"),
            ("UnderArmor", "UnderArmor"),
            ("Pants", "Pants"),
            ("Gloves", "Gloves"),
            ("Helmet", "Helmet"),
            ("Boots", "FootWear"),
        ];
        for (var, category) in PLACES {
            let id = self
                .items
                .objects
                .iter()
                .filter(|o| o.carried_by("Connor"))
                .filter_map(|o| self.items.kind(&o.kind))
                .find(|t| t.category.eq_ignore_ascii_case(category))
                .map_or(0, |t| t.id.unwrap_or(0));
            let var = format!("ConInv::{var}");
            self.item_note(format!("{at}: getConInventory: {:<20}{id}", format!("{var}:")));
            self.vars_out.push((var, id.to_string()));
        }
        "0".into()
    }

    /// `exist <name>` (`anim-scripts.md` rule 38, Q162): 0 if the name is
    /// a world object now, 1 if not; a name deleted in this same event
    /// still counts. Prints nothing (we log it). Wrong word count: the
    /// usage line and 0.
    fn exist(&mut self, words: &[String], at: &str) -> String {
        let [_, name] = words else {
            self.note(format!("{at}: usage: exist Object; 0 (anim-scripts.md rule 38)"));
            return "0".into();
        };
        let lower = name.to_ascii_lowercase();
        let found = (self.known.contains(&lower) && !self.deleted.contains(&lower)) || self.deleted_this_event.contains(&lower);
        let why = match (found, self.deleted.contains(&lower)) {
            (true, true) => "deleted in this same event: still there",
            (true, false) => "there",
            (false, true) => "deleted",
            (false, false) => "no such object",
        };
        self.note(format!("{at}: exist {name}: {why}: {}", if found { 0 } else { 1 }));
        if found { "0" } else { "1" }.into()
    }

    /// `KQObject::setScript <name> <script | none>` (`anim-scripts.md` rule
    /// 33, Q154): any object with a script slot (items, characters,
    /// clickables, doors, scripted objects, chests, buildings) takes the
    /// new script, which gets `Init` at once, inside the command; `none`
    /// removes it with no call; an unknown name does nothing (the original
    /// writes nothing; we log it).
    fn set_script(&mut self, words: &[String], at: &str) -> String {
        let [_, name, value] = words else {
            self.note(format!("{at}: usage: KQObject::setScript <object> <script>; nothing"));
            return "1".into();
        };
        let script = (!value.eq_ignore_ascii_case("none")).then(|| value.clone());
        let same = |n: &str| n.eq_ignore_ascii_case(name);
        let mut kinds = Vec::new();
        if let Some(i) = self.items.index(name) {
            self.items.objects[i].script = script.clone();
            kinds.push("item");
        }
        for a in self.anims.iter_mut().filter(|a| same(&a.player.name)) {
            a.script = script.clone();
            kinds.push(if a.character.is_some() { "character" } else { "animated object" });
        }
        for c in self.clickables.iter_mut().filter(|c| same(&c.name)) {
            c.script = script.clone();
            kinds.push("clickable");
        }
        for m in self.monsters.iter_mut().filter(|m| same(&m.name)) {
            m.script = script.clone();
            kinds.push("talker");
        }
        for d in self.doors.iter_mut().filter(|d| same(&d.door.name)) {
            d.script = script.clone();
            kinds.push("door");
        }
        for c in self.chests.iter_mut().filter(|c| same(&c.chest.name)) {
            c.script = script.clone();
            kinds.push("chest");
        }
        for o in self.objects.iter_mut().filter(|o| same(o.name())) {
            o.script = script.clone();
            kinds.push("scripted object");
        }
        for b in self.buildings.iter_mut().filter(|b| same(&b.name)) {
            b.script = script.clone();
            kinds.push("building");
        }
        if kinds.is_empty() {
            self.note(format!("{at}: setScript {name}: no object by that name; nothing (rule 33)"));
            return "0".into();
        }
        let init = match &script {
            Some(s) => {
                self.calls_out.push((s.clone(), vec![name.clone(), "Init".into()]));
                "; its Init runs now"
            }
            None => "; no call",
        };
        let line = format!("{at}: setScript {name} ({}): script {script:?}{init} (anim-scripts.md rule 33)", kinds.join(", "));
        if kinds.contains(&"item") {
            self.item_note(line.clone());
        }
        self.note(line);
        "0".into()
    }

    /// `setDontLook`, `setHidden` and `deleteObject` on an item object.
    /// `setHidden` and `deleteObject` on other objects stay stubs (as
    /// before 3e-2); `setDontLook` is not tracked there.
    fn item_change(&mut self, words: &[String], at: &str) -> String {
        let command = words[0].as_str();
        let Some(name) = words.get(1) else {
            self.note(format!("{at}: usage: {command} <object> ..."));
            return "1".into();
        };
        if let (Some(o), "KQObject::setHidden") = (self.object_index(name), command) {
            let hidden = words.get(2).is_some_and(|v| looks_like_number(v) && number_value(v) != 0.0);
            self.objects[o].hidden = hidden;
            self.note(format!("{at}: setHidden {name}: object hidden {hidden}"));
            return "0".into();
        }
        if let (Some(c), "KQObject::setHidden") = (self.chest_index(name), command) {
            // A chest (`wizchest.cs` on `Reveal`): not drawn, not clickable.
            let hidden = words.get(2).is_some_and(|v| looks_like_number(v) && number_value(v) != 0.0);
            self.chests[c].hidden = hidden;
            self.note(format!("{at}: setHidden {name}: chest hidden {hidden}"));
            return "0".into();
        }
        let Some(i) = self.items.index(name) else {
            if command == "KQObject::setHidden" {
                // Any other placed object (3k-2, objects.md "Hidden
                // objects"): the draw-distance test makes it not drawn and
                // not touched (its collider leaves the collision world).
                if !self.known.contains(&name.to_ascii_lowercase()) {
                    self.note(format!("{at}: setHidden: unknown object '{name}'; nothing"));
                    return "1".into();
                }
                let hidden = words.get(2).is_some_and(|v| looks_like_number(v) && number_value(v) != 0.0);
                self.plain_hidden.insert(name.to_ascii_lowercase(), hidden);
                self.note(format!("{at}: setHidden {name}: placed object hidden {hidden} (not drawn, not touched, from the next frame)"));
                return "0".into();
            }
            let why = if self.known.contains(&name.to_ascii_lowercase()) { "object kind not tracked yet" } else { "unknown object" };
            self.note(format!("{at}: {}: {why}; not changed", words.join(" ")));
            return "1".into();
        };
        let value = words.get(2).cloned().unwrap_or_default();
        let flag = looks_like_number(&value).then(|| number_value(&value) != 0.0);
        let o = &mut self.items.objects[i];
        let line = match (command, flag) {
            ("KQObject::setDontLook", Some(on)) => {
                o.do_not_point_at = on;
                format!("setDontLook {}: doNotPointAt {on}", o.name)
            }
            ("KQObject::setHidden", Some(on)) => {
                o.hidden = on;
                format!("setHidden {}: hidden {on}", o.name)
            }
            _ => {
                self.note(format!("{at}: usage: '{}'", words.join(" ")));
                return "1".into();
            }
        };
        self.item_note(format!("{at}: {line}"));
        "0".into()
    }

    /// The `acceptsInventory` / `acceptAllItems` values an object was
    /// loaded with (doors, scripted objects, clickables, buildings; chests
    /// and items have none).
    fn accept_keys(&self, name: &str) -> Option<(Option<String>, bool)> {
        let same = |n: &str| n.eq_ignore_ascii_case(name);
        if let Some(d) = self.doors.iter().find(|d| same(&d.door.name)) {
            return Some((d.accepts_inventory.clone(), d.accept_all_items));
        }
        if let Some(o) = self.objects.iter().find(|o| same(o.name())) {
            return Some((o.accepts_inventory.clone(), o.accept_all_items));
        }
        if let Some(c) = self.clickables.iter().find(|c| same(&c.name)) {
            return Some((c.accepts_inventory.clone(), c.accept_all_items));
        }
        if let Some(r) = self.river_controls.iter().find(|r| same(&r.name)) {
            return Some((r.accepts_inventory.clone(), false));
        }
        self.buildings.iter().find(|b| same(&b.name)).map(|b| (b.accepts_inventory.clone(), b.accept_all_items))
    }

    /// Object `name`'s accept list (`clicking.md` rules 13-15), read from
    /// its keys the first time (normally when it enters the world).
    fn accepts_entry(&mut self, name: &str) -> &mut Accepts {
        let key = name.to_ascii_lowercase();
        if !self.accepts.contains_key(&key) {
            let mut a = Accepts::default();
            if let Some((list, all)) = self.accept_keys(name) {
                a.all = all;
                let unknown = list.as_deref().map_or_else(Vec::new, |v| a.read(v, &self.items.types));
                if !unknown.is_empty() {
                    self.note(format!("{name}: acceptsInventory names no item type {unknown:?}; skipped (the original would crash)"));
                }
            }
            self.accepts.insert(key.clone(), a);
        }
        self.accepts.get_mut(&key).expect("just inserted")
    }

    /// A copy of object `name`'s accept list.
    fn accepts_of(&mut self, name: &str) -> Accepts {
        self.accepts_entry(name).clone()
    }

    /// `KQObject::setAccepts <object> <value>` (`clicking.md` rule 16):
    /// adds to what the object accepts.
    fn set_accepts(&mut self, words: &[String], at: &str) -> String {
        let [_, name, value @ ..] = words else {
            self.note(format!("{at}: usage: KQObject::setAccepts <object> <value>: '{}'", words.join(" ")));
            return "1".into();
        };
        if value.is_empty() || !self.known.contains(&name.to_ascii_lowercase()) {
            self.note(format!("{at}: ERROR KQObject::setAccepts: unknown object or no value: '{}'", words.join(" ")));
            return "1".into();
        }
        let types = self.items.types.clone();
        let entry = self.accepts_entry(name);
        let unknown = entry.read(&value.join(" "), &types);
        let now = describe_accepts(entry);
        let skipped = if unknown.is_empty() { String::new() } else { format!("; skipped unknown {unknown:?}") };
        self.note(format!("{at}: KQObject::setAccepts {name} {}: now accepts {now}{skipped}", value.join(" ")));
        "0".into()
    }

    /// `conClickItem <objectName>` (`script-commands.md` rule 12c, Batch 4):
    /// dispatches an empty-hand (`do`) `ConnorAction` synchronously from Connor
    /// to `<objectName>`, bypassing reach, turning, `handsOff`, and the queue;
    /// returns `"1"` on success, `"0"` on usage error or missing object.
    fn con_click_item(&mut self, words: &[String], at: &str) -> String {
        let [_, target] = words else {
            self.note(format!("{at}: usage: conClickItem <objectName>: '{}'", words.join(" ")));
            return "0".into();
        };
        if self.is_gone(target) {
            self.note(format!("{at}: conClickItem: can't find object name {target}"));
            return "0".into();
        }
        if let Some(i) = self.items.index(target) {
            let o = self.items.objects[i].clone();
            if o.place == Place::Gone {
                self.note(format!("{at}: conClickItem: can't find object name {target}"));
                return "0".into();
            }
            if let Some(placement) = o.placement().filter(|_| !o.hidden) {
                let before = self.items.count(CONNOR, &o.kind);
                crate::connor_inventory::receive(self, &o.name, Some(placement.position), "conClickItem");
                let after = self.items.count(CONNOR, &o.kind);
                let sound = self.pickup_sound(&o.kind);
                self.item_note(format!("{at}: conClickItem {} ({} x{}): picked up; Connor's {} {before} -> {after}; {sound}", o.name, o.kind, o.quantity, o.kind));
            }
            let script_note = match o.script {
                Some(script) => {
                    self.calls_out.push((script.clone(), vec![o.name.clone(), "ConnorAction".into(), "do".into(), "do".into()]));
                    format!(" -> runs {script}")
                }
                None => String::new(),
            };
            self.note(format!("{at}: conClickItem {}: dispatched empty-hand ConnorAction synchronously{script_note} (script-commands.md rule 12c)", o.name));
            return "1".into();
        }
        let same = |n: &str| n.eq_ignore_ascii_case(target);
        let found: Option<(String, Option<String>)> = if let Some(d) = self.doors.iter().find(|d| !d.gone && same(&d.door.name)) {
            Some((d.door.name.clone(), d.script.clone()))
        } else if let Some(o) = self.objects.iter().find(|o| !o.gone && same(o.name())) {
            Some((o.name().to_string(), o.script.clone()))
        } else if let Some(c) = self.clickables.iter().find(|c| !c.gone && same(&c.name)) {
            Some((c.name.clone(), c.script.clone()))
        } else if let Some(b) = self.buildings.iter().find(|b| same(&b.name)) {
            Some((b.name.clone(), b.script.clone()))
        } else if let Some(a) = self.anims.iter().find(|a| !a.gone && same(&a.player.name)) {
            Some((a.player.name.clone(), a.script.clone()))
        } else if let Some(c) = self.chests.iter().find(|c| !c.gone && same(&c.chest.name)) {
            Some((c.chest.name.clone(), c.script.clone()))
        } else if let Some(m) = self.monsters.iter().find(|m| same(&m.name)) {
            Some((m.name.clone(), m.script.clone()))
        } else if self.known.contains(&target.to_ascii_lowercase()) {
            Some((target.clone(), None))
        } else {
            None
        };
        let Some((canonical, script)) = found else {
            self.note(format!("{at}: conClickItem: can't find object name {target}"));
            return "0".into();
        };
        let script_note = match script {
            Some(s) => {
                self.calls_out.push((s.clone(), vec![canonical.clone(), "ConnorAction".into(), "do".into(), "do".into()]));
                format!(" -> runs {s}")
            }
            None => String::new(),
        };
        self.note(format!("{at}: conClickItem {canonical}: dispatched empty-hand ConnorAction synchronously{script_note} (script-commands.md rule 12c)"));
        "1".into()
    }

    /// `getEndLoop <from> <to> <1|0>` (`clicking.md` rule 21): with 1, `<to>`
    /// is told whenever one of `<from>`'s play-once movements ends; 0 stops
    /// it. One listener per object; a new one replaces the old (inferred
    /// by A from the usage text).
    fn get_end_loop(&mut self, words: &[String], at: &str) -> String {
        let [_, from, to, on] = words else {
            self.note(format!("{at}: usage: getEndLoop <from> <to> <1|0>: '{}'", words.join(" ")));
            return "1".into();
        };
        for n in [from, to] {
            if !self.known.contains(&n.to_ascii_lowercase()) {
                self.note(format!("{at}: ERROR getEndLoop: unknown object '{n}'"));
                return "1".into();
            }
        }
        let key = from.to_ascii_lowercase();
        if number_value(on) != 0.0 {
            self.note(format!("{at}: getEndLoop: {to} hears when {from}'s play-once movements end"));
            self.end_loop_listeners.insert(key, to.clone());
        } else {
            self.note(format!("{at}: getEndLoop: {from} no longer reports its movements' ends"));
            self.end_loop_listeners.remove(&key);
        }
        "0".into()
    }

    /// `KQCamera::follow <name> [aim_only]` (`camera.md` rule 1, "Camera flights and cuts").
    fn camera_follow(&mut self, words: &[String], at: &str) -> String {
        let Some(who) = words.get(1) else {
            self.note(format!("{at}: usage: KQCamera::follow <object|none> [aim_only]"));
            return "1".into();
        };
        let aim_only = words.get(2).is_some_and(|s| s == "1" || s.eq_ignore_ascii_case("true"));
        if who.eq_ignore_ascii_case("Connor") {
            self.note(format!("{at}: KQCamera::follow Connor: the camera follows Connor{}", if aim_only { " (aim only)" } else { "" }));
            self.requests.push(Request::CameraFollow { connor: true, other: None, aim_only, at: at.to_string() });
            return "0".into();
        }
        if who.eq_ignore_ascii_case("none") {
            self.note(format!("{at}: KQCamera::follow none: the camera stays where it is (camera.md rule 1)"));
            self.requests.push(Request::CameraFollow { connor: false, other: None, aim_only: false, at: at.to_string() });
            return "0".into();
        }
        self.note(format!("{at}: KQCamera::follow {who}: aims enabled{} (camera.md flights & cuts)", if aim_only { " (aim only)" } else { " (places & aims)" }));
        self.requests.push(Request::CameraFollow { connor: false, other: Some(who.clone()), aim_only, at: at.to_string() });
        "0".into()
    }

    /// Whether the player may toggle first-person mode with F2
    /// (`first-person.md` 5.1).
    pub fn can_change_fp(&self) -> bool {
        !self.connor_hands_off && !self.first_person_locked && !self.rope_first_person_lock
    }

    pub fn is_first_person_locked(&self) -> bool {
        self.first_person_locked || self.rope_first_person_lock
    }

    /// Whether Connor carries `INVITEM_TempleArmor` (`inventory.md` rule 8, T4-6).
    pub fn has_temple_armor(&self) -> bool {
        self.items
            .objects
            .iter()
            .any(|o| o.carried_by(crate::talk::CONNOR) && o.kind.eq_ignore_ascii_case("INVITEM_TempleArmor"))
    }

    pub fn set_first_person_state(&mut self, on: bool) {
        self.first_person = on;
    }

    /// Restores first-person state and lock from a save without emitting
    /// [`Request::SetFirstPersonMode`].
    pub fn restore_fp_state(&mut self, fp: bool, can_change: bool) {
        self.first_person = fp;
        self.first_person_locked = !can_change;
    }

    /// Forces third person for a temporary interaction (Talk, Push, ThrowRock,
    /// Tile teleport, etc.; `first-person.md` 5.2). Returns `was_fp` to pass
    /// to [`WorldState::force_third_person_pop`].
    pub fn force_third_person_push(&mut self, tag: &str) -> bool {
        let was_fp = self.first_person;
        self.first_person_locked = true;
        if was_fp {
            self.first_person = false;
            self.requests.push(Request::SetFirstPersonMode { on: false, at: tag.to_string() });
        }
        was_fp
    }

    /// Ends a temporary forced third-person scope started by
    /// [`WorldState::force_third_person_push`].
    pub fn force_third_person_pop(&mut self, was_fp: bool, tag: &str) {
        self.first_person_locked = false;
        if was_fp {
            self.first_person = true;
            self.requests.push(Request::SetFirstPersonMode { on: true, at: tag.to_string() });
        }
    }

    /// `setThirdPerson [1]` (`camera.md` "First person" rule 7), a toggle
    /// cutscenes call in pairs.
    fn set_third_person(&mut self, words: &[String], at: &str) -> String {
        let var = if self.world_name.is_empty() {
            "SetThirdPerson::WasFirstPerson".to_string()
        } else {
            format!("{}::SetThirdPerson::WasFirstPerson", self.world_name)
        };
        if self.first_person {
            self.first_person = false;
            self.first_person_locked = true;
            self.was_first_person = true;
            self.vars_out.push((var, "1".into()));
            self.requests.push(Request::SetFirstPersonMode { on: false, at: at.to_string() });
            self.note(format!("{at}: setThirdPerson: first person -> WasFirstPerson 1, F2 locked, switching to third person"));
            return "0".into();
        }
        if self.was_first_person {
            self.was_first_person = false;
            self.first_person_locked = false;
            self.first_person = true;
            self.vars_out.push((var, "0".into()));
            self.requests.push(Request::SetFirstPersonMode { on: true, at: at.to_string() });
            self.note(format!("{at}: setThirdPerson: WasFirstPerson 1 -> 0, F2 unlocked, back to first person"));
            return "0".into();
        }
        self.first_person_locked = !self.first_person_locked;
        let one = if words.get(1).is_some_and(|w| w == "1") {
            self.vars_out.push((var, "0".into()));
            " (setThirdPerson 1: variable set to 0)"
        } else {
            ""
        };
        self.note(format!(
            "{at}: setThirdPerson: third person, WasFirstPerson 0: the first-person key is now {}{one}",
            if self.first_person_locked { "locked" } else { "allowed" }
        ));
        "0".into()
    }

    /// `setFirstPerson` (`camera.md` rule 8, Batch 3): mirror-image toggle
    /// using the unprefixed global variable `SetFirstPerson::WasThirdPerson`.
    /// Requires exact 1 word.
    fn set_first_person(&mut self, words: &[String], at: &str) -> String {
        if words.len() != 1 {
            self.note(format!("{at}: usage: setFirstPerson (got {} word(s)); nothing", words.len()));
            return "0".into();
        }
        if !self.first_person {
            self.first_person = true;
            self.was_third_person = true;
            self.first_person_locked = true;
            self.forced_first_person = true;
            self.vars_out.push(("SetFirstPerson::WasThirdPerson".into(), "1".into()));
            self.requests.push(Request::SetFirstPersonMode { on: true, at: at.to_string() });
            self.note(format!("{at}: setFirstPerson: third person -> SetFirstPerson::WasThirdPerson 1, F2 locked, forced first person"));
        } else if self.forced_first_person {
            self.first_person = false;
            self.was_third_person = false;
            self.first_person_locked = false;
            self.forced_first_person = false;
            self.vars_out.push(("SetFirstPerson::WasThirdPerson".into(), "0".into()));
            self.requests.push(Request::SetFirstPersonMode { on: false, at: at.to_string() });
            self.note(format!("{at}: setFirstPerson: WasThirdPerson 1 -> SetFirstPerson::WasThirdPerson 0, F2 unlocked, back to third person"));
        } else {
            self.first_person_locked = !self.first_person_locked;
            self.note(format!(
                "{at}: setFirstPerson: already first person, WasThirdPerson 0: F2 key now {}",
                if self.first_person_locked { "locked" } else { "allowed" }
            ));
        }
        "0".into()
    }

    /// `KQConner::setRelDamage <fraction>` (`script-commands.md` rule 12a, Batch 3):
    /// computes `d = trunc(-level * 10 * fraction)` and sets `$CurRelDamage = d`,
    /// `$CurRelHealth = -d`.
    fn set_rel_damage(&mut self, words: &[String], at: &str) -> String {
        if words.len() != 2 {
            self.note(format!("{at}: usage: KQConner::setRelDamage <fraction>; nothing"));
            return "0".into();
        }
        let level = self.connor_stats.map_or(1, |c| c.level);
        let frac = number_value(&words[1]);
        let d = (-(level as f64) * 10.0 * frac).trunc() as i64;
        self.vars_out.push(("CurRelDamage".into(), d.to_string()));
        self.vars_out.push(("CurRelHealth".into(), (-d).to_string()));
        self.note(format!("{at}: KQConner::setRelDamage {}: level {level} -> CurRelDamage={d}, CurRelHealth={} (script-commands.md rule 12a)", words[1], -d));
        "0".into()
    }

    /// `KQConner::reduceHealth <fraction> <minFraction>` (`script-commands.md` rule 12k, Batch 7).
    fn reduce_health_cmd(&mut self, words: &[String], at: &str) -> String {
        if words.len() != 3 {
            self.note(format!("{at}: usage: KQConner::reduceHealth <fraction> <minFraction>; nothing"));
            return "0".into();
        }
        let frac = number_value(&words[1]);
        let min_frac = number_value(&words[2]);
        let Some(c) = self.connor_stats.as_mut() else {
            self.note(format!("{at}: KQConner::reduceHealth: no Connor stats"));
            return "0".into();
        };
        let level = c.level;
        let max_hp = (level * 10) as f64;
        let before = c.stats.0[0];
        let loss = (max_hp * frac).trunc() as i64;
        let after = if max_hp > 0.0 && ((before - loss) as f64) / max_hp < min_frac {
            (max_hp * min_frac).trunc() as i64
        } else {
            before - loss
        };
        c.stats.0[0] = after;
        self.connor_stats_events += 1;
        self.note(format!(
            "{at}: KQConner::reduceHealth {} {}: level {level} ({max_hp:.0} max) health {before} -> {after} (script-commands.md rule 12k)",
            words[1], words[2]
        ));
        if after < 0 {
            self.requests.push(Request::ConnorDies {
                kind: crate::fight::HitKind::Normal,
                now: false,
                at: at.to_string(),
            });
        }
        "0".into()
    }

    /// `KQObject::setFootStepSound <obj> <int>` (`script-commands.md` rule 12i, Batch 7).
    fn set_footstep_sound_cmd(&mut self, words: &[String], at: &str) -> String {
        if words.len() != 3 {
            self.note(format!("{at}: usage: KQObject::setFootStepSound <object> <int>; nothing"));
            return "0".into();
        }
        let name = words[1].clone();
        let sound = number_value(&words[2]) as i64;
        self.note(format!("{at}: KQObject::setFootStepSound {name} {sound} (script-commands.md rule 12i)"));
        self.requests.push(Request::SetFootStepSound { name, sound, at: at.to_string() });
        "0".into()
    }

    /// `KQCamera::setHeight2 <height>` (`script-commands.md` rule 12j, Batch 7).
    fn camera_set_height2_cmd(&mut self, words: &[String], at: &str) -> String {
        if words.len() != 2 {
            self.note(format!("{at}: usage: KQCamera::setHeight2 <height>; nothing"));
            return "0".into();
        }
        let height = number_value(&words[1]) as f32;
        self.note(format!("{at}: KQCamera::setHeight2 {height} (script-commands.md rule 12j)"));
        self.requests.push(Request::SetCameraHeight2 { height, at: at.to_string() });
        "0".into()
    }

    /// `KQCamera::setHeight <0|1>` (`script-commands.md` rule 12j, Batch 7).
    fn camera_set_height_cmd(&mut self, words: &[String], at: &str) -> String {
        if words.len() != 2 {
            self.note(format!("{at}: usage: KQCamera::setHeight <0|1>; nothing"));
            return "0".into();
        }
        let use_alt = number_value(&words[1]) != 0.0;
        self.note(format!("{at}: KQCamera::setHeight {}: {} (script-commands.md rule 12j)", words[1], if use_alt { "camHeight2" } else { "camHeight1" }));
        self.requests.push(Request::SetCameraHeight { use_alt, at: at.to_string() });
        "0".into()
    }

    /// `KQMonster::preSpecial <monsterName>` (`script-commands.md` rule 12b, Batch 3):
    /// turns ON current animation's interruptable flag and resets cached wanted to `"Stop"`.
    fn pre_special(&mut self, words: &[String], at: &str) -> String {
        if words.len() != 2 {
            self.note(format!("{at}: usage: KQMonster::preSpecial <monsterName>; nothing"));
            return "0".into();
        }
        let who = &words[1];
        if who.eq_ignore_ascii_case(CONNOR) {
            self.note(format!("{at}: KQMonster::preSpecial Connor: interruptable on, wanted 'Stop' (script-commands.md rule 12b)"));
            self.requests.push(Request::ConnorPreSpecial { at: at.to_string() });
            return "0".into();
        }
        let Some(i) = self.character_index(who) else {
            self.note(format!("{at}: KQMonster::preSpecial: can't find monster {who} (script-commands.md rule 12b)"));
            return "0".into();
        };
        let p = &mut self.anims[i].player;
        p.cut_short = true;
        p.waiting = Some(crate::named_anim::STOP_NAME.to_string());
        p.chosen = None;
        let name = p.name.clone();
        self.character_note(&name, format!("{at}: KQMonster::preSpecial: interruptable on, wanted 'Stop' (script-commands.md rule 12b)"));
        "0".into()
    }

    /// `KQConner::addImmunity <mask>` (`water.md` "Liquid damage" rule 5, Batch 3):
    /// bitwise-ORs `<mask>` into Connor's 16-bit liquid immunity mask.
    fn add_immunity(&mut self, words: &[String], at: &str) -> String {
        if words.len() != 2 {
            self.note(format!("{at}: usage: KQConner::addImmune  immuneValue"));
            return "0".into();
        }
        let mask = (number_value(&words[1]).trunc() as i64) as u16;
        self.connor_immunities |= mask;
        self.note(format!("{at}: KQConner::addImmunity {mask} (0x{mask:x}): connor immunities now 0x{:x} (water.md rule 5)", self.connor_immunities));
        "0".into()
    }

    /// The camera's spot list, flights and cuts (`camera.md` "Camera
    /// flights and cuts" rules 1, 3, 4): requests for the viewer's camera.
    /// `addCamLoc x y z [newlist]`; `flyToCamLoc x y z [seconds [endRoll]]`
    /// (`endRoll` only read with exactly those five numbers);
    /// `cutToCamLoc x y z [roll]`.
    fn cam_loc(&mut self, words: &[String], at: &str) -> String {
        let n = words.len() - 1;
        // camera.md rule 4b (Q180, I-7): at least 3 numbers (`addCamLoc`
        // exactly 3 or 4); every word read as C's `atof` (`-.6`, `5.`; no
        // number at its start = 0, no message).
        let add = words[0] == "KQCamera::addCamLoc";
        if n < 3 || (add && n > 4) {
            self.note(format!("{at}: usage: {} x y z …: '{}'", words[0], words.join(" ")));
            return "1".into();
        }
        let v = |i: usize| words.get(i).map(|w| c_atof(w) as f32);
        let p = [v(1).unwrap_or(0.0), v(2).unwrap_or(0.0), v(3).unwrap_or(0.0)];
        let at_s = at.to_string();
        let (line, request) = match words[0].as_str() {
            "KQCamera::addCamLoc" => {
                // `newlist` as a whole number (C `atoi`: `1.9` is 1).
                let newlist = words.get(4).is_some_and(|w| c_atof(w).trunc() != 0.0);
                (format!("spot ({:.0}, {:.0}, {:.0}){}", p[0], p[1], p[2], if newlist { ", a new list" } else { " added to the list" }), Request::CamSpot { spot: p, newlist, at: at_s })
            }
            "KQCamera::flyToCamLoc" => {
                // Rule 4b: seconds below 0 count as 0; the end roll only
                // with exactly 5 numbers.
                let seconds = v(4).map(|s| s.max(0.0));
                let end_roll = if n == 5 { v(5) } else { None };
                (
                    format!("fly to the nearest spot, aiming at ({:.0}, {:.0}, {:.0}), {}, end roll {:.3}", p[0], p[1], p[2], seconds.map_or("no seconds (5,000 per second)".into(), |s| format!("{s} s")), end_roll.unwrap_or(0.0)),
                    Request::CamFly { aim: p, seconds, end_roll, at: at_s },
                )
            }
            _ => {
                // Rule 4b: the roll only with exactly 4 numbers.
                let roll = if n == 4 { v(4).unwrap_or(0.0) } else { 0.0 };
                (format!("cut to the nearest spot, aiming at ({:.0}, {:.0}, {:.0}), roll {roll:.3}", p[0], p[1], p[2]), Request::CamCut { aim: p, roll, at: at_s })
            }
        };
        self.note(format!("{at}: {}: {line}", words[0]));
        self.requests.push(request);
        "0".into()
    }

    /// `KQCamera::shake <seconds> <xMax> <xPeriod> <zMax> <zPeriod>` (`camera.md`).
    fn cam_shake(&mut self, words: &[String], at: &str) -> String {
        let [_, sec, xm, xp, zm, zp] = words else {
            self.note(format!("{at}: usage: KQCamera::shake <seconds> <xMax> <xPeriod> <zMax> <zPeriod>; nothing"));
            return "0".into();
        };
        let (seconds, x_max, x_period, z_max, z_period) = (
            c_atof(sec) as f32,
            c_atof(xm) as f32,
            c_atof(xp) as f32,
            c_atof(zm) as f32,
            c_atof(zp) as f32,
        );
        self.note(format!("{at}: KQCamera::shake {seconds} {x_max} {x_period} {z_max} {z_period} (camera.md)"));
        self.requests.push(Request::CamShake { seconds, x_max, x_period, z_max, z_period, at: at.to_string() });
        "0".into()
    }

    /// `KQConner::JumpDir` (`anim-scripts.md` rule 29): 1 in the Jump
    /// state with `backJump`, 0 with `jump` or `runJump`; outside a jump 0
    /// and the usage text on the console.
    fn jump_dir(&mut self, at: &str) -> String {
        match self.connor_jump {
            Some(jump) => {
                let back = jump.eq_ignore_ascii_case("backJump");
                self.note(format!("{at}: KQConner::JumpDir: {} (Connor is in the Jump state with {jump})", u8::from(back)));
                u8::from(back).to_string()
            }
            None => {
                self.note(format!("{at}: KQConner::JumpDir: 0; console: \"returns 0 if forward, 1 if backward\" (Connor is not in the Jump state)"));
                "0".into()
            }
        }
    }

    /// `KQConner::endJump` (`anim-scripts.md` rule 28): in the Jump state a
    /// request that finishes the jump (gravity on, steps 325, cut short;
    /// no state change), result 1; otherwise the usage text on the console
    /// and 0.
    fn end_jump(&mut self, at: &str) -> String {
        match self.connor_jump {
            Some(jump) => {
                self.note(format!("{at}: KQConner::endJump: Connor's {jump} is finished (gravity on, steps 325, cut short; he stays in the Jump state)"));
                self.requests.push(Request::EndJump { at: at.to_string() });
                "1".into()
            }
            None => {
                self.note(format!("{at}: KQConner::endJump: 0; console: \"use when Connor is in the jump state to get him out of it\" (he is not in it)"));
                "0".into()
            }
        }
    }

    /// `KQConner::walkTo x y [<who> <c> <d>]`, `KQConner::runTo …` and
    /// `pointAndCue x y z [<who> <c> <d>]` (`anim-scripts.md` rules
    /// 24–25): a request for Connor. Without `<who>` no cue is sent
    /// (`walkTo x y`, 6 lines in the data); a missing `<c>` or `<d>` is 0.
    fn connor_auto(&mut self, words: &[String], at: &str) -> String {
        use crate::connor_auto::{AutoKind, AutoMove, Cue};
        let point = words[0] == "pointAndCue";
        let numbers = if point { 3 } else { 2 };
        let ok = words.len() > numbers && words[1..=numbers].iter().all(|w| looks_like_number(w));
        if !ok {
            self.note(format!("{at}: usage: {} x y{} [<who> <cue> <data>]: '{}'", words[0], if point { " z" } else { "" }, words.join(" ")));
            return "1".into();
        }
        let target = [number_value(&words[1]) as f32, number_value(&words[2]) as f32];
        let kind = if point { AutoKind::Point } else { AutoKind::Walk { run: words[0] == "KQConner::runTo" } };
        let rest = &words[numbers + 1..];
        // `walkTo` / `runTo` with an object but not both cue numbers (4 or
        // 5 words): a console line, the walk, no cue (rule 24, Q94 d).
        if !point && (1..3).contains(&rest.len()) {
            self.note(format!("{at}: {}: console: \"must have objName...\" (an object without both cue numbers): the walk happens, no cue", words[0]));
        }
        let cue = rest.first().filter(|_| point || rest.len() >= 3).map(|who| Cue {
            who: who.clone(),
            c: rest.get(1).cloned().unwrap_or_else(|| "0".into()),
            d: rest.get(2).cloned().unwrap_or_else(|| "0".into()),
        });
        let then = cue.as_ref().map_or("no cue (no object named)".to_string(), |c| format!("then KQCueEvent {} {} to {}", c.c, c.d, c.who));
        self.note(format!("{at}: {}: Connor {} ({:.0}, {:.0}), {then}", words[0], if point { "turns to face" } else { "turns, then goes straight ahead to" }, target[0], target[1]));
        self.requests.push(Request::ConnorAuto { auto: AutoMove::new(kind, target, cue), at: at.to_string() });
        "0".into()
    }

    /// `loadKQ <file>` while playing (`objects.md` "Where a world's objects
    /// come from" rule 6, Q90): a file prepared at the start comes into the
    /// world as at the start (a sound starts at once) and its script gets
    /// `Init` at once, during this line. A name still used by a live
    /// object, or deleted during this same event (`clicking.md` rule 22):
    /// the original stops with a fatal error; we log an error and refuse
    /// the load. With a name or a position on the line, or a file not
    /// prepared: not done (logged).
    pub(crate) fn load_kq(&mut self, words: &[String], at: &str) -> String {
        let Some(file) = words.get(1) else {
            self.note(format!("{at}: usage: loadKQ <file> [name [x y z [rx ry rz]]]"));
            return "1".into();
        };
        let key = file.rsplit(['/', '\\']).next().unwrap_or(file).to_ascii_lowercase();
        // T4-5: runtime `loadKQ` of a preloaded `KQEmitter` (`lucfire.kq`).
        if let Some(emitter_name) = self.emitter_templates.get(&key).cloned() {
            self.deleted.remove(&emitter_name.to_ascii_lowercase());
            self.note(format!("{at}: loadKQ {file}: runtime emitter [{emitter_name}] spawned (T4-5)"));
            self.requests.push(Request::SpawnEmitter { file: key, follow: String::new(), at: at.to_string() });
            return "0".into();
        }
        // M5 5d-2: a name or a place on the line, or no prepared copy: a
        // new copy of its template.
        if words.len() > 2 || !self.dormant.contains_key(&key) {
            if let Some(t) = self.templates.get(&key).cloned() {
                return self.load_copy(&key, t, words, at);
            }
        }
        // M6 6e-6c: a portal file (the teleporters' `GAME/Kq/*tele.kq`).
        if let Some(keys) = self.portal_files.get(&key).cloned() {
            return self.load_portal(&key, keys, words, at);
        }
        if words.len() > 2 {
            self.note(format!("{at}: loadKQ {}: a name or position while playing, and no template of {file}: not done", words[1..].join(" ")));
            return "0".into();
        }
        let Some((name, script)) = self.dormant.get(&key).cloned() else {
            self.note(format!("{at}: loadKQ {file}: no copy prepared at the start (already loaded, or not found): not done"));
            return "0".into();
        };
        let lower = name.to_ascii_lowercase();
        let live = self.known.contains(&lower) && !self.deleted.contains(&lower);
        if live || self.deleted_this_event.contains(&lower) {
            let why = if live { "a live object already has that name" } else { "its name was deleted in this same event and is not free yet" };
            self.note(format!("{at}: ERROR loadKQ {file}: {why} ({name}): the original stops with a fatal error; load refused"));
            return "1".into();
        }
        self.dormant.remove(&key);
        self.loaded_dormant.insert(lower.clone(), (key.clone(), name.clone(), script.clone()));
        self.prior_gone.remove(&lower);
        self.deleted.remove(&lower);
        if !self.came_in.iter().any(|(_, n)| n.eq_ignore_ascii_case(&name)) {
            self.came_in.push((key.clone(), name.clone()));
        }
        self.loading.insert(lower.clone());
        self.known.insert(lower);
        // A trap: its box is in place from now on (it was off since the start).
        let trap = match self.trap_index(&name) {
            Some(i) => {
                self.traps[i].gone = false;
                // traps.md rule 15a (D-9a): held until it is handed over.
                let now = self.now();
                self.queue.send(now, 0.0, &name, TRAP_LOOKUP, &[], &format!("trap {name} entered the world ({at}: loadKQ; traps.md rule 15a)"));
                "; its trap box is in place now (traps.md rules 1, 2)"
            }
            None => "",
        };
        self.note(format!("{at}: loadKQ {file}: {name} comes into the world (as at the start){}{trap}", if script.is_some() { "; its script gets Init now" } else { "; no script" }));
        // A character brought in by a script can speak, as the ones placed
        // at the start (`talking.md` rule 6; found 2026-10-22: Castle
        // Daventry's `mirror.cs` loads `lucreto.kq`, then has him speak).
        if let Some(k) = self.dormant_monsters.iter().position(|m| m.name.eq_ignore_ascii_case(&name)) {
            let m = self.dormant_monsters.remove(k);
            self.note(format!("{at}: loadKQ {file}: {} is a character: it can speak now (talking.md rule 6)", m.name));
            self.monsters.push(m);
        }
        // Its click box, made at the start and off until now (as a
        // character placed at the start: doors.md rule 10, clicking.md).
        if let Some(c) = self.clickables.iter_mut().find(|c| c.gone && c.name.eq_ignore_ascii_case(&name)) {
            c.gone = false;
            self.note(format!("{at}: loadKQ {file}: {name} can be clicked now (its box from the start)"));
        }
        self.requests.push(Request::Load { file: key, name: name.clone(), at: at.to_string() });
        if let Some(script) = script {
            self.calls_out.push((script, vec![name, "Init".into()]));
        }
        "0".into()
    }

    /// `KQMonster::add <name> <type> …` while playing (K-2,
    /// `characters.md` rule 3): a new character copied from the prototype
    /// the loader made from this line, every time it runs. A live `<name>`
    /// is the original's fatal error: refused.
    fn monster_add(&mut self, words: &[String], at: &str) -> String {
        let Some(name) = words.get(1).cloned() else {
            self.note(format!("{at}: usage: KQMonster::add <name> <type> [18 more fields]; nothing"));
            return "1".into();
        };
        let lower = name.to_ascii_lowercase();
        let Some(proto) = self.add_prototypes.get(&lower).cloned() else {
            self.note(format!("{at}: KQMonster::add {name}: no prototype from the start (its line was not found in the scripts); not made"));
            return "0".into();
        };
        let live = self.known.contains(&lower) && !self.deleted.contains(&lower) && self.anims.iter().any(|a| !a.gone && a.player.name.eq_ignore_ascii_case(&name));
        if live || self.deleted_this_event.contains(&lower) {
            let why = if live { "a live object already has that name" } else { "its name was deleted in this same event and is not free yet" };
            self.note(format!("{at}: ERROR KQMonster::add {name}: {why}: the original stops with a fatal error; refused"));
            return "1".into();
        }
        let script = self.dormant_monsters.iter().find(|m| m.name.eq_ignore_ascii_case(&proto)).and_then(|m| m.script.clone());
        let p = self.dormant_monsters.iter().find(|m| m.name.eq_ignore_ascii_case(&proto)).map_or([0.0; 3], |m| m.position);
        self.known.insert(lower.clone());
        self.deleted.remove(&lower);
        self.prior_gone.remove(&lower);
        let mut extra = Vec::new();
        if let Some(c) = self.clickables.iter().find(|c| c.name.eq_ignore_ascii_case(&proto)).cloned() {
            self.clickables.push(Clickable { name: name.clone(), gone: false, ..c });
            extra.push("clickable");
        }
        if let Some(m) = self.dormant_monsters.iter().find(|m| m.name.eq_ignore_ascii_case(&proto)).cloned() {
            self.monsters.retain(|o| !o.name.eq_ignore_ascii_case(&name));
            self.monsters.push(Monster { name: name.clone(), ..m });
            extra.push("can speak");
        }
        self.note(format!(
            "{at}: KQMonster::add {name}: a new copy of {proto} comes into the world at ({:.0}, {:.0}, {:.0}){}{} (characters.md rule 3)",
            p[0],
            p[1],
            p[2],
            if extra.is_empty() { String::new() } else { format!("; {}", extra.join(", ")) },
            if script.is_some() { "; its script gets Init" } else { "" }
        ));
        self.requests.push(Request::SpawnCharacter { prototype: proto, name: name.clone(), at: at.to_string() });
        if let Some(script) = script {
            self.calls_out.push((script, vec![name, "Init".into()]));
        }
        "0".into()
    }

    /// `loadKQ <portal file> [name ...]` while playing (M6 6e-6c,
    /// `magic-map.md` rule 39: the teleport scripts load the shown world's
    /// `TeleportPortalKQ` at their pad, then start the Portal state with
    /// `$ObjectName`): the portal is known by its new name (`@`: the next
    /// `NoName<n>`); `$ObjectName` is set. It is not drawn (its model is a
    /// marker, `clicker.kqs`) and has no collider (`colliderType=0`).
    fn load_portal(&mut self, key: &str, mut keys: kq8_data::magic_map::PortalKeys, words: &[String], at: &str) -> String {
        let name = match words.get(2).map(String::as_str) {
            None | Some("same") => keys.name.clone(),
            Some("@") => self.items.next_name(),
            Some(n) => n.to_string(),
        };
        let lower = name.to_ascii_lowercase();
        if self.known.contains(&lower) && !self.deleted.contains(&lower) {
            self.note(format!("{at}: ERROR loadKQ {key}: a live object already has that name ({name}): load refused"));
            return "1".into();
        }
        self.deleted.remove(&lower);
        self.known.insert(lower.clone());
        keys.name = name.clone();
        self.note(format!("{at}: loadKQ {key}: the portal {name} to {:?} (magic-map.md rule 39); $ObjectName = {name}", keys.world));
        self.portals.insert(lower, keys);
        self.vars_out.push(("ObjectName".into(), name));
        "0".into()
    }

    /// The portal files a script may load while playing, by lower-case
    /// file name (M6 6e-6c), from the viewer at the start.
    pub fn set_portal_files(&mut self, files: impl IntoIterator<Item = (String, kq8_data::magic_map::PortalKeys)>) {
        self.portal_files.extend(files.into_iter().map(|(f, k)| (f.to_ascii_lowercase(), k)));
    }

    /// The template files (M5 5d-2), from the viewer at the start.
    pub fn set_templates(&mut self, t: impl IntoIterator<Item = (String, Template)>) {
        self.templates.extend(t.into_iter().map(|(f, t)| (f.to_ascii_lowercase(), t)));
    }

    /// `loadObject <name> <file> [x y z [rx ry rz]]` (`anim-scripts.md`
    /// rule 34, Q157): `.kqs` / `.dts` make a plain object with no
    /// animation, script or sound, not solid and not clickable: drawn as
    /// the corpses are (`fighting.md` rule 32, made the same way). Missing
    /// numbers are 0; `@` gives `NoName<n>`; no duplicate check; z −1 / −2:
    /// the ground height (inferred by A).
    fn load_object(&mut self, words: &[String], at: &str) -> String {
        let [_, name, file, rest @ ..] = words else {
            self.note(format!("{at}: usage: loadObject <name> <file> [x y z [rx ry rz]]; nothing"));
            return "1".into();
        };
        let ext = file.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_ascii_lowercase());
        if ext != "kqs" && ext != "dts" {
            let what = if ext == "dig" { "a building (not done)" } else { "unknown object" };
            self.note(format!("{at}: loadObject {name} {file}: {what} '{ext}'; nothing made"));
            return "1".into();
        }
        let name = if name.starts_with('@') { self.items.next_name() } else { name.clone() };
        let n: Vec<f32> = (0..6).map(|k| rest.get(k).filter(|w| looks_like_number(w)).map_or(0.0, |w| number_value(w) as f32)).collect();
        let mut position = [n[0], n[1], n[2]];
        if position[2] == -1.0 || position[2] == -2.0 {
            match self.heights.as_ref().and_then(|h| h(position[0], position[1], position[2] == -1.0)) {
                Some(g) => position[2] = g,
                None => self.note(format!("{at}: loadObject {name}: z {} at ({:.0}, {:.0}): no ground height known; kept", position[2], position[0], position[1])),
            }
        }
        let rotation = kq8_data::objects::rotation([n[3], n[4], n[5]]);
        self.corpses.push(crate::fight::Corpse { name: name.clone(), shape: file.clone(), position, rotation, loaded: true, solid: false });
        // A world object by that name now (`deleteObject` finds it).
        let key = name.to_ascii_lowercase();
        self.deleted.remove(&key);
        self.known.insert(key);
        self.note(format!(
            "{at}: loadObject {name} {file}: a still plain object at ({:.0}, {:.0}, {:.0}) turned ({:.3}, {:.3}, {:.3}); no script, not solid, not clickable (anim-scripts.md rule 34)",
            position[0], position[1], position[2], n[3], n[4], n[5]
        ));
        "0".into()
    }

    /// `loadKQ <file> [name [x y z [rx ry rz]]]` making a new copy of a
    /// template (M5 5d-2; `objects.md` rules 2, 6; `anim-scripts.md` rule
    /// 12): the name (`same` or none: the file's; `@`: `NoName<n>` now; else
    /// that name), the place (x y z and the angles, 0 0 0 if missing,
    /// replace the file's; z −1 / −2: the floor / surface height), refused
    /// for a name in use as today; `$ObjectName` set; the object is in the
    /// world at once (core side), its script gets `Init` now, and the
    /// viewer is asked to draw it.
    fn load_copy(&mut self, key: &str, t: Template, words: &[String], at: &str) -> String {
        let name = match words.get(2).map(String::as_str) {
            None | Some("same") => t.name.clone(),
            Some("@") => self.items.next_name(),
            Some(n) => n.to_string(),
        };
        let lower = name.to_ascii_lowercase();
        let live = self.known.contains(&lower) && !self.deleted.contains(&lower);
        if live || self.deleted_this_event.contains(&lower) {
            let why = if live { "a live object already has that name" } else { "its name was deleted in this same event and is not free yet" };
            self.note(format!("{at}: ERROR loadKQ {key}: {why} ({name}): the original stops with a fatal error; load refused"));
            return "1".into();
        }
        let num = |k: usize| words.get(k).filter(|w| looks_like_number(w)).map(|w| number_value(w) as f32);
        let placement = match (num(3), num(4), num(5)) {
            (Some(x), Some(y), Some(mut z)) => {
                if z == -1.0 || z == -2.0 {
                    match self.heights.as_ref().and_then(|h| h(x, y, z == -1.0)) {
                        Some(g) => z = g,
                        None => self.note(format!("{at}: loadKQ {key}: z {z} at ({x:.0}, {y:.0}): no ground height known; kept")),
                    }
                }
                let angles = [num(6).unwrap_or(0.0), num(7).unwrap_or(0.0), num(8).unwrap_or(0.0)];
                Placement { rotation: kq8_data::objects::rotation(angles), position: [x, y, z] }
            }
            _ => t.placement,
        };
        self.spawn_prepared_copy(key, t, &name, placement, at, true);
        "0".into()
    }

    /// `loadAnim` (`script-commands.md` rule 11, Edge cases): spawns a live
    /// `KQAnimOnce` (`deleteWhenDone = 0` initially), sets `$ObjectName`,
    /// snaps `z == -1 / -2` synchronously via `heights`, and asks the viewer
    /// to draw it.
    fn load_anim(&mut self, words: &[String], at: &str) -> String {
        let Some(raw_name) = words.get(1) else {
            self.note(format!("{at}: usage: loadAnim <name> <file> ...; nothing"));
            return "1".into();
        };
        let Some(file) = words.get(2) else {
            self.note(format!("{at}: usage: loadAnim <name> <file> ...; nothing"));
            return "1".into();
        };
        let key = file.rsplit(['/', '\\']).next().unwrap_or(file).to_ascii_lowercase();
        let ext = key.rsplit_once('.').map_or("", |(_, e)| e);
        enum Form {
            Shape { anim_pos: f32, time_scale: f32, cyclic: bool, interruptable: bool, rest_start: usize },
            Anm { loop_name: String, rest_start: usize },
        }
        let form = match ext {
            "kqs" | "dts" => {
                if !(7..=13).contains(&words.len()) {
                    self.note(format!("{at}: usage: loadAnim <name> <file.kqs|.dts> <animPos> <timeScale> <cyclic> <interruptable> [x y z [rx ry rz]]; nothing"));
                    return "1".into();
                }
                Form::Shape {
                    anim_pos: number_value(&words[3]) as f32,
                    time_scale: number_value(&words[4]) as f32,
                    cyclic: number_value(&words[5]) != 0.0,
                    interruptable: number_value(&words[6]) != 0.0,
                    rest_start: 7,
                }
            }
            "anm" => {
                if !(4..=10).contains(&words.len()) {
                    self.note(format!("{at}: usage: loadAnim <name> <file.anm> <loopName> [x y z [rx ry rz]]; nothing"));
                    return "1".into();
                }
                Form::Anm { loop_name: words[3].clone(), rest_start: 4 }
            }
            _ => {
                self.note(format!("{at}: loadAnim {raw_name} {file}: expected .kqs, .dts or .anm; nothing"));
                return "1".into();
            }
        };
        let name = if raw_name == "@" { self.items.next_name() } else { raw_name.clone() };
        let lower = name.to_ascii_lowercase();
        let live = self.known.contains(&lower) && !self.deleted.contains(&lower);
        if live || self.deleted_this_event.contains(&lower) {
            let why = if live { "a live object already has that name" } else { "its name was deleted in this same event and is not free yet" };
            self.note(format!("{at}: ERROR loadAnim {file}: {why} ({name}): refused"));
            return "1".into();
        }
        let rest_start = match &form {
            Form::Shape { rest_start, .. } | Form::Anm { rest_start, .. } => *rest_start,
        };
        let rest = &words[rest_start..];
        let num = |k: usize| rest.get(k).filter(|w| looks_like_number(w)).map_or(0.0, |w| number_value(w) as f32);
        let mut position = [num(0), num(1), num(2)];
        if position[2] == -1.0 || position[2] == -2.0 {
            match self.heights.as_ref().and_then(|h| h(position[0], position[1], position[2] == -1.0)) {
                Some(g) => position[2] = g,
                None => self.note(format!("{at}: loadAnim {name}: z {} at ({:.0}, {:.0}): no ground height known; kept", position[2], position[0], position[1])),
            }
        }
        let angles = [num(3), num(4), num(5)];
        let placement = Placement { rotation: kq8_data::objects::rotation(angles), position };
        let template_player = self.templates.get(&key).and_then(|t| match &t.kind {
            TemplateKind::Anim(p) => Some((**p).clone()),
            TemplateKind::Still { .. } | TemplateKind::Trap(_) => None,
        });
        let fallback = |mov_name: &str, start: f32, speed: f32, repeat: bool, cut_short: bool| {
            let mut p = NamedAnimPlayer::new(
                &name,
                vec![crate::door::DoorMovement {
                    name: mov_name.to_string(),
                    start,
                    speed,
                    repeat,
                    cut_short,
                    play_time: 1.0,
                    frame_steps: vec![crate::door::identity(); 15],
                    first_in_file: true,
                    frame_parts: Vec::new(),
                    cues: Vec::new(),
                    transitions: Vec::new(),
                }],
                0,
                placement,
            );
            p.started_this_update = true;
            p
        };
        let mut player = match form {
            Form::Shape { anim_pos, time_scale, cyclic, interruptable, .. } => {
                let mut p = template_player.unwrap_or_else(|| fallback(&key, anim_pos, time_scale, cyclic, interruptable));
                if let Some(m) = p.movements.first_mut() {
                    m.name = key.clone();
                    m.start = anim_pos;
                    m.speed = time_scale;
                    m.repeat = cyclic;
                    m.cut_short = interruptable;
                }
                p.current = 0;
                p.current_name = key.clone();
                p.phase = anim_pos;
                p.playing = time_scale != 0.0;
                p.cut_short = interruptable;
                p
            }
            Form::Anm { loop_name, .. } => {
                let mut p = template_player.unwrap_or_else(|| fallback(&loop_name, 0.0, 1.0, false, false));
                p.start(&loop_name);
                p
            }
        };
        player.name = name.clone();
        player.base = placement;
        player.once = true;
        player.delete_when_done = false;
        player.waiting = None;
        player.started_this_update = true;
        self.deleted.remove(&lower);
        self.known.insert(lower);
        self.anims.push(AnimObject { player, script: None, gone: false, character: None, translucency: None, boulder: None, lava_tile: None, push_tile: None });
        self.vars_out.push(("ObjectName".into(), name.clone()));
        self.note(format!(
            "{at}: loadAnim {name} {file}: KQAnimOnce at ({:.0}, {:.0}, {:.0}) turned ({:.3}, {:.3}, {:.3}) (script-commands.md rule 11)",
            position[0], position[1], position[2], angles[0], angles[1], angles[2]
        ));
        self.requests.push(Request::Spawn { file: key, name, placement, at: at.to_string() });
        "0".into()
    }

    /// Spawns auto-deleted `swmpgas.kqs` above a `KQSwampTile` (`tile-puzzle.md` rules 39–40).
    pub fn spawn_swamp_gas(&mut self, height_num: i32, tile_pos: [f32; 3], at: &str) -> String {
        let name = self.items.next_name();
        let lower = name.to_ascii_lowercase();
        let pos = [tile_pos[0], tile_pos[1], tile_pos[2] + crate::swamp_tile::gas_z_offset(height_num)];
        let placement = Placement::at(pos);
        let key = crate::swamp_tile::GAS_FILE;
        let template_player = self.templates.get(key).and_then(|t| match &t.kind {
            TemplateKind::Anim(p) => Some((**p).clone()),
            TemplateKind::Still { .. } | TemplateKind::Trap(_) => None,
        });
        let mut player = template_player.unwrap_or_else(|| {
            let mut p = NamedAnimPlayer::new(
                &name,
                vec![crate::door::DoorMovement {
                    name: crate::named_anim::STOP_NAME.to_string(),
                    start: 0.0,
                    speed: 1.0,
                    repeat: false,
                    cut_short: false,
                    play_time: 1.0,
                    frame_steps: vec![crate::door::identity(); 15],
                    first_in_file: true,
                    frame_parts: Vec::new(),
                    cues: Vec::new(),
                    transitions: Vec::new(),
                }],
                0,
                placement,
            );
            p.started_this_update = true;
            p
        });
        if let Some(m) = player.movements.first_mut() {
            m.speed = 1.0;
            m.repeat = false;
        }
        player.name = name.clone();
        player.base = placement;
        player.current = 0;
        player.phase = 0.0;
        player.playing = true;
        player.once = true;
        player.delete_when_done = true;
        player.waiting = None;
        player.started_this_update = true;
        self.deleted.remove(&lower);
        self.known.insert(lower);
        self.anims.push(AnimObject { player, script: None, gone: false, character: None, translucency: None, boulder: None, lava_tile: None, push_tile: None });
        self.requests.push(Request::Spawn { file: key.into(), name: name.clone(), placement, at: at.to_string() });
        name
    }

    /// Spawns a copy of prepared template `file` named `name` at `placement`
    /// (`false` if no such template exists; U-11 chain pieces also call this).
    pub(crate) fn spawn_template(&mut self, file: &str, name: &str, placement: Placement, at: &str) -> bool {
        let key = file.to_ascii_lowercase();
        let Some(t) = self.templates.get(&key).cloned() else { return false };
        self.spawn_prepared_copy(&key, t, name, placement, at, false);
        true
    }

    fn spawn_prepared_copy(&mut self, key: &str, t: Template, name: &str, placement: Placement, at: &str, set_object_name: bool) {
        let lower = name.to_ascii_lowercase();
        self.deleted.remove(&lower);
        // objects.md "Dithered objects" rule 8 (Q165): every class applies
        // its file's `dithered=` when it is added to the world.
        if t.dithered != 0 {
            self.dithered.insert(lower.clone(), t.dithered);
            self.note(format!("{at}: loadKQ {key}: {name} dithered={} from its file (objects.md \"Dithered objects\" rule 8)", t.dithered));
        } else {
            self.dithered.remove(&lower);
        }
        self.known.insert(lower);
        let what = match &t.kind {
            TemplateKind::Anim(p) => {
                let mut player = (**p).clone();
                player.name = name.to_string();
                player.base = placement;
                self.anims.push(AnimObject { player, script: t.script.clone(), gone: false, character: None, translucency: None, boulder: None, lava_tile: None, push_tile: None });
                "animated"
            }
            TemplateKind::Still { bounds: Some((min, max)), collision_type } => {
                let mut c = Clickable::plain(name, &t.class, *min, *max, placement, *collision_type);
                c.script = t.script.clone();
                self.clickables.push(c);
                "still, with its box"
            }
            TemplateKind::Still { bounds: None, .. } => "still, no box",
            TemplateKind::Trap(ts) => {
                let mut settings = (**ts).clone();
                settings.name = name.to_string();
                settings.position = placement.position;
                let (min, max) = crate::trap::rotate_bounds(settings.min, settings.max, &placement.rotation);
                settings.min = min;
                settings.max = max;
                self.traps.push(crate::trap::Trap::new(settings));
                "trap"
            }
        };
        if set_object_name {
            let a = angles_of(&placement.rotation);
            let p = placement.position;
            let spec = format!("{key} {name} {} {} {} {} {} {}", p[0], p[1], p[2], a[0], a[1], a[2]);
            self.came_in.push((spec, name.to_string()));
            self.vars_out.push(("ObjectName".into(), name.to_string()));
        }
        let p = placement.position;
        if set_object_name {
            self.note(format!(
                "{at}: loadKQ {key}: a new copy {name} ({what}) at ({:.0}, {:.0}, {:.0}); $ObjectName = {name}{} (objects.md rules 2, 6)",
                p[0],
                p[1],
                p[2],
                if t.script.is_some() { "; its script gets Init now" } else { "; no script" }
            ));
        } else {
            self.note(format!("{at}: spawn_template {key}: a new copy {name} ({what}) at ({:.0}, {:.0}, {:.0})", p[0], p[1], p[2]));
        }
        self.requests.push(Request::Spawn { file: key.to_ascii_lowercase(), name: name.to_string(), placement, at: at.to_string() });
        if let Some(script) = t.script {
            self.calls_out.push((script, vec![name.to_string(), "Init".into()]));
        }
    }

    /// `goldCoinPersists 0|1` (`inventory.md` rule 12, M4 4c-4): while on,
    /// coins accepted from the hand stay there; 0 also empties the hand at
    /// once.
    /// `KQObject::dither <name> 0|1` (`potions.md` rule 31: the keep wall
    /// "becomes see-through"): kept for the viewer. STAND-IN (Q144): how a
    /// dithered object is drawn is not described; the viewer draws it half
    /// see-through.
    /// `KQObject::dither <name> <mode>` (`objects.md` "Dithered objects"
    /// rules 1-5, Q144): 0 none, 1 dithered (a screen-door texture), 2
    /// "justTrans" (the colour key only), 3 stored, no change to the look.
    fn dither(&mut self, words: &[String], at: &str) -> String {
        let [_, name, v] = words else {
            self.note(format!("{at}: usage: KQObject::dither <name> 0|1|2; nothing"));
            return "1".into();
        };
        if !self.known.contains(&name.to_ascii_lowercase()) {
            self.note(format!("{at}: KQObject::dither cannot find '{name}'"));
            return "1".into();
        }
        let mode = (number_value(v) as i64).clamp(0, 3) as u8;
        if mode == 0 {
            self.dithered.remove(&name.to_ascii_lowercase());
        } else {
            self.dithered.insert(name.to_ascii_lowercase(), mode);
        }
        let look = match mode {
            0 => "as before (texture loaded again, no colour key)",
            1 => "dithered: about 1 texel in 4 drawn, black not drawn, full brightness",
            2 => "colour key only: black texels not drawn, full brightness",
            _ => "mode 3 stored, the look unchanged",
        };
        self.item_note(format!("{at}: KQObject::dither {name} {mode}: {look} (objects.md \"Dithered objects\", Q144)"));
        "0".into()
    }

    /// `KQObject::changeBmp <obj> <oldBmp> <newBmp>` / `<obj> normal`
    /// (`characters.md` rule 4a): the object's one remembered pair, drawn
    /// by the viewer; `normal` drops it. Unknown object: a console line.
    fn change_bmp(&mut self, words: &[String], at: &str) -> String {
        let (name, pair) = match words {
            [_, name, n] if n.eq_ignore_ascii_case("normal") => (name, None),
            [_, name, old, new] => (name, Some((old.clone(), new.clone()))),
            _ => {
                self.note(format!("{at}: usage: KQObject::changeBmp <obj> <oldBmp> <newBmp> | <obj> normal; nothing"));
                return "1".into();
            }
        };
        let key = name.to_ascii_lowercase();
        if !self.known.contains(&key) || self.deleted.contains(&key) {
            self.note(format!("{at}: KQObject::changeBmp cannot find '{name}' (characters.md rule 4a)"));
            return "1".into();
        }
        let line = match pair {
            Some((old, new)) => {
                let l = format!("{name}: textures first named {old} drawn as {new}");
                self.bmp_swaps.insert(key, vec![(old, new)]);
                l
            }
            None => {
                self.bmp_swaps.remove(&key);
                format!("{name}: normal: its model's own textures again")
            }
        };
        self.item_note(format!("{at}: KQObject::changeBmp {line} (characters.md rule 4a)"));
        "0".into()
    }

    /// The seven cross-world flags known to `getConnorFlag` /
    /// `setConnorFlag` (`script-commands.md` rule 10).
    pub const CONNOR_FLAGS: [&str; 7] = [
        "BeenToCastle",
        "MetGirlInDC",
        "SageGnomeEarnedTeleport",
        "SawSwampVision",
        "KnowAboutFeather",
        "InTemple4",
        "UsedElevator",
    ];

    /// `setConnorFlag <flag> 0|1`: every flag is kept on Connor
    /// (`world-change.md` rule 17); only `InTemple4` changes a rule
    /// (`potions.md` rule 19, `temple4/kq/archon.cs`).
    fn set_connor_flag(&mut self, words: &[String], at: &str) -> String {
        let (Some(flag), Some(v)) = (words.get(1), words.get(2).filter(|v| looks_like_number(v))) else {
            self.note(format!("{at}: usage: setConnorFlag <flag> 0|1; nothing"));
            return "1".into();
        };
        let key = Self::CONNOR_FLAGS
            .iter()
            .find(|k| k.eq_ignore_ascii_case(flag))
            .map(|&s| s.to_string())
            .or_else(|| self.connor_flags.keys().find(|k| k.eq_ignore_ascii_case(flag)).cloned())
            .unwrap_or_else(|| flag.clone());
        let on = number_value(v) != 0.0;
        self.connor_flags.insert(key.clone(), on);
        if key.eq_ignore_ascii_case("SageGnomeEarnedTeleport") {
            self.map_marks.sage_gnome = on;
        }
        if !key.eq_ignore_ascii_case("InTemple4") {
            self.note(format!("{at}: setConnorFlag {key} {v}: kept on Connor (world-change.md rule 17)"));
            return "0".into();
        }
        self.connor_in_temple4 = on;
        self.item_note(format!("{at}: setConnorFlag InTemple4 {}: the shield gives half its raise per hit, at most 85 (potions.md rule 19)", u8::from(self.connor_in_temple4)));
        "0".into()
    }

    /// `getConnorFlag <flagName>` (`script-commands.md` rule 10): exact 2
    /// words (else error + `"0"`), case-insensitive match across the seven
    /// Connor flags; `"1"` if set, `"0"` if clear or unknown.
    fn get_connor_flag(&mut self, words: &[String], at: &str) -> String {
        let [_, flag] = words else {
            self.note(format!("{at}: ERROR getConnorFlag: expected 2 words (getConnorFlag <flagName>); 0"));
            return "0".into();
        };
        let Some(&canon) = Self::CONNOR_FLAGS.iter().find(|k| k.eq_ignore_ascii_case(flag)) else {
            self.note(format!("{at}: ERROR getConnorFlag: unknown flag '{flag}'; 0"));
            return "0".into();
        };
        let set = self.connor_flags.iter().find(|(k, _)| k.eq_ignore_ascii_case(canon)).is_some_and(|(_, &v)| v)
            || (canon.eq_ignore_ascii_case("SageGnomeEarnedTeleport") && self.map_marks.sage_gnome);
        let r = u8::from(set);
        self.note(format!("{at}: getConnorFlag {canon}: {r} (script-commands.md rule 10)"));
        r.to_string()
    }

    /// `mouseAction <time> <x> <y> <click>` (`script-commands.md` rule 12):
    /// exact 5 words; never moves the OS pointer ("Do not reproduce"), and
    /// hides the top bar when `y > 60` (`Daventry/ax.cs`: `0 0 480 0`).
    fn mouse_action(&mut self, words: &[String], at: &str) -> String {
        let [_, time, x, y, click] = words else {
            self.note(format!("{at}: usage: mouseAction <time> <x> <y> <click>; nothing"));
            return "0".into();
        };
        let y_val = number_value(y);
        let slide = if y_val > 60.0 {
            self.gui_orders.push(GuiOrder::Set { group: crate::panels::Group::Top, on: false, at: at.to_string() });
            "; top bar slides away (y > 60)"
        } else {
            ""
        };
        self.note(format!("{at}: mouseAction {time} {x} {y} {click}: OS pointer not moved (Do not reproduce){slide} (script-commands.md rule 12)"));
        "0".into()
    }

    /// `KQGame::selectScreen <id>` (`interface.md` rule 3a): logs UI screen switch `0`..`8`.
    fn select_screen(&mut self, words: &[String], at: &str) -> String {
        const SCREENS: [&str; 9] = ["Main Menu", "Game Play", "Options", "Loading", "Graphics", "Load Game", "Save Game", "Key Remap", "Credits"];
        match words {
            [_, id] if looks_like_number(id) => {
                let n = number_value(id).trunc() as i64;
                let what = usize::try_from(n).ok().and_then(|i| SCREENS.get(i)).copied().unwrap_or("out of range (ignored)");
                self.note(format!("{at}: KQGame::selectScreen {n}: {what} (interface.md rule 3a)"));
            }
            _ => self.note(format!("{at}: usage: KQGame::selectScreen <id>; nothing")),
        }
        "0".into()
    }

    /// `playMovie <filename>` (`submenus.md` rule 27, script-queued movie with `allowSkip = false`).
    fn play_movie_cmd(&mut self, words: &[String], at: &str) -> String {
        let Some(file) = words.get(1).map(|s| s.trim()).filter(|s| !s.is_empty()) else {
            self.note(format!("{at}: playMovie without a filename; ignored"));
            return "0".into();
        };
        self.movie_requests.push((file.to_string(), false));
        self.note(format!("{at}: playMovie {file} (allowSkip=false; submenus.md rule 27)"));
        "1".into()
    }

    /// `playAvi <filename>` (`script-commands.md` rule 12g, Batch 6): plays
    /// `<game>/<filename>` through the same movie player with `allowSkip = false`.
    fn play_avi_cmd(&mut self, words: &[String], at: &str) -> String {
        if words.len() != 2 || words[1].trim().is_empty() {
            self.note(format!("{at}: usage:  playAvi filename"));
            return "0".into();
        }
        let file = words[1].trim();
        self.movie_requests.push((file.to_string(), false));
        self.note(format!("{at}: playAvi {file} (allowSkip=false; script-commands.md rule 12g)"));
        "1".into()
    }

    /// `KQObject::setGroupsActive3D <object> <flags>` / `setGroupsActive3DFar`
    /// (`script-commands.md` rule 12f, Batch 6).
    fn set_groups_active_cmd(&mut self, words: &[String], far: bool, at: &str) -> String {
        let [_, name, raw_flags] = words else {
            self.note(format!("{at}: usage: {} <object> <flags>; nothing", words[0]));
            return "0".into();
        };
        let flags = number_value(raw_flags) as i64 as u32;
        self.note(format!(
            "{at}: {} {name} {flags} (0x{flags:x}): live active groups updated (script-commands.md rule 12f)",
            words[0]
        ));
        self.requests.push(Request::SetGroupsActive3D {
            name: name.clone(),
            far,
            flags,
            at: at.to_string(),
        });
        "0".into()
    }

    /// `allowShadows <0|1>` (`characters.md` rule 36): world-wide shadow toggle.
    fn allow_shadows_cmd(&mut self, words: &[String], at: &str) -> String {
        let Some(v) = words.get(1).filter(|w| looks_like_number(w)) else {
            self.note(format!("{at}: usage: allowShadows <0|1>; nothing"));
            return "0".into();
        };
        let allow = number_value(v) != 0.0;
        self.allow_shadows = allow;
        self.note(format!(
            "{at}: allowShadows {}: world shadows {} (characters.md rule 36)",
            u8::from(allow),
            if allow { "on" } else { "off" }
        ));
        self.requests.push(Request::AllowShadows { allow, at: at.to_string() });
        "0".into()
    }

    /// `useAlternateLightmap <interiorName> <0|1>` (`object-lighting.md` rule 12,
    /// `script-commands.md` rule 12e): switches a `KQInterior` between its normal
    /// `.dil` lightmap and its `althwLightmapName`.
    fn use_alternate_lightmap(&mut self, words: &[String], at: &str) -> String {
        let [_, name, flag] = words else {
            self.note(format!("{at}: usage: useAlternateLightmap <object> <0|1>; nothing"));
            return "0".into();
        };
        if !self.is_gone(name) {
            if let Some(canonical) = self
                .buildings
                .iter()
                .find(|b| b.name.eq_ignore_ascii_case(name))
                .map(|b| b.name.clone())
            {
                let alt = number_value(flag) != 0.0;
                self.alt_lightmaps.insert(canonical.to_ascii_lowercase(), alt);
                self.requests.push(Request::UseAlternateLightmap {
                    name: canonical.clone(),
                    alt,
                    at: at.to_string(),
                });
                self.note(format!(
                    "{at}: useAlternateLightmap {canonical} {} (object-lighting.md rule 12)",
                    u8::from(alt)
                ));
                return "0".into();
            }
            if self.known.contains(&name.to_ascii_lowercase()) {
                self.note(format!(
                    "{at}: useAlternateLightmap {name} {flag}: not a KQInterior; ignored (script-commands.md rule 12e)"
                ));
                return "0".into();
            }
        }
        self.note(format!("{at}: useAlternateLightmap: Could not find object {name}"));
        "0".into()
    }

    /// `doPopup <textNumber>` (`interface.md` rule 53): schedules a help popup from `500.MSG`
    /// after 1.5 game seconds.
    fn do_popup(&mut self, words: &[String], at: &str) -> String {
        let Some(v) = words.get(1).filter(|w| looks_like_number(w)) else {
            self.note(format!("{at}: usage: doPopup <textNumber>; nothing"));
            return "0".into();
        };
        let n = number_value(v);
        if n < 0.0 || !n.is_finite() {
            self.note(format!("{at}: doPopup {v}: negative/invalid number; nothing"));
            return "0".into();
        }
        let num = n as u32;
        let now = self.now();
        self.help.queue(num, now, crate::help::DELAY_SECS, at);
        self.note(format!(
            "{at}: doPopup {num} queued in {:.1} s at t={:.2} (interface.md rule 53)",
            crate::help::DELAY_SECS,
            now + crate::help::DELAY_SECS,
        ));
        "0".into()
    }

    /// `notStartingHelp <0|1|2>` (`interface.md` rule 55): beginner-help mode toggle.
    fn not_starting_help_cmd(&mut self, words: &[String], at: &str) -> String {
        let Some(v) = words.get(1).filter(|w| looks_like_number(w)) else {
            self.note(format!("{at}: usage: notStartingHelp <0|1|2>; nothing"));
            return "0".into();
        };
        let mode = (number_value(v).max(0.0) as u32).min(2) as u8;
        self.help.set_not_starting_help(mode);
        self.note(format!("{at}: notStartingHelp {mode} (interface.md rule 55)"));
        "0".into()
    }

    /// `stopHelp` (`interface.md` rule 58): sets all 7 built-in tip bits (`0x7f`).
    fn stop_help_cmd(&mut self, at: &str) -> String {
        self.help.stop_help();
        self.note(format!("{at}: stopHelp -> tip_bits={:#x} (interface.md rule 58)", self.help.tip_bits));
        "0".into()
    }

    fn gold_coin_persists(&mut self, words: &[String], at: &str) -> String {
        let Some(v) = words.get(1).filter(|v| looks_like_number(v)) else {
            self.note(format!("{at}: usage: goldCoinPersists 0|1; nothing"));
            return "1".into();
        };
        self.gold_persists = number_value(v) != 0.0;
        let hand = if self.gold_persists {
            String::new()
        } else {
            match self.hand.take() {
                Some(h) => format!("; the hand ({h}) emptied, the play pointer back"),
                None => "; the hand was empty".into(),
            }
        };
        self.item_note(format!("{at}: goldCoinPersists {}{hand} (inventory.md rule 12)", u8::from(self.gold_persists)));
        "0".into()
    }

    /// `setLowerGui`, `setUpperGui`, `setMapGui` 0|1 and `getGuiStatus`
    /// (`interface.md` rule 15, M4 4c-2): orders for the panels, carried
    /// out by the caller.
    fn gui_command(&mut self, words: &[String], at: &str) -> String {
        use crate::panels::Group;
        let group = match words[0].as_str() {
            "setLowerGui" => Group::Bottom,
            "setUpperGui" => Group::Top,
            "setMapGui" => Group::Map,
            _ => {
                self.note(format!("{at}: getGuiStatus: the panels' groups are written to gui.log"));
                self.gui_orders.push(GuiOrder::Status { at: at.to_string() });
                return "0".into();
            }
        };
        let Some(v) = words.get(1).filter(|v| looks_like_number(v)) else {
            self.note(format!("{at}: usage: {} 0|1; nothing", words[0]));
            return "1".into();
        };
        let on = number_value(v) != 0.0;
        self.note(format!("{at}: {} {}: the {} {} (interface.md rule 15)", words[0], v, group.name(), if on { "slides in" } else { "slides out" }));
        self.gui_orders.push(GuiOrder::Set { group, on, at: at.to_string() });
        "0".into()
    }

    /// `handsOff 1|0`: not in any note (Q89 a). Stand-in: the player's
    /// movement keys, Jump and clicks are ignored while on.
    fn hands_off(&mut self, words: &[String], at: &str) -> String {
        let on = words.get(1).is_some_and(|v| looks_like_number(v) && number_value(v) != 0.0);
        // N, the "number of dropable frames" (rule 21): logged only.
        let frames = words.get(2).filter(|_| on).map_or(String::new(), |n| format!("; at most ({n} + 1) / 15 s of game time per drawn frame (logged only)"));
        self.note(format!(
            "{at}: handsOff {}: the player's keys, mouse look and clicks {} (anim-scripts.md rules 21-22){frames}",
            if on { 1 } else { 0 },
            if on { "ignored" } else { "work again; held movement keys sent again" }
        ));
        self.requests.push(Request::HandsOff { on, at: at.to_string() });
        "0".into()
    }

    /// `KQObject::getLoc <name>` / `getLoc <name>` while playing
    /// (`objects.md` "Script variables, getLoc and move" rule 1): its
    /// current position and turn into `$KQObject::loc` (`x y z dirX dirY
    /// dirZ`) and `$KQObject::locOnly` (`x y z`). Objects, animated objects
    /// and characters, chests and doors; Connor by his position (his turn:
    /// 0 0 0, **ours**). Unknown: 1, the variables unchanged.
    fn get_loc(&mut self, words: &[String], at: &str) -> String {
        let Some(who) = words.get(1) else {
            self.note(format!("{at}: getLoc without a name; nothing"));
            return "1".into();
        };
        let Some(b) = self.place_of(who) else {
            self.note(format!("{at}: getLoc {who}: no such object; variables unchanged"));
            return "1".into();
        };
        let a = angles_of(&b.rotation);
        let f = |v: &[f32]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(" ");
        let only = f(&b.position);
        self.vars_out.push(("KQObject::loc".into(), format!("{only} {}", f(&a))));
        self.vars_out.push(("KQObject::locOnly".into(), only.clone()));
        self.note(format!("{at}: getLoc {who}: {only} (turn {:.3} {:.3} {:.3})", a[0], a[1], a[2]));
        "0".into()
    }

    /// `checkDistance` (`anim-scripts.md` rule 31): `<obj1> <obj2> <max>`,
    /// `<obj1> <x> <y> <z> <max>` or `<x> <y> <z> <x2> <y2> <z2> <max>`.
    /// Straight 3D distance between the positions (Connor: his feet; an
    /// object: where it stands now); 1 when at most `max`, else 0. An
    /// unknown name or a wrong number of words: an error line and 0.
    fn check_distance(&mut self, words: &[String], at: &str) -> String {
        let point = |a: &Self, w: &[String]| -> Result<[f32; 3], String> {
            match w {
                [name] => a.place_of(name).map(|b| b.position).ok_or_else(|| format!("can't find '{name}'")),
                [x, y, z] => Ok([x, y, z].map(|v| number_value(v) as f32)),
                _ => unreachable!(),
            }
        };
        let args = &words[1..];
        let (one, two, max) = match args.len() {
            3 => (&args[0..1], &args[1..2], &args[2]),
            5 => (&args[0..1], &args[1..4], &args[4]),
            7 => (&args[0..3], &args[3..6], &args[6]),
            _ => {
                self.note(format!("{at}: ERROR usage: checkDistance <obj1> <obj2> <maxDist> | <obj1> <x> <y> <z> <maxDist> | <x> <y> <z> <x2> <y2> <z2> <maxDist>: '{}'; 0 (anim-scripts.md rule 31)", words.join(" ")));
                return "0".into();
            }
        };
        let (a, b) = match (point(self, one), point(self, two)) {
            (Ok(a), Ok(b)) => (a, b),
            (Err(e), _) | (_, Err(e)) => {
                self.note(format!("{at}: ERROR checkDistance: {e}; 0 (anim-scripts.md rule 31)"));
                return "0".into();
            }
        };
        let max = number_value(max) as f32;
        let d = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
        let within = d <= max;
        self.note(format!(
            "{at}: checkDistance {} ({:.0}, {:.0}, {:.0}) to {} ({:.0}, {:.0}, {:.0}): {d:.0} {} {max:.0}: {} (anim-scripts.md rule 31)",
            one.join(" "), a[0], a[1], a[2], two.join(" "), b[0], b[1], b[2],
            if within { "<=" } else { ">" }, u8::from(within)
        ));
        u8::from(within).to_string()
    }

    /// `KQObject::tossItems <object> <offsetZ> <type1,type2,...>`
    /// (`items.md` rule 12; M5 5d-5): one item (quantity 1) per listed type
    /// (`INVITEM_` optional), thrown from the object's place raised by
    /// `offsetZ`, each with its own flight and tumble (`thrown-items.md`). An
    /// object that doesn't exist: an error line, nothing made.
    fn toss_items(&mut self, words: &[String], at: &str) -> String {
        let (Some(who), Some(dz), Some(list)) = (words.get(1), words.get(2), words.get(3)) else {
            self.note(format!("{at}: usage: KQObject::tossItems <object> <offsetZ> <type1,type2,...>: '{}'", words.join(" ")));
            return "1".into();
        };
        let Some(b) = self.place_of(who) else {
            self.note(format!("{at}: ERROR tossItems: no object '{who}'; nothing made (items.md rule 12)"));
            return "1".into();
        };
        let from = [b.position[0], b.position[1], b.position[2] + number_value(dz) as f32];
        let lines: Vec<String> = list.split(',').map(str::trim).filter(|t| !t.is_empty()).map(|t| self.toss(t, 1, from)).collect();
        self.item_note(format!("{at}: tossItems {who} {dz}: {} (items.md rule 12)", lines.join("; ")));
        "0".into()
    }

    /// Where an object stands, for `getLoc` and `tossItems`.
    pub fn place_of(&self, who: &str) -> Option<Placement> {
        if let Some((bolt_name, pos)) = &self.dead_bolt_pos {
            if bolt_name.eq_ignore_ascii_case(who) {
                return Some(Placement::at(*pos));
            }
        }
        if let Some(i) = self.object_index(who) {
            Some(self.objects[i].player.base)
        } else if let Some(i) = self.anim_index(who) {
            Some(self.anims[i].player.base)
        } else if let Some(i) = self.chest_index(who) {
            Some(self.chests[i].chest.player.base)
        } else if let Some(i) = self.door_index(who) {
            Some(self.doors[i].door.player.base)
        } else if who.eq_ignore_ascii_case("Connor") {
            self.connor_at.map(|p| Placement { rotation: kq8_data::objects::rotation([0.0, 0.0, self.connor_heading]), position: p })
        } else if let Some(i) = self.river_control_index(who) {
            (!self.river_controls[i].gone).then_some(self.river_controls[i].placement)
        } else if let Some(h) = self.hazers.iter().find(|h| !h.gone && h.name.eq_ignore_ascii_case(who)) {
            Some(Placement::at(h.position))
        } else if let Some(t) = self.traps.iter().find(|t| !t.gone && t.settings.name.eq_ignore_ascii_case(who)) {
            Some(Placement::at(t.settings.position))
        } else if let Some(p) = self.items.get(who).and_then(|o| o.placement()) {
            Some(p)
        } else {
            // A box object (a barrel; M5 5c fix 5).
            self.clickables.iter().find(|c| !c.gone && c.name.eq_ignore_ascii_case(who)).map(|c| c.placement)
        }
    }

    /// `move <who> <flags> x y z [rx ry rz]` (`objects.md` "(d)"): set
    /// directly, without collision passes. Doors, chests, scripted and
    /// animated objects are moved here; Connor, the camera and plain
    /// placed objects by the caller (a request). Flags above 3: not moved.
    fn move_command(&mut self, words: &[String], at: &str) -> String {
        let (who, flags, position, turn) = match kq8_data::world_script::parse_move(&words[1..]) {
            Ok(m) => m,
            Err(e) => {
                self.note(format!("{at}: move: {e}: '{}'", words.join(" ")));
                return "1".into();
            }
        };
        if flags > 3 {
            self.note(format!("{at}: move {who}: flags {flags} unknown; not moved"));
            return "1".into();
        }
        let mut moved_anim = None;
        let base = if let Some(i) = self.object_index(&who) {
            Some(&mut self.objects[i].player.base)
        } else if let Some(i) = self.anim_index(&who) {
            moved_anim = Some(i);
            Some(&mut self.anims[i].player.base)
        } else if let Some(i) = self.chest_index(&who) {
            Some(&mut self.chests[i].chest.player.base)
        } else if let Some(i) = self.door_index(&who) {
            Some(&mut self.doors[i].door.player.base)
        } else {
            None
        };
        if let Some(base) = base {
            let old = base.position;
            let (new, note) = moved_placement(*base, flags, position, turn);
            *base = new;
            self.note(format!(
                "{at}: move {who} {flags}: ({:.0}, {:.0}, {:.0}) -> ({:.0}, {:.0}, {:.0}){}",
                old[0],
                old[1],
                old[2],
                new.position[0],
                new.position[1],
                new.position[2],
                note.map_or(String::new(), |n| format!("; {n}"))
            ));
            let is_boulder = if let Some(i) = moved_anim {
                if self.anims[i].character.as_deref().is_some_and(|c| c.mandragore_tree.is_some()) {
                    self.sync_mandragore_roots(i);
                }
                if new.position != old {
                    if let Some(b) = self.anims[i].boulder.as_mut() {
                        b.prev_pos = new.position;
                    }
                }
                self.anims[i].boulder.is_some()
            } else {
                false
            };
            if is_boulder && new.position != old {
                if let Some(c) = self.clickables.iter_mut().find(|c| !c.gone && c.name.eq_ignore_ascii_case(&who)) {
                    c.placement = new;
                }
                self.requests.push(Request::Move { who, flags, position, turn, at: at.to_string() });
            }
            return "0".into();
        }
        if let Some(i) = self.hazers.iter().position(|h| !h.gone && h.name.eq_ignore_ascii_case(&who)) {
            let old = self.hazers[i].position;
            let (new, note) = moved_placement(Placement::at(old), flags, position, turn);
            self.hazers[i].position = new.position;
            self.note(format!(
                "{at}: move {who} {flags}: hazer ({:.0}, {:.0}, {:.0}) -> ({:.0}, {:.0}, {:.0}){}",
                old[0],
                old[1],
                old[2],
                new.position[0],
                new.position[1],
                new.position[2],
                note.map_or(String::new(), |n| format!("; {n}"))
            ));
            if let Some(c) = self.connor_at {
                self.hazers_check(c, "KQHazer moved");
            }
            return "0".into();
        }
        let known = who.eq_ignore_ascii_case("Connor") || who.eq_ignore_ascii_case("KQCamera") || self.known.contains(&who.to_ascii_lowercase());
        if !known {
            self.note(format!("{at}: move: unknown object '{who}'; not moved"));
            return "1".into();
        }
        // A box object (a barrel, a script's copy such as Dead City's
        // `paddle2`): its click box moves here; its drawing and collider
        // in the viewer.
        let click_box = match self.clickables.iter_mut().find(|c| !c.gone && c.name.eq_ignore_ascii_case(&who)) {
            Some(c) => {
                c.placement = moved_placement(c.placement, flags, position, turn).0;
                let p = c.placement.position;
                format!("; its click box now at ({:.0}, {:.0}, {:.0})", p[0], p[1], p[2])
            }
            None => String::new(),
        };
        self.note(format!("{at}: move {who} {flags} {position:?} {turn:?}: handed to the viewer{click_box}"));
        self.requests.push(Request::Move { who, flags, position, turn, at: at.to_string() });
        "0".into()
    }

    /// `tileExit <0|1>` and `deadHallTeleport <from> <to>`
    /// (`tile-puzzle.md` rules 21, 22): handed to the caller, which has
    /// Connor's tile state, the buildings and the camera. The usage lines
    /// are the original's.
    fn tile_command(&mut self, words: &[String], at: &str) -> String {
        match words {
            [w, flag] if w == "tileExit" => {
                let can_exit = number_value(flag) != 0.0;
                self.note(format!("{at}: tileExit {}: handed to Connor's tile state (rule 21)", u8::from(can_exit)));
                self.requests.push(Request::TileExit { can_exit, at: at.to_string() });
            }
            [w, ..] if w == "tileExit" => self.note(format!("{at}: usage:  tileExit <1 = can exit | 0 = cannot exit>")),
            [_, from, to] => {
                self.note(format!("{at}: deadHallTeleport {from} {to}: handed to the viewer (rule 22)"));
                self.requests.push(Request::HallTeleport { from: from.clone(), to: to.clone(), at: at.to_string() });
            }
            _ => self.note(format!("{at}: usage:  DeadHallTeleport fromHallName toHallName")),
        }
        "0".into()
    }

    /// `KQMonster::setReactPercent <who> <p>` and `KQMonster::setSpecialReact
    /// <who> <movement> <p>` (`fighting.md` rule 23, batch 2): `-1` puts
    /// the normal percent back to the default (0.9, Connor 0.5); `none` or
    /// `null` clears the special react. Short lines are refused (Do not
    /// reproduce: the original reads past the end).
    fn react_command(&mut self, words: &[String], at: &str) -> String {
        let special = words[0] == "KQMonster::setSpecialReact";
        let need = if special { 4 } else { 3 };
        if words.len() < need || !looks_like_number(&words[need - 1]) {
            self.note(format!("{at}: usage: {} <name> {}<percent>; nothing (fighting.md rule 23)", words[0], if special { "<movement> " } else { "" }));
            return "1".into();
        }
        let who = words[1].clone();
        let p = number_value(&words[need - 1]) as f32;
        let movement = special.then(|| words[2].clone()).filter(|m| !m.eq_ignore_ascii_case("none") && !m.eq_ignore_ascii_case("null"));
        let shown = |v: Option<f32>, default: f32| v.map_or(format!("default {default}"), |v| v.to_string());
        let line = if who.eq_ignore_ascii_case(CONNOR) {
            if special {
                self.connor_react.1 = movement.clone().map(|m| (m, p));
                format!("Connor's special react now {:?}", self.connor_react.1)
            } else {
                self.connor_react.0 = (p != -1.0).then_some(p);
                format!("Connor's normalReactPercent now {}", shown(self.connor_react.0, crate::fight::CONNOR_REACT_PERCENT))
            }
        } else {
            let Some(f) = self.character_index(&who).and_then(|i| self.anims[i].character.as_mut()).and_then(|c| c.fight.as_mut()) else {
                self.note(format!("{at}: {} {who}: not a fighting character; nothing", words[0]));
                return "1".into();
            };
            if special {
                f.settings.special_react_anim = movement.clone();
                f.settings.special_react_percent = movement.is_some().then_some(p);
                format!("{who}'s special react now {:?} {:?}", f.settings.special_react_anim, f.settings.special_react_percent)
            } else {
                f.settings.normal_react_percent = (p != -1.0).then_some(p);
                format!("{who}'s normalReactPercent now {}", shown(f.settings.normal_react_percent, crate::fight::REACT_PERCENT))
            }
        };
        self.fight_note(&who, format!("{at}: {}: {line} (fighting.md rule 23)", words.join(" ")));
        "0".into()
    }

    /// `KQConner::setRequiredWeaponMode <mode> [script]` (`ranged-weapons.md`
    /// rule 9, batch 2): a mode other than -1 that differs from his own is
    /// swapped to at once (as `setDoMode`); the mode is remembered. The
    /// script for a later wrong swap is kept and logged only (its swap-back
    /// was not traced; the data never names one).
    fn required_weapon_mode_command(&mut self, words: &[String], at: &str) -> String {
        let Some(mode) = words.get(1).and_then(|w| w.parse::<i64>().ok()) else {
            self.note(format!("{at}: usage: KQConner::setRequiredWeaponMode <mode> [script]; nothing"));
            return "1".into();
        };
        let script = words.get(2).cloned();
        let swap = match crate::weapons::WeaponMode::from_number(mode) {
            Some(m) if m != self.weapon_mode => {
                self.ask_weapon(crate::weapons::Ask::Script(m), &format!("{at}: setRequiredWeaponMode"));
                format!("swaps to {m:?} at once (as setDoMode)")
            }
            _ => "no swap".to_string(),
        };
        self.required_weapon_mode = (mode, script.clone());
        let script = script.map_or(String::new(), |s| format!("; script {s} for a wrong swap kept, not run (its swap-back not traced)"));
        self.note(format!("{at}: KQConner::setRequiredWeaponMode {mode}: {swap}; required mode {mode}{script} (ranged-weapons.md rule 9)"));
        "0".into()
    }

    /// `invClick <itemType> <N> <V> <C> <S>` (`inventory.md` rule 10, batch
    /// 2): the item's right-click message numbers, each kept 0-255. Do not
    /// reproduce: the original always changes `INVITEM_Feather`; ours looks
    /// the item up by name.
    fn inv_click(&mut self, words: &[String], at: &str) -> String {
        let numbers: Vec<i64> = words.iter().skip(2).filter_map(|w| w.parse::<i64>().ok()).collect();
        let (Some(kind), &[n, v, c, s]) = (words.get(1), &numbers[..]) else {
            self.note(format!("{at}: usage: invClick <itemType> <noun> <verb> <condition> <sequence>; nothing"));
            return "1".into();
        };
        let message = [n, v, c, s].iter().map(|x| (x & 0xFF).to_string()).collect::<Vec<_>>().join(" ");
        match self.items.types.types.iter_mut().find(|t| t.name.eq_ignore_ascii_case(kind)) {
            Some(t) => {
                let was = std::mem::replace(&mut t.message, message.clone());
                self.item_note(format!("{at}: invClick {kind}: right-click message '{was}' -> '{message}' (inventory.md rule 10)"));
                "0".into()
            }
            None => {
                self.note(format!("{at}: invClick: no item type {kind}; nothing"));
                "1".into()
            }
        }
    }

    /// `KQObject::lightOnFire <obj> <0|1>` (`object-lighting.md` rule 37,
    /// `water.md` "Liquid damage" rule 4): sets or clears the group bit
    /// 0x1000 ("on fire", treated as poison + fire `0x240` for liquid damage).
    fn light_on_fire(&mut self, words: &[String], at: &str) -> String {
        let (Some(who), Some(v)) = (words.get(1), words.get(2)) else {
            self.note(format!("{at}: usage: KQObject::lightOnFire <object> <0|1>; nothing"));
            return "1".into();
        };
        let on = number_value(v) != 0.0;
        let key = who.to_ascii_lowercase();
        if on {
            self.on_fire.insert(key);
        } else {
            self.on_fire.remove(&key);
        }
        self.note(format!("{at}: KQObject::lightOnFire {who} {}: group bit 0x1000 {} (water.md \"Liquid damage\" rule 4: counts as poison + fire 0x240)", u8::from(on), if on { "set" } else { "cleared" }));
        "0".into()
    }

    /// `KQCamera::setCamRelConner <dist> <zDir>` and `KQCamera::setCamRelObj
    /// <obj> <dist> <zDir>` (`camera.md`, batch 2): the camera does not
    /// move; a point `dist` from Connor (or the object) in the direction of
    /// his heading + `zDir` goes to `$KQCamera::newLoc`, his place to
    /// `$KQCamera::pointAt`, as "x y z". Its height: his own (the note's
    /// "probably"; logged).
    fn cam_rel(&mut self, words: &[String], at: &str) -> String {
        let obj = words[0] == "KQCamera::setCamRelObj";
        let rest = &words[1 + usize::from(obj)..];
        let (Some(dist), Some(dir)) = (rest.first().filter(|w| looks_like_number(w)), rest.get(1).filter(|w| looks_like_number(w))) else {
            self.note(format!("{at}: usage: {} {}<dist> <zDir>; nothing", words[0], if obj { "<object> " } else { "" }));
            return "1".into();
        };
        let place = if obj { self.place_of(&words[1]) } else { self.place_of(CONNOR) };
        let Some(place) = place else {
            self.note(format!("{at}: {}: can't find {}; nothing", words[0], if obj { words[1].as_str() } else { CONNOR }));
            return "1".into();
        };
        let p = place.position;
        // The heading as `move` sets it: the turn about z (0 faces -Y).
        let heading = if obj { place.rotation[0][1].atan2(place.rotation[0][0]) } else { self.connor_heading };
        let a = heading + number_value(dir) as f32;
        let d = number_value(dist) as f32;
        let new = [p[0] + d * a.sin(), p[1] - d * a.cos(), p[2]];
        let text = |v: [f32; 3]| format!("{:.0} {:.0} {:.0}", v[0], v[1], v[2]);
        self.vars_out.push(("KQCamera::newLoc".into(), text(new)));
        self.vars_out.push(("KQCamera::pointAt".into(), text(p)));
        self.note(format!("{at}: {}: heading {heading:.3} + {}: newLoc ({}), pointAt ({}); the camera does not move (camera.md; the height is the note's \"probably\")", words.join(" "), number_value(dir), text(new), text(p)));
        "0".into()
    }

    /// `KQMonster::walkSlope <name> <degrees>` (`character-movement.md`,
    /// Do not reproduce: degrees converted properly, 90 = every surface).
    /// Kept on the character; our characters' mover has no slope limit
    /// yet, so nothing changes in play.
    fn walk_slope(&mut self, words: &[String], at: &str) -> String {
        let (Some(who), Some(deg)) = (words.get(1), words.get(2).filter(|w| looks_like_number(w))) else {
            self.note(format!("{at}: usage: KQMonster::walkSlope <name> <degrees>; nothing"));
            return "1".into();
        };
        let Some(i) = self.character_index(who) else {
            self.note(format!("{at}: KQMonster::walkSlope {who}: not a character; nothing"));
            return "1".into();
        };
        let deg = number_value(deg) as f32;
        let limit = if deg >= 90.0 { -1.0 } else { deg.to_radians().cos() };
        self.anims[i].character.as_mut().unwrap().walk_slope = Some(limit);
        let name = self.anims[i].player.name.clone();
        self.character_note(&name, format!("{at}: KQMonster::walkSlope {deg}: walkable when the surface faces up more than {limit:.3} (90 = everything); kept, our characters' mover has no slope limit yet"));
        "0".into()
    }

    /// `KQMonster::setState <who> <state> [list]`: Connor's Special state
    /// is handed to the caller (`anim-scripts.md` rule 16); other states
    /// and other characters are later milestones (logged only, `0` as the
    /// stubs).
    fn set_state(&mut self, words: &[String], at: &str) -> String {
        match words {
            [_, who, state, items @ ..] if who.eq_ignore_ascii_case("Connor") && state.eq_ignore_ascii_case("special") => {
                // One word in the data; several are joined as more items.
                let items = items.join(",");
                self.note(format!("{at}: KQMonster::setState Connor special {items}: handed to Connor (rule 16)"));
                self.requests.push(Request::ConnorSpecial { items, hold: false, at: at.to_string() });
            }
            [_, who, state, ..] if who.eq_ignore_ascii_case("Connor") && state.eq_ignore_ascii_case("Wait") => {
                self.note(format!("{at}: KQMonster::setState Connor Wait: handed to Connor (characters.md rule 22)"));
                self.requests.push(Request::ConnorWait { at: at.to_string() });
            }
            [_, who, state, rest @ ..] if who.eq_ignore_ascii_case("Connor") && state.eq_ignore_ascii_case("Choice") => {
                // characters.md rules 1-2 (Q155): exactly four words.
                let line = match rest {
                    [list] => match crate::choice::ChoiceList::parse(list) {
                        Ok(list) => {
                            let n = list.points.len();
                            self.requests.push(Request::ConnorChoice { list, at: at.to_string() });
                            format!("handed to Connor ({n} points; characters.md rules 3-5)")
                        }
                        Err(e) => format!("the list can't be read ({e}); nothing"),
                    },
                    _ => "Choice requires string argument; nothing (rule 1)".to_string(),
                };
                self.note(format!("{at}: KQMonster::setState Connor Choice {}: {line}", rest.join(" ")));
            }
            [_, who, state, ..] if who.eq_ignore_ascii_case("Connor") && state.eq_ignore_ascii_case("Tile") => {
                // tile-puzzle.md rule 7 (batch 2, D-4).
                self.note(format!("{at}: KQMonster::setState Connor Tile: handed to Connor (tile-puzzle.md rule 7)"));
                self.requests.push(Request::ConnorTile { at: at.to_string() });
            }
            [_, who, state, ..] if who.eq_ignore_ascii_case("Connor") && state.eq_ignore_ascii_case("Tile2") => {
                // tile-puzzle.md rule 31 (Batch 3 B3-3).
                self.note(format!("{at}: KQMonster::setState Connor Tile2: handed to Connor (tile-puzzle.md rule 31)"));
                self.requests.push(Request::ConnorTile2 { at: at.to_string() });
            }
            [_, who, state, ..] if who.eq_ignore_ascii_case("Connor") && state.eq_ignore_ascii_case("Tile3") => {
                // tile-puzzle.md rule 44 (Batch 5).
                self.note(format!("{at}: KQMonster::setState Connor Tile3: handed to Connor (tile-puzzle.md rule 44)"));
                self.requests.push(Request::ConnorTile3 { at: at.to_string() });
            }
            [_, who, state, ..] if who.eq_ignore_ascii_case("Connor") && state.eq_ignore_ascii_case("ThrowRock") => {
                // ranged-weapons.md 8a-8b (U-9c): toward the aim the rock
                // click kept (rockme.cs runs inside that click).
                let aim = self.rock_aim.take();
                self.note(format!("{at}: KQMonster::setState Connor ThrowRock: handed to Connor, aim {} (ranged-weapons.md 8b)", aim.map_or("none kept".to_string(), |a| format!("({:.0}, {:.0}, {:.0})", a[0], a[1], a[2]))));
                self.requests.push(Request::ConnorThrowRock { aim, at: at.to_string() });
            }
            [_, who, state, ..] if who.eq_ignore_ascii_case("Connor") && state.eq_ignore_ascii_case("Scales") => {
                // tile-puzzle.md rule 23 (U-8b).
                self.note(format!("{at}: KQMonster::setState Connor Scales: handed to Connor (tile-puzzle.md rule 23)"));
                self.requests.push(Request::ConnorScales { at: at.to_string() });
            }
            [_, who, state, rest @ ..] if who.eq_ignore_ascii_case("Connor") && state.eq_ignore_ascii_case("Portal") => {
                // world-change.md rules 1-2, magic-map.md rule 40 (M6 6e-6).
                return self.start_portal(rest, at);
            }
            [_, who, state, rest @ ..] if who.eq_ignore_ascii_case("Connor") && state.eq_ignore_ascii_case("Die") => {
                // script-commands.md rule 12m (Batch 7): zeroes health, stops speech; `Now` skips die anim.
                if let Some(c) = self.connor_stats.as_mut() {
                    c.stats.0[0] = 0;
                    self.connor_stats_events += 1;
                }
                let now_clock = self.now();
                self.talk.clear(CONNOR, now_clock);
                let immediate = rest.first().is_some_and(|w| w.eq_ignore_ascii_case("now"));
                self.note(format!(
                    "{at}: KQMonster::setState Connor Die{}: health 0, speech stopped (script-commands.md rule 12m)",
                    if immediate { " Now" } else { "" }
                ));
                self.requests.push(Request::ConnorDies {
                    kind: crate::fight::HitKind::Normal,
                    now: immediate,
                    at: at.to_string(),
                });
            }
            [_, who, state, rest @ ..] if state.eq_ignore_ascii_case("Die") && self.character_index(who).is_some_and(|i| self.anims[i].character.as_deref().is_some_and(|c| c.fight.is_some())) => {
                // fighting.md rule 30 (M5 5c-7): `Die now` skips the movement.
                let i = self.character_index(who).unwrap();
                let now_flag = rest.iter().any(|w| w.eq_ignore_ascii_case("now"));
                self.fight_note(who, format!("{at}: KQMonster::setState {who} Die {}", rest.join(" ")));
                let kind = self.anims[i].character.as_deref().and_then(|c| c.fight.as_ref()).and_then(|f| f.last_kind).unwrap_or(crate::fight::HitKind::Normal);
                self.character_dies(i, kind, now_flag);
            }
            [_, who, state, rest @ ..] if self.character_index(who).is_some() => {
                // characters.md rule 22.
                let i = self.character_index(who).unwrap();
                let now = self.now();
                let a = &mut self.anims[i];
                let line = a.character.as_mut().unwrap().set_state(&mut a.player, state, rest, now);
                let name = a.player.name.clone();
                self.character_note(&name, format!("{at}: KQMonster::setState {state} {}: {line}", rest.join(" ")));
            }
            _ => self.note(format!("{at}: stub (later milestone, nothing done): {}", words.join(" "))),
        }
        "0".into()
    }

    /// `makeTranslucent <name> <0–256>` (`characters.md` rule 22): the
    /// see-through value, at once, no fade; 256 = solid (`objects.md`
    /// "See-through objects" rule 2). Built for animated objects,
    /// characters (the only Daventry use is the Wizard) and Connor.
    fn make_translucent(&mut self, words: &[String], at: &str) -> String {
        let (Some(who), Some(value)) = (words.get(1), words.get(2).filter(|v| looks_like_number(v))) else {
            self.note(format!("{at}: usage: makeTranslucent <name> <0-256>; nothing"));
            return "1".into();
        };
        let n = number_value(value) as f32;
        let what = |n: f32| if n >= 256.0 { "solid".to_string() } else { format!("opacity {:.3}", (n / 255.0).clamp(0.0, 1.0)) };
        if who.eq_ignore_ascii_case(crate::talk::CONNOR) {
            self.connor_translucency = Some(n);
            self.note(format!("{at}: makeTranslucent Connor {n}: {}, at once, every part of his model (rule 22)", what(n)));
            return "0".into();
        }
        match self.anims.iter_mut().position(|a| !a.gone && a.player.name.eq_ignore_ascii_case(who)) {
            Some(i) => {
                self.anims[i].translucency = Some(n);
                let name = self.anims[i].player.name.clone();
                let line = format!("{at}: makeTranslucent {name} {n}: {}, at once (rule 22)", what(n));
                if self.anims[i].character.is_some() {
                    self.character_note(&name, line);
                } else {
                    self.note(line);
                }
                "0".into()
            }
            None => {
                self.note(format!("{at}: makeTranslucent {who} {n}: not an animated object or character of ours: not done"));
                "1".into()
            }
        }
    }

    /// `KQObject::setUseGravity`, `KQMonster::setMonUseGravity`,
    /// `KQMonster::setCanTurn <name> 0|1` (characters.md rules 8, 22, 23):
    /// kept on the character for the steps that use them (4d-4, 4d-6).
    /// `KQMonster::changeAnmFile <name> <file>`: logged only (rule 22:
    /// traced only as far as "taken at the next end of a movement").
    fn character_switch(&mut self, words: &[String], at: &str) -> String {
        let (Some(who), Some(value)) = (words.get(1), words.get(2)) else {
            self.note(format!("{at}: usage: {} <name> <value>; nothing", words[0]));
            return "1".into();
        };
        let Some(i) = self.character_index(who) else {
            self.note(format!("{at}: {} {who}: not a character; nothing", words[0]));
            return "1".into();
        };
        let on = number_value(value) != 0.0;
        let c = self.anims[i].character.as_mut().unwrap();
        let line = match words[0].as_str() {
            "KQMonster::setCanTurn" => {
                c.no_turn = !on;
                format!("setCanTurn {}: noTurn now {} (used from 4d-4)", u8::from(on), u8::from(c.no_turn))
            }
            "KQMonster::changeAnmFile" => {
                let name = self.anims[i].player.name.clone();
                self.requests.push(Request::ChangeAnmFile {
                    name: name.clone(),
                    file: value.to_string(),
                    at: at.to_string(),
                });
                format!("changeAnmFile {value}: queued immediate swap (stand-in pending Q214)")
            }
            other => {
                c.gravity = on;
                format!("{other} {}: gravity {} (used from 4d-6)", u8::from(on), if on { "on" } else { "off" })
            }
        };
        let name = self.anims[i].player.name.clone();
        self.character_note(&name, format!("{at}: {line}"));
        "0".into()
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
    fn player_mut(&mut self, name: &str) -> Option<&mut NamedAnimPlayer> {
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

    /// `pauseAnim <name>` toggles the pause; `setAnimPos <name> <phase>`
    /// sets the phase (`anim-scripts.md` rules 14, 15). Both print
    /// `<name>, <phase>`. Return values and the usage line are ours (the
    /// note gives none): 0 done, 1 failed.
    fn anim_pos(&mut self, words: &[String], at: &str) -> String {
        let set = words[0] == "setAnimPos";
        let (name, phase) = match (set, words) {
            (false, [_, name]) => (name, None),
            (true, [_, name, phase]) => (name, Some(number_value(phase) as f32)),
            _ => {
                let usage = if set { "setAnimPos <object> <phase 0-1>" } else { "pauseAnim <object>" };
                self.note(format!("{at}: usage: {usage}: '{}'", words.join(" ")));
                return "1".into();
            }
        };
        let Some(p) = self.player_mut(name) else {
            // The note's line, with its two spaces.
            self.note(format!("{at}: {}:  could not find anim {name}", words[0]));
            return "1".into();
        };
        let what = match phase {
            Some(v) => {
                p.phase = v;
                "phase set (rule 15)"
            }
            None => {
                p.paused = !p.paused;
                if p.paused { "paused (rule 14)" } else { "resumed (rule 14)" }
            }
        };
        let line = format!("{name}, {}", p.phase);
        self.note(format!("{at}: {}: {line}: {what}", words[0]));
        "0".into()
    }

    /// `setDeleteWhenDone <name> 1|0` (`anim-scripts.md` rule 13): only
    /// for `KQAnimOnce` objects. The usage line's wording is ours (the
    /// note gives none).
    fn set_delete_when_done(&mut self, words: &[String], at: &str) -> String {
        let [_, name, on] = words else {
            self.note(format!("{at}: usage: setDeleteWhenDone <object> <1|0>: '{}'", words.join(" ")));
            return "1".into();
        };
        let on = number_value(on) != 0.0;
        // M5 5d-1: a KQAnimOnce among the other animated objects too.
        if let Some(j) = self.anim_index(name).filter(|&j| self.anims[j].player.once && !self.anims[j].gone) {
            self.anims[j].player.delete_when_done = on;
            self.note(format!("{at}: setDeleteWhenDone {name}: {}", if on { "deleted when its movement ends" } else { "stays when its movement ends" }));
            return "0".into();
        }
        let Some(i) = self.object_index(name).filter(|&i| self.objects[i].player.once && !self.objects[i].gone) else {
            self.note(format!("{at}: setDeleteWhenDone: could not find object '{name}'"));
            return "1".into();
        };
        self.objects[i].delete_when_done = on;
        self.note(format!("{at}: setDeleteWhenDone {name}: {}", if on { "deleted when its movement ends" } else { "stays when its movement ends" }));
        "0".into()
    }

    /// A play-once movement of `name` ended (`clicking.md` rule 21): the
    /// object cues itself (3333 = `EndLoop`, through the queue) if it has a
    /// script, and its `getEndLoop` listener gets `Cue 300 0 <movement>`.
    fn movement_ended(&mut self, name: &str, movement: &str, has_script: bool) {
        self.report_end(name, movement, has_script);
    }

    /// The end of a movement: `EndLoop` to the object itself if `end_loop`
    /// (it has a script and is not a `KQAnimOnce`), and `Cue 300` to its
    /// `getEndLoop` listener.
    fn report_end(&mut self, name: &str, movement: &str, end_loop: bool) {
        let has_script = end_loop;
        let now = self.now();
        let at = format!("{name}: '{movement}' ended");
        if has_script {
            self.queue.send(now, 0.0, name, "KQCueEvent", &[CUE_END_LOOP.into(), "0".into(), movement.into()], &at);
            self.note(format!("{name}: movement '{movement}' ended: cues itself {CUE_END_LOOP} (EndLoop {movement}, through the queue)"));
        }
        if let Some(to) = self.end_loop_listeners.get(&name.to_ascii_lowercase()).cloned() {
            self.queue.send(now, 0.0, &to, "KQCueEvent", &[CUE_HEARD_END.into(), "0".into(), movement.into()], &at);
            self.note(format!("{name}: movement '{movement}' ended: tells {to} (getEndLoop: Cue {CUE_HEARD_END} 0 {movement})"));
        }
    }

    /// `deleteObject <name…>` (`clicking.md` rule 22): each named object
    /// is deleted at once: no longer clicked, collided with or drawn, and
    /// events to it are dropped. `0` when something was deleted; an unknown
    /// name prints an error (and leaves `1` if nothing was deleted). The
    /// original stops after the first name that exists; we delete every
    /// listed one ("Do not reproduce"; no data passes more than one).
    fn delete_objects(&mut self, words: &[String], at: &str) -> String {
        if words.len() < 2 {
            self.note(format!("{at}: usage: deleteObject <object>"));
            return "1".into();
        }
        let mut any = false;
        for name in &words[1..] {
            if self.delete_one(name, at) {
                any = true;
            } else {
                self.note(format!("{at}: deleteObject: Object \"{name}\" doesn't exist"));
            }
        }
        if any { "0" } else { "1" }.into()
    }

    /// Deletes one object; `false` if there is no such object (or it was
    /// already deleted).
    pub(crate) fn delete_one(&mut self, name: &str, at: &str) -> bool {
        let key = name.to_ascii_lowercase();
        if self.deleted.contains(&key) {
            return false;
        }
        let same = |n: &str| n.eq_ignore_ascii_case(name);
        // An animated object stops playing; the rest as for its kind.
        if let Some(i) = self.anim_index(name) {
            self.anims[i].gone = true;
        }
        // T4-5: runtime `KQEmitter` (`deleteObject lucfire`) can be spawned again later.
        if self.emitter_templates.values().any(|n| same(n)) {
            self.note(format!("{at}: deleteObject {name}: runtime emitter stopped (T4-5)"));
            self.requests.push(Request::StopEmitter { name: name.to_string(), at: at.to_string() });
            return true;
        }
        let what = if let Some(i) = self.items.index(name) {
            if self.items.objects[i].place == Place::Gone {
                return false;
            }
            self.items.objects[i].place = Place::Gone;
            let line = format!("{at}: deleteObject {name}: item gone");
            self.item_note(line);
            self.trap_visitor_deleted(name, "deleteObject");
            self.deleted_this_event.insert(key.clone());
            self.deleted.insert(key);
            return true;
        } else if let Some(i) = self.object_index(name) {
            let o = &mut self.objects[i];
            (o.gone, o.hidden) = (true, true);
            "scripted object"
        } else if let Some(c) = self.clickables.iter_mut().find(|c| same(&c.name)) {
            c.gone = true;
            "clickable object"
        } else if let Some(i) = self.door_index(name) {
            self.doors[i].gone = true;
            "door"
        } else if let Some(i) = self.chest_index(name) {
            let c = &mut self.chests[i];
            (c.gone, c.hidden) = (true, true);
            "chest"
        } else if let Some(i) = self.trap_index(name) {
            self.traps[i].gone = true;
            "trap"
        } else if let Some(i) = self.river_control_index(name) {
            self.river_controls[i].gone = true;
            "river control"
        } else if let Some(i) = self.hazers.iter().position(|h| !h.gone && same(&h.name)) {
            if let Some(orig) = self.hazers[i].remove() {
                if (orig - self.current_haze_distance).abs() >= 0.5 {
                    self.current_haze_distance = orig;
                    self.requests.push(Request::SetHaze {
                        haze: orig,
                        at: format!("{at}: deleteObject {name}: hazer restores origHazeEdge {orig:.0} (object-lighting.md rule 23d)"),
                        quiet: false,
                    });
                }
            }
            "hazer"
        } else if let Some(b) = self.buildings.iter_mut().find(|b| same(&b.name)) {
            b.collision_type = 0;
            "building (not clicked any more; its solid space for Connor and the camera stays: not built)"
        } else if self.known.contains(&key) {
            "placed object"
        } else {
            return false;
        };
        self.note(format!("{at}: deleteObject {name}: {what} deleted (not drawn, not clickable, no collision; events to it dropped)"));
        self.trap_visitor_deleted(name, "deleteObject");
        self.requests.push(Request::Delete { name: name.to_string(), at: at.to_string() });
        self.deleted_this_event.insert(key.clone());
        self.deleted.insert(key.clone());
        if let Some((file_key, orig_name, script)) = self.loaded_dormant.get(&key).cloned() {
            self.dormant.entry(file_key).or_insert((orig_name, script));
        }
        true
    }

    /// Whether `name` was deleted (events to it are dropped).
    pub(crate) fn is_gone(&self, name: &str) -> bool {
        self.deleted.contains(&name.to_ascii_lowercase())
    }

    /// Whether `name` was deleted (`deleteObject`, including prior saves/visits).
    pub fn is_deleted(&self, name: &str) -> bool {
        self.is_gone(name) || self.prior_gone.contains(&name.to_ascii_lowercase())
    }

    /// Whether `name`'s collider is out of the collision world now
    /// (`object-lighting.md` rule 41).
    pub fn is_switched_off(&self, name: &str) -> bool {
        self.switched_off.contains(&name.to_ascii_lowercase())
    }

    /// Whether placed object `name` is hidden now: a script's `setHidden`
    /// wins over its file's `hidden=` (`file_hidden`); scripted objects,
    /// chests and items as [`Self::is_hidden`].
    pub fn hidden_now(&self, name: &str, file_hidden: bool) -> bool {
        if let Some(h) = self.plain_hidden.get(&name.to_ascii_lowercase()) {
            return *h;
        }
        // M5 5g-7: a tracked object starts from its file's `hidden=`, so
        // its own state wins (`wizchest1` shown by `setHidden 0`).
        if self.object_index(name).is_some() || self.chest_index(name).is_some() || self.items.get(name).is_some() {
            return self.is_hidden(name);
        }
        file_hidden
    }

    /// Whether `name` is hidden now (scripted objects, chests, items;
    /// `objects.md` "Hidden objects"). Other objects: `false` (their
    /// hiding is fixed at load and known to the caller).
    pub fn is_hidden(&self, name: &str) -> bool {
        if let Some(i) = self.object_index(name) {
            return self.objects[i].hidden;
        }
        if let Some(i) = self.chest_index(name) {
            return self.chests[i].hidden;
        }
        self.items.get(name).is_some_and(|o| o.hidden)
    }

    /// `setActiveCamera <n>` (rule 42): 0 = Connor, any other number =
    /// the camera; the usage line if the word count is not 2.
    fn set_active_camera(&mut self, words: &[String], at: &str) -> String {
        let [_, n] = words else {
            self.note(format!("{at}: usage: setActiveCamera <0|1>: '{}'", words.join(" ")));
            return "1".into();
        };
        let camera = number_value(n) != 0.0;
        self.note(format!("{at}: setActiveCamera {n}: the draw distance is measured from {} from the next frame", if camera { "the camera" } else { "Connor" }));
        self.requests.push(Request::ActiveCamera { camera, at: at.to_string() });
        "0".into()
    }

    /// `makeActive <name> <n>` (rule 42): n not 0 = always near.
    fn make_active(&mut self, words: &[String], at: &str) -> String {
        let [_, name, n] = words else {
            self.note(format!("{at}: usage: makeActive <object> <0|1>: '{}'", words.join(" ")));
            return "1".into();
        };
        if !self.known.contains(&name.to_ascii_lowercase()) {
            self.note(format!("{at}: ERROR makeActive: unknown object '{name}'"));
            return "1".into();
        }
        let on = number_value(n) != 0.0;
        self.note(format!("{at}: makeActive {name} {n}: {} from the next frame", if on { "always near" } else { "back to the distance test" }));
        self.requests.push(Request::MakeActive { name: name.clone(), on, at: at.to_string() });
        "0".into()
    }

    /// `KQMusic::push|pop|play <file>` (`sound.md` rule 57f): push and pop
    /// go into the event queue and act 0.2 s of game time later, in the
    /// order sent; play acts at once. `create` and `delete` are obsolete.
    fn music_command(&mut self, words: &[String], at: &str) -> String {
        let verb = words[0].trim_start_matches("KQMusic::");
        if verb == "create" || verb == "delete" {
            self.note(format!("{at}: {} is obsolete, use music.kq instead", words[0]));
            return "0".into();
        }
        let Some(name) = words.get(1) else {
            self.note(format!("{at}: Usage: KQMusic::{verb} music_file"));
            return "1".into();
        };
        if verb == "play" {
            self.music.push(MusicRequest::Play(name.clone()));
            self.note(format!("{at}: KQMusic::play {name}: at once (rule 57f)"));
        } else {
            let now = self.now();
            self.queue.send(now, MUSIC_DELAY, MUSIC_TARGET, &words[0], std::slice::from_ref(name), at);
            self.note(format!("{at}: {} {name}: due at {:.4} s (rule 57f: 0.2 later)", words[0], now + MUSIC_DELAY));
        }
        "0".into()
    }

    /// `random [min] [max]` (`anim-scripts.md` rule 36, Q158 b): a whole
    /// number in `$Console::Return`: 0-100, 0-max or min-max; the numbers
    /// read as whole numbers; min + round(u × (max − min)), so the ends come
    /// up half as often. Four or more words: the usage line, 0 (inferred).
    fn random(&mut self, words: &[String], at: &str) -> String {
        let whole = |w: &String| number_value(w).trunc() as i64;
        let (min, max) = match words {
            [_] => (0, 100),
            [_, max] => (0, whole(max)),
            [_, min, max] => (whole(min), whole(max)),
            _ => {
                self.note(format!("{at}: usage: random [min] [max]; 0"));
                return "0".into();
            }
        };
        let u = f64::from(self.script_rng.fraction());
        let r = min + (u * (max - min) as f64).round() as i64;
        self.note(format!("{at}: random {min} {max}: {r}"));
        r.to_string()
    }

    /// `anim-scripts.md` rule 35 (Q158 a): a movement's cue `sendEvent
    /// <target> <Event> <numbers…>`, no delay word, queued for now. With an
    /// `@`, everything before it is dropped and the `@` is the name of the
    /// object playing the movement (`owner`). `None`: not a `sendEvent` cue.
    pub fn cue_event(&mut self, owner: &str, cue: &str) -> Option<String> {
        let t = cue.trim();
        if !t.get(..9).is_some_and(|w| w.eq_ignore_ascii_case("sendEvent")) {
            return None;
        }
        let text = match t.find('@') {
            Some(i) => format!("{owner}{}", &t[i + 1..]),
            None => t[9..].to_string(),
        };
        let words: Vec<String> = text.split_whitespace().map(str::to_string).collect();
        let [target, kind, data @ ..] = &words[..] else {
            return Some(format!("sendEvent cue '{t}' without a target and an event; nothing"));
        };
        if !self.known.contains(&target.to_ascii_lowercase()) {
            return Some(format!("sendEvent cue to unknown object '{target}'; not sent"));
        }
        if !EVENT_TYPES.contains(&kind.as_str()) {
            return Some(format!("sendEvent cue: event type '{kind}' unknown to us; not sent"));
        }
        let now = self.now();
        self.queue.send(now, 0.0, target, kind, data, &format!("a cue of {owner}"));
        Some(format!("sendEvent {target} {kind} {} queued for now (anim-scripts.md rule 35)", data.join(" ")))
    }

    /// A cue's action: a `sendEvent` (rule 35), else a sound or the
    /// cut-short switch ([`Self::cue_sound`]).
    fn cue_action(&mut self, owner: &str, what: &str, cue: &str, position: [f32; 3]) -> String {
        match self.cue_event(owner, cue) {
            Some(line) => line,
            None => self.cue_sound(what, cue, position).to_string(),
        }
    }

    /// `sendEvent <delay> <object> <type> [data…]`.
    fn send_event(&mut self, words: &[String], at: &str) -> String {
        if words.len() < 4 {
            self.note(format!("{at}: usage: sendEvent <delay> <object> <EventType> [data]: '{}'", words.join(" ")));
            return "1".into();
        }
        let (delay, target, kind) = (&words[1], &words[2], &words[3]);
        if !looks_like_number(delay) {
            self.note(format!("{at}: sendEvent: delay '{delay}' is not a number; not sent"));
            return "1".into();
        }
        if !self.known.contains(&target.to_ascii_lowercase()) {
            self.note(format!("{at}: ERROR sendEvent to unknown object '{target}'; not sent"));
            return "1".into();
        }
        if !EVENT_TYPES.contains(&kind.as_str()) {
            self.note(format!("{at}: ERROR sendEvent: event type '{kind}' unknown to us; not sent"));
            return "1".into();
        }
        let delay = number_value(delay);
        let now = self.now();
        self.queue.send(now, delay, target, kind, &words[4..], at);
        self.note(format!("{at}: sendEvent {delay} {target} {kind} {} (due at {:.4} s)", words[4..].join(" "), now + delay.max(0.0)));
        "0".into()
    }
}

/// A tuple from five script words (`talking.md` rule 14: the file as a
/// 16-bit number, the others as single bytes); `None` if one is not a
/// number.
pub(crate) fn tuple_of(words: &[String]) -> Option<Tuple> {
    if words.len() != 5 || !words.iter().all(|w| looks_like_number(w)) {
        return None;
    }
    let n = |k: usize| number_value(&words[k]) as i64;
    Some(Tuple::new(n(0) as u16, n(1) as u8, n(2) as u8, n(3) as u8, n(4) as u8))
}

impl WorldState {
    /// The `KQMonster` (or Connor) called `name`, as the world writes it
    /// (`talking.md` rule 6).
    pub(crate) fn monster_name(&self, name: &str) -> Option<String> {
        if name.eq_ignore_ascii_case(CONNOR) {
            return Some(CONNOR.to_string());
        }
        self.monsters.iter().find(|m| m.name.eq_ignore_ascii_case(name)).map(|m| m.name.clone())
    }

    /// Where the object called `name` stands now (its placement's
    /// position; Connor's from the caller), `None` if there is none.
    pub fn object_point(&self, name: &str) -> Option<[f32; 3]> {
        if name.eq_ignore_ascii_case(CONNOR) {
            return self.connor_at;
        }
        if self.is_gone(name) {
            return None;
        }
        if let Some(i) = self.door_index(name) {
            return Some(self.doors[i].door.placement().position);
        }
        if let Some(i) = self.chest_index(name) {
            return Some(self.chests[i].chest.placement().position);
        }
        if let Some(i) = self.object_index(name) {
            return Some(self.objects[i].player.placement().position);
        }
        if let Some(i) = self.anim_index(name) {
            return Some(self.anims[i].player.placement().position);
        }
        if let Some(i) = self.river_control_index(name) {
            return Some(self.river_controls[i].placement.position);
        }
        if let Some(m) = self.monsters.iter().find(|m| m.name.eq_ignore_ascii_case(name)) {
            return Some(m.position);
        }
        if let Some(o) = self.items.get(name) {
            return o.placement().map(|p| p.position);
        }
        self.live_clickable(name).map(|i| self.clickables[i].placement.position)
    }

    /// `KQMonster::speak <issuer> <to> <file> <noun> <verb> <case> <first>
    /// <last> [nofade]` (`talking.md` rules 6-9).
    pub(crate) fn speak(&mut self, words: &[String], at: &str) -> String {
        let usage = "usage: KQMonster::speak <issuer> <to> <file> <noun> <verb> <case> <first> <last> [nofade]";
        if !(9..=10).contains(&words.len()) {
            self.note(format!("{at}: {usage} (got {} words); nothing", words.len()));
            return "1".into();
        }
        let Some(first) = tuple_of(&words[3..8]) else {
            self.note(format!("{at}: {usage}: a number is not a number: '{}'; nothing", words.join(" ")));
            return "1".into();
        };
        if !looks_like_number(&words[8]) {
            self.note(format!("{at}: {usage}: <last> '{}' is not a number; nothing", words[8]));
            return "1".into();
        }
        // Rule 6: `nofade` only as the 10th word, exactly.
        let nofade = words.get(9).is_some_and(|w| w == "nofade");
        if words.len() == 10 && !nofade {
            self.note(format!("{at}: 10th word '{}' is not 'nofade': ignored", words[9]));
        }
        let Some(issuer) = self.monster_name(&words[1]) else {
            self.note(format!("{at}: console: '{}' is not KQMonster; nothing (rule 6)", words[1]));
            return "1".into();
        };
        // Rule 8: Connor or the partner while either is in its talk state.
        if self.speak_ignored(&issuer) {
            self.talk_note(format!("{at}: KQMonster::speak {issuer}: ignored: {issuer} or the conversation's partner is in a talk state (talking.md rule 8)"));
            return "0".into();
        }
        let last_word = number_value(&words[8]) as i64 as u8;
        let last = if last_word == 0 {
            match self.talk.book.last_of_run(first) {
                Some(l) => l,
                None => {
                    self.note(format!("{at}: <last> 0 and line {first} is not in its message file: tried as one line (it will be dropped)"));
                    first.seq
                }
            }
        } else {
            last_word
        };
        let s = Speak { issuer: issuer.clone(), first, last, nofade };
        let to = &words[2];
        let head = format!("{at}: KQMonster::speak {issuer} to {to}: {first}…{last}{}", if last_word == 0 { " (<last> 0)" } else { "" });
        let now = self.now();
        let line = if to.eq_ignore_ascii_case(&issuer) {
            format!("{head}: to itself, no turn; {}", self.talk.queue(&s, now))
        } else {
            match self.object_point(to) {
                None => format!("{head}: no object '{to}': no turn; {}", self.talk.queue(&s, now)),
                Some(_) if issuer == CONNOR && !self.connor_can_turn => {
                    format!("{head}: Connor is not in Wait or Move: no turn; {}", self.talk.queue(&s, now))
                }
                Some(p) if issuer == CONNOR => {
                    use crate::connor_auto::{AutoKind, AutoMove};
                    self.requests.push(Request::ConnorAuto { auto: AutoMove::new(AutoKind::Point, [p[0], p[1]], None), at: at.to_string() });
                    format!("{head}: Connor turns to face {to} at ({:.0}, {:.0}) (rule 7); {}", p[0], p[1], self.talk.queue_later(s, now))
                }
                Some(p) => {
                    // characters.md rule 23 (M4 4d-4): the character turns,
                    // unless noTurn.
                    let turned = match self.character_index(&issuer) {
                        Some(i) => self.anims[i].character.as_mut().unwrap().ask_turn([p[0], p[1]]).to_string(),
                        None => "not a drawn character: nothing turns".to_string(),
                    };
                    self.character_log.push(format!("update {}: {issuer}: speak to {to}: {turned}", self.updates));
                    format!(
                        "{head}: {issuer} turns to face {to} at ({:.0}, {:.0}) (rule 7, Q103 d: always, no state check): {turned}; {}",
                        p[0],
                        p[1],
                        self.talk.queue_later(s, now)
                    )
                }
            }
        };
        self.talk_note(line);
        "0".into()
    }

    /// A line for the current log and `talk.log`.
    fn talk_note(&mut self, line: String) {
        self.talk.log.push(format!("t {:8.3}: {line}", self.now()));
        self.note(line);
    }

    /// `KQMonster::clearSpeak <name>` (rule 15).
    fn clear_speak(&mut self, words: &[String], at: &str) -> String {
        let Some(name) = words.get(1) else {
            self.note(format!("{at}: usage: KQMonster::clearSpeak <name>; nothing"));
            return "1".into();
        };
        let now = self.now();
        self.talk.clear(name, now);
        self.note(format!("{at}: KQMonster::clearSpeak {name} (talk.log)"));
        // conversation.md rule 23: a partner's conversation queue too; the
        // partner to Wait, Connor sent an empty "line finished" (his mouth
        // to rest, his notify group TalkComplete 0 0 0 0 0); his talk state
        // goes on.
        if let Some(line) = self.talk.clear_conv(name, now) {
            let mut notes = vec![line];
            if let Some(i) = self.character_index(name) {
                let a = &mut self.anims[i];
                let who = a.player.name.clone();
                let line = a.character.as_mut().unwrap().set_state(&mut a.player, "Wait", &[], now);
                self.character_note(&who, format!("clearSpeak on a partner: {line} (conversation.md rule 23)"));
                notes.push(format!("{who} to Wait"));
            }
            self.talk.events.push(crate::talk::TalkEvent::Mouth { id: 0, speaker: CONNOR.into(), shape: 0 });
            let data: Vec<String> = vec!["0".into(); 5];
            let recipients = self.notify.get(&CONNOR.to_ascii_lowercase()).cloned().unwrap_or_default();
            for r in &recipients {
                self.queue.send(now, 0.0, r, "TalkComplete", &data, &format!("clearSpeak {name}"));
            }
            notes.push(format!(
                "Connor: an empty line finished: mouth at rest; his notify group gets TalkComplete 0 0 0 0 0: {}",
                if recipients.is_empty() { "nobody".to_string() } else { recipients.join(", ") }
            ));
            self.conversation_note(format!("{at}: KQMonster::clearSpeak {name} on a partner (rule 23): {}; Connor's talk state goes on", notes.join("; ")));
        }
        "0".into()
    }

    /// `KQMonster::testMessage f n v c [s] f n v c [s]` (rule 14): 0 when
    /// the two tuples are equal, 1 otherwise.
    fn test_message(&mut self, words: &[String], at: &str) -> String {
        let n = match words.len() {
            9 => 4,
            11 => 5,
            k => {
                self.note(format!(
                    "{at}: usage: KQMonster::testMessage f n v c f n v c; usage: KQMonster::testMessage f n v c s f n v c s (got {k} words); 1"
                ));
                return "1".into();
            }
        };
        let pad = |w: &[String]| -> Vec<String> { w.iter().cloned().chain((n == 4).then(|| "0".to_string())).collect() };
        let (a, b) = (tuple_of(&pad(&words[1..1 + n])), tuple_of(&pad(&words[1 + n..])));
        let equal = a.is_some() && a == b;
        let show = |t: Option<Tuple>| {
            t.map_or("(not numbers)".to_string(), |t| if n == 4 { format!("{} {} {} {}", t.file, t.noun, t.verb, t.case) } else { t.to_string() })
        };
        self.talk_note(format!("{at}: testMessage {} vs {}: {}", show(a), show(b), if equal { "equal: 0" } else { "different: 1" }));
        if equal { "0" } else { "1" }.into()
    }

    /// U-2 (`fighting.md` 7a, Q195 a): a camera flight has ended (the
    /// viewer runs the flights): Cue 201 to Connor, who passes it on.
    pub fn camera_flight_ended(&mut self) {
        let now = self.now();
        self.queue.send(now, 0.0, CONNOR, "KQCueEvent", &["201".to_string(), "0".to_string()], "the end of a camera flight");
        self.note("a camera flight ended: Cue 201 to Connor (fighting.md 7a)");
    }

    /// `KQMonster::stateChangeNotify <recipient> <issuer>` and
    /// `clearStateChangeNotify` (rule 13).
    fn state_change_notify(&mut self, words: &[String], at: &str) -> String {
        let [_, recipient, issuer] = words else {
            self.note(format!("{at}: usage: {} <recipient> <issuer>; nothing", words[0]));
            return "1".into();
        };
        let list = self.notify.entry(issuer.to_ascii_lowercase()).or_default();
        let line = if words[0] == "KQMonster::stateChangeNotify" {
            if list.iter().any(|r| r.eq_ignore_ascii_case(recipient)) {
                format!("{recipient} already hears {issuer}")
            } else {
                list.push(recipient.clone());
                format!("{recipient} now hears {issuer}'s TalkComplete and StateChange")
            }
        } else {
            let before = list.len();
            list.retain(|r| !r.eq_ignore_ascii_case(recipient));
            if list.len() < before {
                format!("{recipient} no longer hears {issuer}")
            } else {
                format!("{recipient} did not hear {issuer}; nothing")
            }
        };
        self.talk_note(format!("{at}: {}: {line}", words[0]));
        "0".into()
    }

    /// `characters.md` rules 15-16 (Q156): every character whose state
    /// number changed since the last look sends `StateChange <who> <old>
    /// <new>` to each recipient registered for it, through the queue with
    /// no delay. Connor's number comes from the caller. **Stand-in:** we
    /// look once per update, so two changes in one update are one message
    /// (old = before both). Rule 16a (Q163): "no state" is 0, every
    /// character starts in it, and leaving it is sent with `$4` = 0, also
    /// when the first look already finds a real state (killed or started
    /// before it); a change to it is not sent (we never make one).
    pub fn state_changes(&mut self) {
        let mut now: Vec<(String, Option<u32>, bool)> = Vec::new();
        if let Some(n) = self.connor_state {
            now.push((CONNOR.to_string(), Some(n), false));
        }
        for a in &self.anims {
            if let Some(c) = a.character.as_deref().filter(|_| !a.gone) {
                now.push((a.player.name.clone(), c.state.number(), true));
            }
        }
        let t = self.now();
        for (who, number, character) in now {
            let key = who.to_ascii_lowercase();
            let Some(new) = number else {
                self.state_seen.insert(key, 0);
                continue;
            };
            let seen = self.state_seen.insert(key.clone(), new);
            let Some(old) = seen.or(character.then_some(0)).filter(|&o| o != new) else { continue };
            let recipients = self.notify.get(&key).cloned().unwrap_or_default();
            if recipients.is_empty() {
                continue;
            }
            let data = [who.clone(), old.to_string(), new.to_string()];
            for r in &recipients {
                self.queue.send(t, 0.0, r, "StateChange", &data, &format!("{who}'s state change"));
            }
            self.note(format!("{who}: state {old} -> {new}: StateChange to {} (characters.md rule 15)", recipients.join(", ")));
        }
    }

    /// Connor's built-in remarks (`talking.md` rule 19): one line through
    /// his queue, without turning. Returns a line for the log.
    pub fn connor_remark(&mut self, t: Tuple, what: &str) -> String {
        let s = Speak { issuer: CONNOR.to_string(), first: t, last: t.seq, nofade: false };
        let line = self.talk.queue(&s, self.now());
        format!("Connor's \"{what}\" remark {t}: {line}")
    }

    /// A chest's `Take…` / `Empty…` remark (`talking.md` rule 19,
    /// `chests.md` rules 8-10): its six numbers are the tuple and the last
    /// sequence (`End`, 0: the run). Connor turns to the chest first
    /// unless it has `doNotPointAt`, then the 0.5 s wait; the turn and the
    /// wait go together and don't depend on his state (Q103 e: any state,
    /// unlike `speak`); with `doNotPointAt` queued at once.
    fn chest_remark(&mut self, c: &ActiveChest, r: crate::chest::Remark) -> String {
        let [f, n, v, k, q, end] = r.0;
        let first = Tuple::new(f as u16, n as u8, v as u8, k as u8, q as u8);
        let last = if end == 0 { self.talk.book.last_of_run(first).unwrap_or(first.seq) } else { end as u8 };
        let s = Speak { issuer: CONNOR.to_string(), first, last, nofade: false };
        let now = self.now();
        let at = c.chest.placement().position;
        let line = if c.do_not_point_at {
            format!("doNotPointAt: no turn; {}", self.talk.queue(&s, now))
        } else {
            use crate::connor_auto::{AutoKind, AutoMove};
            let why = format!("chest {} remark", c.chest.name);
            self.requests.push(Request::ConnorAuto { auto: AutoMove::new(AutoKind::Point, [at[0], at[1]], None), at: why });
            let state = if self.connor_can_turn { "Wait or Move" } else { "not Wait or Move" };
            format!("Connor ({state}) turns to face the chest at ({:.0}, {:.0}) (any state, Q103 e); {}", at[0], at[1], self.talk.queue_later(s, now))
        };
        format!("{first}…{last}: {line}")
    }

    /// Lines for `talk.log` since the last call.
    pub fn take_talk_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.talk.log)
    }
}

impl Active {
    /// Runs `script` with `args` (`$1`, `$2`, ...) at once, as a script
    /// line naming it would (M6 6e-4b: a portal's `exitScript` with its
    /// name and `Exit`, `world-change.md` rule 20.4). False if the world
    /// has no such script.
    pub fn run_script(&mut self, script: &str, args: &[String]) -> bool {
        let file = if script.contains('.') { script.to_string() } else { format!("{script}.cs") };
        if ScriptHost::read(&self.world, &file).is_none() {
            self.world.note(format!("script {file} {}: no such script in this world; nothing", args.join(" ")));
            return false;
        }
        self.world.note(format!("script {file} {}", args.join(" ")));
        self.scripts.call(&file, args, &mut self.world);
        true
    }

    /// A test option (`--command`, viewer): one script command, its words
    /// split at spaces (no variables, no quotes), run as if a script did.
    /// Returns its result, or `None` for a command the world doesn't know.
    pub fn test_command(&mut self, line: &str, at: &str) -> Option<String> {
        let words: Vec<String> = line.split_whitespace().map(str::to_string).collect();
        if words.is_empty() {
            return None;
        }
        self.world.note(format!("{at}: {line}"));
        ScriptHost::world_command(&mut self.world, &words, at)
    }

    /// The viewer's `--command`: one command as a script run of its own,
    /// so its end is an event's end (a name it deleted is free afterwards,
    /// as after any script; K-3's check). Unit tests use
    /// [`Self::test_command`], which keeps the event open.
    pub fn command_event(&mut self, line: &str, at: &str) -> Option<String> {
        let result = self.test_command(line, at);
        self.flush_calls();
        ScriptHost::event_done(&mut self.world);
        result
    }
}

impl ScriptHost for WorldState {
    fn read(&self, name: &str) -> Option<Vec<u8>> {
        let base = name.rsplit(['/', '\\']).next().unwrap_or(name).to_ascii_lowercase();
        self.sources.get(&base).cloned()
    }

    fn world_command(&mut self, words: &[String], at: &str) -> Option<String> {
        match words[0].as_str() {
            "sendEvent" => Some(self.send_event(words, at)),
            "KQObject::collisionType" => Some(self.collision_type(words, at)),
            "KQObject::collision" => Some(self.collision_mask(words, at)),
            "KQConner::setRun" => Some(self.set_run(words, at)),
            "KQConner::setLevel" => Some(self.set_level(words, at)),
            "KQConner::inTrap" => Some(self.connor_in_trap(words, at)),
            "KQConner::removeFromTrap" => Some(self.connor_remove_from_trap(words, at)),
            c if c.starts_with("KQConner::setRope") => self.rope_command(words, at),
            "KQConner::getDoMode" => {
                // pushing.md "Words used here": the hand mode, sword 0, bow
                // 1, empty hands 4 (the game's help text); ranged-weapons.md
                // rule 1 (M5 5f-3).
                let mode = self.weapon_mode.number();
                self.note(format!("{at}: KQConner::getDoMode: {mode} ({:?} ready)", self.weapon_ready));
                Some(mode.to_string())
            }
            "KQConner::setDoMode" => {
                // ranged-weapons.md rule 9 (M5 5f-3): the request waits for
                // the viewer, which puts him into standing and plays the swap.
                // The optional movement word is not used (no Daventry script
                // gives one).
                let Some(mode) = words.get(1).and_then(|w| w.parse::<i64>().ok()).and_then(crate::weapons::WeaponMode::from_number) else {
                    self.note(format!("{at}: usage: KQConner::setDoMode 0|1|4 [movement]; nothing"));
                    return Some("1".into());
                };
                let extra = words.get(2).map_or(String::new(), |m| format!(" (movement {m} not used)"));
                self.note(format!("{at}: KQConner::setDoMode {}: asks for {}{extra} (ranged-weapons.md rule 9)", mode.number(), mode.name()));
                self.ask_weapon(crate::weapons::Ask::Script(mode), &format!("{at}: setDoMode {}", mode.number()));
                Some("0".into())
            }
            "KQConner::JumpDir" => Some(self.jump_dir(at)),
            "KQConner::endJump" => Some(self.end_jump(at)),
            "KQCamera::setRange" => Some(self.set_range(words, at)),
            "KQCamera::addCamLoc" | "KQCamera::flyToCamLoc" | "KQCamera::cutToCamLoc" => Some(self.cam_loc(words, at)),
            "KQCamera::shake" => Some(self.cam_shake(words, at)),
            "KQMonster::inventory" | "give" => Some(self.make_item(words, at)),
            "KQMonster::dropItem" => Some(self.drop_item_command(words, at)),
            "KQMonster::checkInventory" => Some(self.check_inventory(words, at)),
            "KQConner::pay" => {
                if words.len() != 3 {
                    self.note(format!("{at}: usage: KQConner::pay <itemType> <quantity>; nothing"));
                    Some("0".into())
                } else {
                    let qty = number_value(&words[2]).trunc() as i64;
                    Some(crate::connor_inventory::pay(self, &words[1], qty, at))
                }
            }
            "KQConner::setRelDamage" => Some(self.set_rel_damage(words, at)),
            "KQConner::reduceHealth" => Some(self.reduce_health_cmd(words, at)),
            "KQObject::setFootStepSound" => Some(self.set_footstep_sound_cmd(words, at)),
            "KQCamera::setHeight2" => Some(self.camera_set_height2_cmd(words, at)),
            "KQCamera::setHeight" => Some(self.camera_set_height_cmd(words, at)),
            "killGame" => {
                self.note(format!("{at}: killGame: clearing running game state (script-commands.md rule 12l)"));
                self.requests.push(Request::KillGame { at: at.to_string() });
                Some("0".into())
            }
            "doCredits" => {
                self.note(format!("{at}: doCredits: opening Credits screen (script-commands.md rule 12l)"));
                self.requests.push(Request::DoCredits { at: at.to_string() });
                Some("0".into())
            }
            "checkSave" => {
                let v = if self.saved_this_session { "1" } else { "0" };
                self.note(format!("{at}: checkSave -> {v} (script-commands.md rule 12l)"));
                Some(v.into())
            }
            "KQConner::addImmunity" => Some(self.add_immunity(words, at)),
            "KQMonster::preSpecial" => Some(self.pre_special(words, at)),
            "conClickItem" => Some(self.con_click_item(words, at)),
            "cls" => {
                self.note(format!("{at}: cls: debug console clear (no-op, script-commands.md rule 12d)"));
                Some("0".into())
            }
            "getConInventory" => Some(self.get_con_inventory(at)),
            "exist" => Some(self.exist(words, at)),
            "setHaze" => {
                // object-lighting.md rule 33a (Q161): always 0.
                match words {
                    [_, n] => {
                        let haze = number_value(n) as f32;
                        self.current_haze_distance = haze;
                        self.note(format!("{at}: setHaze {n}: haze {haze:.0}, visible {:.0}: handed to the viewer (object-lighting.md rule 33a)", 1.5 * haze));
                        self.requests.push(Request::SetHaze { haze, at: at.to_string(), quiet: false });
                    }
                    _ => self.note(format!("{at}: usage: setHaze hazeVal; nothing changes")),
                }
                Some("0".into())
            }
            "KQMonster::add" => Some(self.monster_add(words, at)),
            "terAnimSwitch" => {
                match words {
                    [_, name] | [_, name, _] => {
                        let flag = words.get(2).map(|w| number_value(w) != 0.0);
                        self.note(format!("{at}: terAnimSwitch {name}{}: handed to the viewer (emitters.md \"terAnimSwitch\")", flag.map_or(String::new(), |f| format!(" repeat {f}"))));
                        self.requests.push(Request::TerAnimSwitch { name: name.to_string(), flag, at: at.to_string() });
                    }
                    _ => self.note(format!("{at}: usage: terAnimSwitch <animator> [repeatFlag]; nothing")),
                }
                Some("0".into())
            }
            "matchHeights" => {
                if words.len() == 6 {
                    let n: [i64; 5] = std::array::from_fn(|k| number_value(&words[k + 1]) as i64);
                    self.note(format!("{at}: matchHeights {n:?}: handed to the viewer (terrain.md \"matchHeights\")"));
                    self.requests.push(Request::MatchHeights { words: n, at: at.to_string() });
                } else {
                    self.note(format!("{at}: usage: matchHeights minX minY maxX maxY frames; nothing"));
                }
                Some("0".into())
            }
            "KQObject::setAccepts" => Some(self.set_accepts(words, at)),
            "getEndLoop" => Some(self.get_end_loop(words, at)),
            "setDeleteWhenDone" => Some(self.set_delete_when_done(words, at)),
            "KQMonster::setState" => Some(self.set_state(words, at)),
            "setCombatLevel" => Some(self.set_combat_level(words, at)),
            "KQMonster::setHome" => Some(self.set_home(words, at)),
            "KQObject::getLoc" | "getLoc" | "getloc" => Some(self.get_loc(words, at)),
            "random" => Some(self.random(words, at)),
            "loadObject" => Some(self.load_object(words, at)),
            "KQObject::tossItems" => Some(self.toss_items(words, at)),
            "checkDistance" => Some(self.check_distance(words, at)),
            "KQMonster::goHome" | "KQMonster::setAlarmRadius" | "KQMonster::setChaseRadius" | "KQMonster::setHomeRadius" => Some(self.monster_ai_command(words, at)),
            "makeTranslucent" => Some(self.make_translucent(words, at)),
            "KQObject::setUseGravity" | "KQMonster::setMonUseGravity" | "KQMonster::setCanTurn" | "KQMonster::changeAnmFile" => {
                Some(self.character_switch(words, at))
            }
            "move" => Some(self.move_command(words, at)),
            "tileExit" | "deadHallTeleport" => Some(self.tile_command(words, at)),
            "KQMonster::setReactPercent" | "KQMonster::setSpecialReact" => Some(self.react_command(words, at)),
            "KQConner::setRequiredWeaponMode" => Some(self.required_weapon_mode_command(words, at)),
            "invClick" => Some(self.inv_click(words, at)),
            "KQObject::lightOnFire" => Some(self.light_on_fire(words, at)),
            "KQCamera::setCamRelConner" | "KQCamera::setCamRelObj" => Some(self.cam_rel(words, at)),
            "KQMonster::walkSlope" => Some(self.walk_slope(words, at)),
            "KQCamera::follow" => Some(self.camera_follow(words, at)),
            "handsOff" => Some(self.hands_off(words, at)),
            "setLowerGui" | "setUpperGui" | "setMapGui" | "getGuiStatus" => Some(self.gui_command(words, at)),
            "KQMap::activate" | "KQMap::deactivate" | "KQMap::stopLoc" | "KQMap::useFog" | "KQMap::setFogRadius" | "addMapIcon" | "removeMapIcon" => Some(self.map_command(words, at)),
            "onTeleport" | "offTeleport" | "earnTeleport" | "teleportersEarned" => Some(self.teleport_command(words, at)),
            "goldCoinPersists" => Some(self.gold_coin_persists(words, at)),
            "setConnorFlag" => Some(self.set_connor_flag(words, at)),
            "getConnorFlag" => Some(self.get_connor_flag(words, at)),
            "KQObject::dither" => Some(self.dither(words, at)),
            "KQObject::changeBmp" => Some(self.change_bmp(words, at)),
            "KQConner::checkInvisible" => {
                let v = u8::from(self.connor_invisible());
                self.note(format!("{at}: KQConner::checkInvisible: {v} (potions.md rule 28)"));
                Some(v.to_string())
            }
            "setThirdPerson" => Some(self.set_third_person(words, at)),
            "setFirstPerson" => Some(self.set_first_person(words, at)),
            "KQConner::walkTo" | "KQConner::runTo" | "pointAndCue" => Some(self.connor_auto(words, at)),
            "walkExit" => {
                self.note(format!("{at}: walkExit: a scripted walk ends now, with its cue (anim-scripts.md rule 24)"));
                self.requests.push(Request::WalkExit { at: at.to_string() });
                Some("0".into())
            }
            "loadKQ" => Some(self.load_kq(words, at)),
            "loadAnim" => Some(self.load_anim(words, at)),
            "pauseAnim" | "setAnimPos" => Some(self.anim_pos(words, at)),
            "setActiveCamera" => Some(self.set_active_camera(words, at)),
            "makeActive" => Some(self.make_active(words, at)),
            "KQSound::play" => Some(self.play_sound(words, at)),
            "KQMusic::push" | "KQMusic::pop" | "KQMusic::play" | "KQMusic::create" | "KQMusic::delete" => {
                Some(self.music_command(words, at))
            }
            "deleteObject" => Some(self.delete_objects(words, at)),
            "KQMonster::speak" => Some(self.speak(words, at)),
            "KQConner::conversation" => Some(self.conversation_command(words, at)),
            "KQMonster::clearSpeak" => Some(self.clear_speak(words, at)),
            "KQMonster::testMessage" => Some(self.test_message(words, at)),
            "KQMonster::stateChangeNotify"
            | "KQMonster::clearStateChangeNotify"
            | "KQMonster::clearstateChangeNotify" => Some(self.state_change_notify(words, at)),
            "KQObject::setScript" => Some(self.set_script(words, at)),
            "KQObject::setDontLook" | "KQObject::setHidden" => Some(self.item_change(words, at)),
            "mouseAction" => Some(self.mouse_action(words, at)),
            "KQGame::selectScreen" => Some(self.select_screen(words, at)),
            "allowShadows" => Some(self.allow_shadows_cmd(words, at)),
            "playMovie" | "playmovie" => Some(self.play_movie_cmd(words, at)),
            "playAvi" | "playavi" => Some(self.play_avi_cmd(words, at)),
            "KQObject::setGroupsActive3D" => Some(self.set_groups_active_cmd(words, false, at)),
            "KQObject::setGroupsActive3DFar" => Some(self.set_groups_active_cmd(words, true, at)),
            "useAlternateLightmap" => Some(self.use_alternate_lightmap(words, at)),
            "doPopup" => Some(self.do_popup(words, at)),
            "notStartingHelp" => Some(self.not_starting_help_cmd(words, at)),
            "stopHelp" | "stophelp" => Some(self.stop_help_cmd(at)),
            "preloadShape"
            | "preloadResource"
            | "KQObject::preloadResources"
            | "purgeResource"
            | "purgeResources"
            | "lockShape"
            | "lockInterior"
            | "KQGame::letCatchUp"
            | "activatePersistMgr"
            | "setLoadProgress" => {
                self.note(format!("{at}: {} (loading/cache hint -> 0; script-commands.md)", words[0]));
                Some("0".into())
            }
            "blackOut" | "loadPalette" | "newSky" | "resetHazeColor" => {
                self.note(format!("{at}: {} (world-start hint; handled on load)", words[0]));
                Some("0".into())
            }
            _ => None,
        }
    }

    fn log(&mut self, line: String) {
        self.note(line);
    }

    fn take_vars(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.vars_out)
    }

    fn take_calls(&mut self) -> Vec<(String, Vec<String>)> {
        std::mem::take(&mut self.calls_out)
    }

    fn event_done(&mut self) {
        self.deleted_this_event.clear();
    }
}

impl WorldState {
    /// Whether any help popup (`doPopup` or F1 help book) is open (`interface.md` rules 55–56).
    pub fn help_open(&self) -> bool {
        self.help.is_open()
    }

    /// Evaluates Connor at `pos` against all `KQHazer` zones (`object-lighting.md` rules 23a–23d).
    pub(crate) fn hazers_check(&mut self, pos: [f32; 3], why: &str) {
        use crate::hazer::HazerEvent;
        for i in 0..self.hazers.len() {
            let current = self.current_haze_distance;
            let Some(ev) = self.hazers[i].step(pos, current) else { continue };
            let name = self.hazers[i].name.clone();
            match ev {
                HazerEvent::Entered(h) => {
                    let orig = self.hazers[i].orig_haze_edge;
                    self.note(format!(
                        "hazer {name}: entered ({why}) at ({:.0}, {:.0}, {:.0}); saved origHazeEdge {orig:.0}, target haze {h:.0} (object-lighting.md rule 23b)",
                        pos[0], pos[1], pos[2]
                    ));
                    if (h - self.current_haze_distance).abs() >= 0.5 {
                        self.current_haze_distance = h;
                        self.requests.push(Request::SetHaze {
                            haze: h,
                            at: format!("hazer {name} entered (object-lighting.md rule 23b)"),
                            quiet: false,
                        });
                    }
                }
                HazerEvent::Updated(h) => {
                    if (h - self.current_haze_distance).abs() >= 1.0 {
                        self.current_haze_distance = h;
                        self.requests.push(Request::SetHaze {
                            haze: h,
                            at: format!("hazer {name} ramp ({why}) -> {h:.0} (object-lighting.md rule 23c)"),
                            quiet: true,
                        });
                    }
                }
                HazerEvent::Exited(orig) => {
                    self.note(format!(
                        "hazer {name}: exited ({why}) at ({:.0}, {:.0}, {:.0}); restored origHazeEdge {orig:.0} (object-lighting.md rule 23c)",
                        pos[0], pos[1], pos[2]
                    ));
                    if (orig - self.current_haze_distance).abs() >= 0.5 {
                        self.current_haze_distance = orig;
                        self.requests.push(Request::SetHaze {
                            haze: orig,
                            at: format!("hazer {name} exited -> {orig:.0} (object-lighting.md rule 23c)"),
                            quiet: false,
                        });
                    }
                }
            }
        }
    }
}

/// The scripts and the world they act on.
pub struct Active {
    pub scripts: Scripts,
    pub world: WorldState,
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
                clickables,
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
                dormant: BTreeMap::new(),
                loaded_dormant: BTreeMap::new(),
                emitter_templates: BTreeMap::new(),
                add_prototypes: BTreeMap::new(),
                came_in: Vec::new(),
                start_states: BTreeMap::new(),
                deleted_this_event: BTreeSet::new(),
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
                poison_sound_at: f64::NEG_INFINITY,
                rock_aim: None,
                connor_heading: 0.0,
                connor_react: (None, None),
                required_weapon_mode: (-1, None),
                on_fire: BTreeSet::new(),
                monsters: Vec::new(),
                dormant_monsters: Vec::new(),
                characters_in_range: BTreeSet::new(),
                frozen: BTreeSet::new(),
                characters_solid: BTreeSet::new(),
                character_colliders: Vec::new(),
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

    fn building_index(&self, name: &str) -> Option<usize> {
        self.world.buildings.iter().position(|b| b.name.eq_ignore_ascii_case(name))
    }

    /// A scripted pushable was pushed (`pushing.md` rules 3, 10): its
    /// script runs with `$1` = its name, `$2` = `Push`. Returns `false`
    /// when it is still a pushable afterwards (its script didn't take
    /// control, or it has none): the caller makes its later touches wall
    /// hits ("Do not reproduce").
    /// `connor-collision.md` rules 7-10 (D-10a): Connor's move touched
    /// object `name` (its own `colliderMask` is `mask`) with the surface
    /// direction `normal` (from the object toward him). With a script,
    /// `conCollisionAction` and a mask covering Connor's type 4, it runs
    /// `ConnorCollision <n>`, unless the last touch in that direction was
    /// 0.2 s ago or less; every touch sets that direction's time. `None`
    /// when it is not such an object.
    pub fn connor_touch(&mut self, name: &str, normal: [f32; 3], mask: u32) -> Option<String> {
        let key = name.to_ascii_lowercase();
        if let Some(tile) = self.world.swamp_tiles.get(&key).cloned() {
            let now = self.world.now();
            let prev = tile.last_touch;
            if let Some(t) = self.world.swamp_tiles.get_mut(&key) {
                t.last_touch = Some(now);
            }
            let safe = self.is_swamp_tile_safe(&key);
            let armed = self.swamp_tile_armed();
            let ready = prev.is_none_or(|t| now - t > crate::swamp_tile::TOUCH_COOLDOWN);
            let line = if safe {
                format!("{name}: KQSwampTile touch: safe tile (fiensafe.cs): no gas (tile-puzzle.md rule 40)")
            } else if !armed {
                format!("{name}: KQSwampTile touch: unsafe tile, PowerOn/SwitchOn off: no gas (tile-puzzle.md rule 40)")
            } else if !ready {
                format!("{name}: KQSwampTile touch: {:.3} s since last touch (<= {:.1} s), cooldown reset: no gas (tile-puzzle.md rule 40)", now - prev.unwrap_or(now), crate::swamp_tile::TOUCH_COOLDOWN)
            } else {
                let gas_note = if let Some(p) = self.world.place_of(name) {
                    let spawned = self.world.spawn_swamp_gas(tile.height_num, p.position, &format!("KQSwampTile {name} touch"));
                    format!("spawns {spawned} at z+{:.0}", crate::swamp_tile::gas_z_offset(tile.height_num))
                } else {
                    "no placement: no gas".to_string()
                };
                let dmg_note = if self.world.god_mode {
                    "damage skipped (god mode on)"
                } else if self.world.connor_dying {
                    "damage skipped (Connor dying)"
                } else if self.world.connor_roping {
                    "damage skipped (Connor roping)"
                } else {
                    if let Some(mut c) = self.world.connor_stats {
                        let delta = crate::swamp_tile::touch_health_delta(c.level, tile.dam_factor);
                        let before = c.stats.0[0];
                        c.stats.0[0] = (c.stats.0[0] + delta).min(10 * c.level);
                        let after = c.stats.0[0];
                        self.world.connor_stats = Some(c);
                        self.world.connor_stats_events += 1;
                        self.world.fight_note("Connor", format!("KQSwampTile {name} (damFactor {}): health {before} -> {after} ({delta}, direct; tile-puzzle.md rule 40)", tile.dam_factor));
                    }
                    self.world.hit_connor_full(name, 1, crate::fight::HitKind::Fire, false, false);
                    "direct health drop + 1 Fire hit"
                };
                format!("{name}: unsafe armed KQSwampTile touch: {gas_note}; {dmg_note} (tile-puzzle.md rule 40)")
            };
            self.world.note(format!("game time {now:.3} s: {line}"));
            if !self.world.con_collision.contains(&key) {
                return Some(line);
            }
        }
        if !self.world.con_collision.contains(&key) {
            return None;
        }
        let n = direction_number(normal);
        let now = self.world.now();
        let times = self.world.con_touch_times.entry(key).or_insert([0.0; 6]);
        let last = std::mem::replace(&mut times[n - 1], now);
        let line = if mask & CONNOR_TYPE == 0 {
            format!("{name}: Connor touch, direction {n}: its mask {mask:#x} has no 4, not told (rule 7)")
        } else if now - last <= CON_TOUCH_REPEAT {
            format!("{name}: Connor touch, direction {n}: {:.3} s after the last in that direction, not more than {CON_TOUCH_REPEAT}: no call (rule 10)", now - last)
        } else if self.call_named(name, &["ConnorCollision", &n.to_string()]) {
            format!("{name}: Connor touch, direction {n} (surface ({:.2}, {:.2}, {:.2})): ConnorCollision {n} (rules 7-10)", normal[0], normal[1], normal[2])
        } else {
            format!("{name}: Connor touch, direction {n}: no script; nothing (rule 7)")
        };
        self.world.note(format!("game time {now:.3} s: {line}"));
        Some(line)
    }

    /// `KQAttackEvent <attacker> <kind> <damage> <flag>` (batch 2 D-11):
    /// on Connor the shared hurt rule (`connor-collision.md` rules 16-17,
    /// `fighting.md` rules 16-18); on an ordinary object its hit
    /// (`sound.md` rule 41, `doors.md` rules 19-20; its ouch sound is not
    /// played yet, no data sends one to an object). Kind 0 normal, 1
    /// projectile, 2 fire, 3 ice; the flag is not used. On a character:
    /// (U-5, `fighting.md` rule 29a) the ordinary hit.
    fn attack_event(&mut self, e: &Pending, from: &str) {
        let word = |k: usize| e.data.get(k).map(String::as_str).unwrap_or("");
        let attacker = word(0).to_string();
        let damage = number_value(word(2)) as i64;
        let kind = match number_value(word(1)) as i64 {
            1 => crate::fight::HitKind::Projectile,
            2 => crate::fight::HitKind::Fire,
            3 => crate::fight::HitKind::Ice,
            _ => crate::fight::HitKind::Normal,
        };
        let at = format!("KQAttackEvent {} to {}{from}", e.data.join(" "), e.target);
        if e.target.eq_ignore_ascii_case(CONNOR) {
            self.world.fight_note("Connor", format!("{at}: kind {} damage {damage} (connor-collision.md rules 16-17)", kind.name()));
            self.world.hit_connor(&attacker, damage, kind);
        } else if let Some(j) = self.world.anims.iter().position(|a| !a.gone && a.character.is_some() && a.player.name.eq_ignore_ascii_case(&e.target)) {
            // fighting.md rule 29a (Q190, U-5): the ordinary hit; damage 0
            // with a script runs `ProjImmune`; any kind but 1-3 counts as
            // Normal (rule 32a "Do not reproduce").
            if damage == 0 && self.call_named(&e.target, &["ProjImmune"]) {
                self.world.fight_note(&e.target, format!("{at}: damage 0: its script gets ProjImmune (fighting.md rule 29a)"));
            } else {
                self.world.fight_note(&e.target, format!("{at}: kind {} damage {damage}: the ordinary hit (fighting.md rule 29a)", kind.name()));
                self.world.hit_character(j, &attacker, damage, kind);
            }
        } else {
            let line = self.world.object_takes(&e.target, damage, kind);
            self.world.note(format!("{at}: kind {} damage {damage}: {line} (sound.md rule 41; its ouch sound: not built)", kind.name()));
        }
    }

    /// T-4a (`fighting.md` 7a): a `StateChange` to a tower skeleton: the
    /// greeting the first time Connor goes on a rope (4096), the ranged
    /// line when a weapon swap (32) ends with a ranged weapon ready.
    /// `false`: not a tower skeleton's.
    fn tower_hears(&mut self, e: &Pending, from: &str) -> bool {
        use crate::tower_skeleton as ts;
        let Some(j) = self.world.character_index(&e.target) else { return false };
        let name = self.world.anims[j].player.name.clone();
        let ranged = self.world.weapon_mode == crate::weapons::WeaponMode::Ranged;
        let camera = self.world.camera_at;
        let (p, r) = (self.world.anims[j].player.base.position, self.world.anims[j].player.base.rotation);
        let Some(t) = self.world.anims[j].character.as_deref_mut().and_then(|c| c.tower.as_mut()) else { return false };
        let word = |k: usize| e.data.get(k).map(String::as_str).unwrap_or("");
        let at = format!("StateChange {} to {name}{from}", e.data.join(" "));
        let mut lines = Vec::new();
        let what = if !word(0).eq_ignore_ascii_case(CONNOR) {
            "not Connor's: nothing".to_string()
        } else if word(2) == ts::CONNOR_ROPE_STATE && !t.greeted && t.fall.is_none() {
            t.greeted = true;
            t.greeting = true;
            t.camera_back = camera;
            let (n, v, c) = ts::GREETING;
            // Q195 c: third person, controls off, it plays `Stop`, the
            // camera cut to it + (0, -500, 1,200) in its own axes.
            let (behind, _) = ts::own_axes(&r);
            let cam = [p[0] + ts::GREET_CAMERA[1] * behind[0], p[1] + ts::GREET_CAMERA[1] * behind[1], p[2] + ts::GREET_CAMERA[2]];
            let (tilt, heading) = ts::look_angles(cam, p);
            lines.push("setThirdPerson".to_string());
            lines.push("handsOff 1".to_string());
            lines.push(format!("sendEvent 0 {name} KQAnimPlayEvent Stop"));
            lines.push(format!("move KQCamera 0 {:.0} {:.0} {:.0} {tilt:.4} 0 {heading:.4}", cam[0], cam[1], cam[2]));
            lines.push(format!("KQMonster::speak {name} Connor 2000 {n} {v} {c} 1 1"));
            format!("Connor goes on a rope the first time: the greeting (third person, controls off, 'Stop', the camera cut to ({:.0}, {:.0}, {:.0}) looking at it; the camera's place remembered: {})", cam[0], cam[1], cam[2], camera.map_or("unknown".to_string(), |c| format!("({:.0}, {:.0}, {:.0})", c[0], c[1], c[2])))
        } else if word(1) == ts::CONNOR_SWAP_STATE && ranged && t.fall.is_none() {
            let (n, v, c) = ts::RANGED_LINE;
            lines.push(format!("KQMonster::speak {name} Connor 2000 {n} {v} {c} 1 1"));
            "Connor readies a ranged weapon: its line".to_string()
        } else {
            "nothing (fighting.md 7a)".to_string()
        };
        self.world.fight_note(&name, format!("{at}: {what}"));
        for line in lines {
            let words: Vec<String> = line.split_whitespace().map(str::to_string).collect();
            self.world.note(format!("{at}: {line}"));
            if ScriptHost::world_command(&mut self.world, &words, &at).is_none() {
                self.world.note(format!("{at}: {line}: not a command this world knows; skipped"));
            }
        }
        true
    }

    /// U-9c (`ranged-weapons.md` 8a): a world click with the rock in hand.
    /// `picked`: what the click line met first; `point`: where. An object
    /// that accepts the rock and is nearer than the rock's `maxDistance`
    /// (to the nearest point of its box) is aimed at (its position) and
    /// gets "Connor used this item on you" at once (its script asks for
    /// `ThrowRock`); otherwise he throws at the point. Either way the rock
    /// leaves the pointer. Returns the log line.
    pub fn rock_click(&mut self, picked: Option<&str>, point: [f32; 3], feet: [f32; 3]) -> String {
        let Some(rock) = self.world.hand.take() else { return "no rock in hand: nothing".to_string() };
        let kind = self.world.items.get(&rock).map(|o| o.kind.clone()).unwrap_or_default();
        let kind_name = self.world.items.kind(&kind).map_or(kind.clone(), |t| t.name.clone());
        let file = self.world.items.kind(&kind).and_then(|t| t.extra.clone()).unwrap_or_default();
        let max = self.world.projectiles.get(&file.to_ascii_lowercase()).map_or(2500.0, |k| k.max_distance);
        let head = format!("rock click with {rock} ({kind_name})");
        if let Some(name) = picked {
            let types = self.world.items.types.clone();
            let accepts = self.world.accepts_of(name).takes(&kind_name, &types);
            let reach = self.world.box_distance(name, feet);
            if accepts {
                match reach {
                    Some(d) if d < max => {
                        let aim = self.world.place_of(name).map_or(point, |p| p.position);
                        self.world.rock_aim = Some(aim);
                        let line = format!("{head}: {name} accepts it, {d:.0} away (under {max}): aimed at its position ({:.0}, {:.0}, {:.0}); ConnorAction {rock} {kind_name} to it (ranged-weapons.md 8a)", aim[0], aim[1], aim[2]);
                        self.world.fight_note("Connor", line.clone());
                        let ran = self.call_named(name, &["ConnorAction", &rock, &kind_name]);
                        if self.world.swamp_tiles.contains_key(&name.to_ascii_lowercase()) {
                            let aim = self.world.rock_aim.take().unwrap_or(aim);
                            self.world.requests.push(Request::ClickTurn { name: name.to_string(), target: [aim[0], aim[1]], at: head.clone() });
                            self.world.requests.push(Request::ConnorThrowRock { aim: Some(aim), at: head.clone() });
                            self.world.fight_note("Connor", format!("{head}: KQSwampTile {name} -> ThrowRock at tile position ({:.0}, {:.0}, {:.0}) (tile-puzzle.md rule 37)", aim[0], aim[1], aim[2]));
                        } else if !ran {
                            self.world.rock_aim = None;
                            self.world.fight_note("Connor", format!("{head}: {name} has no script: nothing more"));
                        }
                        return line;
                    }
                    d => self.world.fight_note("Connor", format!("{head}: {name} accepts it but is {} away (not under {max}): thrown at the point, no remark (8a step 3)", d.map_or("an unknown distance".to_string(), |d| format!("{d:.0}")))),
                }
            }
        }
        let line = format!("{head}: thrown at the clicked point ({:.0}, {:.0}, {:.0}){} (ranged-weapons.md 8a step 3)", point[0], point[1], point[2], picked.map_or(String::new(), |n| format!(" (the line met {n})")));
        self.world.fight_note("Connor", line.clone());
        self.world.requests.push(Request::ConnorThrowRock { aim: Some(point), at: head });
        line
    }

    /// U-9b (`ranged-weapons.md` 8d, `traps.md` 8a–8b): after the bolts'
    /// step, each thrown rock's move is shown to the traps (type 1: the
    /// plates' traps get `On`); each landing runs `rockHit.cs` (`dropItem
    /// Connor INVITEM_Rock` at the landing point, entering any plate as `Cue
    /// 301` before `Prrock.kq` is deleted and leaves with `Cue 302` or `Off`).
    pub fn rocks_after_flight(&mut self) {
        use crate::collide::BallStack;
        let point = BallStack { radius: 0.0, heights: vec![0.0] };
        for (name, from, to) in std::mem::take(&mut self.world.rock_moves) {
            let v = Visitor { name: &name, collision_type: kq8_data::characters::PROJECTILE_TYPE, from, position: to, min: [0.0; 3], max: [0.0; 3], balls: &point };
            for call in self.traps_check(&v, false) {
                self.world.fight_note("Connor", format!("{name}: {call} (traps.md 8a)"));
            }
        }
        for (name, p, script) in std::mem::take(&mut self.world.rock_landings) {
            let at = format!("{name} Die ({})", script.as_deref().unwrap_or("no script"));
            if script.as_deref().is_some_and(|s| s.eq_ignore_ascii_case("rockHit.cs")) {
                // Ours: its two lines run here, with the landing point as
                // `$KQObject::loc` (the rock is no object our getLoc finds).
                self.world.fight_note("Connor", format!("{at}: KQMonster::dropItem Connor {} at the landing point (ranged-weapons.md 8f; rockHit.cs's lines, ours)", crate::fight::ROCK_ITEM));
                let line = format!("KQMonster::dropItem Connor {} {:.0} {:.0} {:.0}", crate::fight::ROCK_ITEM, p[0], p[1], p[2]);
                self.run_lines(&[line], &at);
            } else {
                self.world.fight_note("Connor", format!("{at}: not rockHit.cs: nothing run (ours)"));
            }
            for call in self.world.trap_visitor_deleted(&name, "rock projectile deleted at Die") {
                self.world.fight_note("Connor", format!("{name}: {call} (traps.md 8a, ranged-weapons.md 8d)"));
            }
            self.flush_calls();
        }
    }

    /// `traps.md` rule 4: checks moving characters against `KQTrap` boxes
    /// after `characters_gravity`.
    pub fn characters_after_gravity(&mut self) {
        for (name, collision_type, from, to, min, max) in std::mem::take(&mut self.world.character_trap_moves) {
            let balls = crate::collide::BallStack::from_box(min, max);
            let v = Visitor { name: &name, collision_type, from, position: to, min, max, balls: &balls };
            for call in self.traps_check(&v, false) {
                self.world.character_note(&name, format!("trap: {call} (traps.md rule 4)"));
            }
        }
    }

    /// U-7 (`water.md` "Liquid damage", Q191): after Connor's move, the
    /// damage of the square under him (or `on_fire` from `KQObject::lightOnFire`,
    /// which counts as poison + fire `0x240` everywhere per `water.md` rule 4).
    /// Applies even when standing still (user check in original; `Q216`); deep
    /// (or `ontop` or `on_fire`); the timer from the world's variables; an
    /// ordinary hit with no ouch, `poison<n>.aud` at most every 2.5 s instead.
    pub fn connor_liquid(&mut self, s: crate::water::LiquidSample) {
        use crate::water as w;
        if self.world.connor_dying {
            return;
        }
        let on_fire = self.world.on_fire.contains("connor");
        const ON_FIRE_FLAGS: u32 = kq8_data::envinfo::POISON | kq8_data::envinfo::FIRE;
        let flags = (s.flags | if on_fire { ON_FIRE_FLAGS } else { 0 }) & !u32::from(self.world.connor_immunities);
        let Some(timer) = w::timer_name(flags) else { return };
        let ontop = flags & kq8_data::envinfo::ONTOP != 0 && s.surface >= s.feet - w::ONTOP_BELOW;
        if !on_fire && !ontop && !w::deep(flags, s.surface, s.feet) {
            return;
        }
        let Some(level) = self.world.connor_stats.map(|c| c.level) else { return };
        let value = self.scripts.vars.get(timer).map(number_value);
        let now = self.world.now();
        let k = w::place_in_second(now);
        let d = w::damage(value, level, k);
        if d == 0 {
            return;
        }
        let kind = match w::kind_number(flags) {
            2 => crate::fight::HitKind::Fire,
            3 => crate::fight::HitKind::Ice,
            _ => crate::fight::HitKind::Normal,
        };
        let sinking = if ontop { "; an `ontop` square: his keep-on-ground and gravity would go off and he would sink 15 (not built)" } else { "" };
        self.world.fight_note(
            "Connor",
            format!(
                "liquid damage (water.md \"Liquid damage\"): flags {flags:#x}, surface {:.0} above his feet; {timer} = {}; level {level}, k {k}: damage {d}, kind {}{sinking}",
                s.surface - s.feet,
                value.map_or("not set".to_string(), |v| v.to_string()),
                kind.name()
            ),
        );
        if now + 1e-6 >= self.world.poison_sound_at + w::POISON_SOUND_EVERY {
            self.world.poison_sound_at = now;
            let n = 1 + (self.world.fight_rng.fraction() * 3.0).floor().min(2.0) as u32;
            let line = format!("KQSound::play poison{n}.aud");
            self.world.note(format!("liquid damage: {line} (water.md rule 7; which of the three: ours, a roll)"));
            self.run_lines(&[line], "liquid damage");
        }
        self.world.hit_connor_full("the ground", d, kind, false, true);
    }

    /// T-4a, U-2 (Q195 c): the greeting's line has ended: the camera
    /// flies back to where it was (no time: distance / 5,000 a second),
    /// looking at it; the music 0.2 s later. The controls stay off until
    /// the flight's end sends Cue 201.
    fn tower_greeting_step(&mut self) {
        use crate::tower_skeleton as ts;
        let now = self.world.now();
        let mut runs: Vec<(String, Vec<String>, String)> = Vec::new();
        for j in 0..self.world.anims.len() {
            let name = self.world.anims[j].player.name.clone();
            let talking = self.world.talk.is_talking(&name);
            let a = &mut self.world.anims[j];
            let p = a.player.base.position;
            let Some(t) = a.character.as_deref_mut().and_then(|c| c.tower.as_mut()) else { continue };
            if t.greeting && !talking {
                t.greeting = false;
                t.music_due = Some(now + ts::MUSIC_AFTER);
                let mut lines = Vec::new();
                let what = match t.camera_back {
                    Some(c) => {
                        lines.push(format!("KQCamera::addCamLoc {:.0} {:.0} {:.0} 1", c[0], c[1], c[2]));
                        lines.push(format!("KQCamera::flyToCamLoc {:.0} {:.0} {:.0}", p[0], p[1], p[2]));
                        format!("its line ended: the camera flies back to ({:.0}, {:.0}, {:.0}), looking at it; the music {} in {} s", c[0], c[1], c[2], ts::MUSIC, ts::MUSIC_AFTER)
                    }
                    None => {
                        // Ours: with no flight there is no Cue 201, so the
                        // controls come back here.
                        lines.push("handsOff 0".to_string());
                        format!("its line ended: the camera's place was not known: no flight back (so no Cue 201), controls on (ours); the music {} in {} s", ts::MUSIC, ts::MUSIC_AFTER)
                    }
                };
                runs.push((name, lines, what));
            } else if t.music_due.is_some_and(|d| now + 1e-6 >= d) {
                t.music_due = None;
                runs.push((name, vec![format!("KQMusic::push {}", ts::MUSIC)], format!("the music {}", ts::MUSIC)));
            }
        }
        for (name, lines, what) in runs {
            let at = format!("{name}'s greeting (fighting.md 7a)");
            self.world.fight_note(&name, format!("{at}: {what}"));
            self.run_lines(&lines, &at);
        }
    }

    /// U-2 (`fighting.md` 7a, Q195 a, d): Cue 201 to the tower skeleton.
    /// Before its greeting: nothing. After: the camera follows Connor,
    /// the controls and first person come back, its alarm radius becomes
    /// `realAlarm`; with Connor invisible it says 2000/16/0/98.
    fn tower_cue201(&mut self, j: usize, from: &str) {
        let invisible = self.world.connor_invisible();
        let a = &mut self.world.anims[j];
        let name = a.player.name.clone();
        let Some(c) = a.character.as_deref_mut() else { return };
        let Some(t) = c.tower.as_ref() else { return };
        let at = format!("KQCueEvent 201 to {name}{from}");
        if !t.greeted || t.greeting {
            let why = if t.greeting { "its greeting is still under way" } else { "before its greeting" };
            self.world.fight_note(&name, format!("{at}: {why}: nothing (fighting.md 7a)"));
            return;
        }
        let real = t.real_alarm;
        let old = c.ai.as_mut().map(|ai| std::mem::replace(&mut ai.settings.alarm_radius, real));
        let mut lines = vec!["KQCamera::follow Connor".to_string(), "handsOff 0".to_string(), "setThirdPerson".to_string()];
        if invisible {
            let (n, v, k) = crate::tower_skeleton::INVISIBLE_LINE;
            lines.push(format!("KQMonster::speak {name} Connor 2000 {n} {v} {k} 1 1"));
        }
        self.world.fight_note(&name, format!("{at}: after its greeting: the camera follows Connor, controls on, first person allowed; alarm radius {} -> {real} (realAlarm){} (fighting.md 7a)", old.map_or("unknown".to_string(), |o| o.to_string()), if invisible { "; Connor is invisible: its line 16/0/98" } else { "" }));
        self.run_lines(&lines, &at);
    }

    /// Drains `world.calls_out` (trap `On`/`Off`/`Cue`, `loadKQ` `Init`, etc.) when called outside `scripts.call`.
    fn flush_calls(&mut self) {
        for _ in 0..64 {
            let calls = ScriptHost::take_calls(&mut self.world);
            if calls.is_empty() {
                break;
            }
            for (script, args) in calls {
                self.world.note(format!("immediate call: {script} {}", args.join(" ")));
                self.scripts.call(&script, &args, &mut self.world);
            }
        }
    }

    /// Runs `lines` as script commands, each logged with `at`.
    fn run_lines(&mut self, lines: &[String], at: &str) {
        for line in lines {
            let words: Vec<String> = line.split_whitespace().map(str::to_string).collect();
            self.world.note(format!("{at}: {line}"));
            if ScriptHost::world_command(&mut self.world, &words, at).is_none() {
                self.world.note(format!("{at}: {line}: not a command this world knows; skipped"));
            }
            self.flush_calls();
        }
    }

    /// T-3: the lines the world queued for a tower skeleton's fall, as
    /// script commands.
    fn run_tower_lines(&mut self) {
        for (line, at) in std::mem::take(&mut self.world.tower_lines) {
            let words: Vec<String> = line.split_whitespace().map(str::to_string).collect();
            self.world.note(format!("{at}: {line}"));
            if ScriptHost::world_command(&mut self.world, &words, &at).is_none() {
                self.world.note(format!("{at}: {line}: not a command this world knows; skipped"));
            }
        }
    }

    /// T-3 (`fighting.md` 7a "Dying", steps 2-5): a stage of the tower
    /// skeleton's fall ended; the next starts. Camera spots are in its own
    /// axes ("behind" its +Y, "side" its +X: our reading).
    fn tower_fall_next(&mut self, i: usize, now: f64) {
        use crate::tower_skeleton as ts;
        let a = &mut self.world.anims[i];
        let name = a.player.name.clone();
        let (p, r) = (a.player.base.position, a.player.base.rotation);
        let Some(c) = a.character.as_deref_mut() else { return };
        let Some(t) = c.tower.as_mut() else { return };
        let (behind, side) = ts::own_axes(&r);
        let at = |k: f32, v: [f32; 3]| -> [f32; 3] { [p[0] + k * v[0], p[1] + k * v[1], p[2] + k * v[2]] };
        let mut lines: Vec<String> = Vec::new();
        let mut moved = None;
        let (next, note) = match t.fall {
            Some(ts::FallStage::Teeter) => {
                // Step 2: the shot from below, Cue 50 2.18 s later, `die`.
                let mut cam = at(ts::SHOT1_BEHIND, behind);
                cam[2] -= ts::SHOT1_BELOW;
                let look = [cam[0] + ts::SHOT1_LOOK_SHARE * (p[0] - cam[0]), cam[1] + ts::SHOT1_LOOK_SHARE * (p[1] - cam[1]), cam[2] + ts::SHOT1_LOOK_SHARE * (p[2] - cam[2])];
                let (tilt, heading) = ts::look_angles(cam, look);
                lines.push(format!("move KQCamera 0 {:.0} {:.0} {:.0} {tilt:.4} 0 {heading:.4}", cam[0], cam[1], cam[2]));
                lines.push(format!("sendEvent {} {name} KQCueEvent {} 0", ts::CUE50_AFTER_TEETER, ts::CUE_FALL));
                (ts::FallStage::Die, format!("'teeter' ended: camera from below at ({:.0}, {:.0}, {:.0}); Cue 50 in {} s; 'die'", cam[0], cam[1], cam[2], ts::CUE50_AFTER_TEETER))
            }
            Some(ts::FallStage::Die) => {
                // Step 3 (Q196): the shot from its side; moved 600 behind,
                // 3,000 above the camera spot; `fallend` up there.
                let mut g = at(ts::GROUND_BEHIND, behind);
                g[2] = t.fall_ground;
                let cam = [g[0] + ts::SHOT2_SIDE * side[0], g[1] + ts::SHOT2_SIDE * side[1], g[2] + ts::SHOT2_UP];
                let (tilt, heading) = ts::look_angles(cam, g);
                lines.push(format!("move KQCamera 0 {:.0} {:.0} {:.0} {tilt:.4} 0 {heading:.4}", cam[0], cam[1], cam[2]));
                let mut to = at(ts::FALLEND_BACK, behind);
                to[2] = cam[2] + ts::FALLEND_ABOVE_CAMERA;
                moved = Some(to);
                (ts::FallStage::Fallend, format!("'die' ended: camera at ({:.0}, {:.0}, {:.0}) looking at the ground point ({:.0}, {:.0}, {:.0}); moved to ({:.0}, {:.0}, {:.0}), {:.0} above that ground; 'fallend'", cam[0], cam[1], cam[2], g[0], g[1], g[2], to[0], to[1], to[2], to[2] - g[2]))
            }
            Some(ts::FallStage::Fallend) => {
                // Step 4: on the ground 1,400 behind (and 5,000 down);
                // it drops what it carries; `die2` there.
                let mut to = at(ts::LAND_BACK, behind);
                to[2] = t.fall_ground;
                moved = Some(to);
                (ts::FallStage::Die2, format!("'fallend' ended: on the ground at ({:.0}, {:.0}, {:.0}), {:.0} down; drops what it carries; 'die2'", to[0], to[1], to[2], p[2] - to[2]))
            }
            Some(ts::FallStage::Die2) => {
                // Step 5: hidden (not drawn, not solid); Cue 50 3 s later.
                c.unborn = true;
                lines.push(format!("sendEvent {} {name} KQCueEvent {} 0", ts::CUE50_AFTER_LAST, ts::CUE_FALL));
                (ts::FallStage::Waiting, format!("'die2' ended: hidden (not drawn, not solid); Cue 50 in {} s", ts::CUE50_AFTER_LAST))
            }
            _ => return,
        };
        t.fall = Some(next);
        if let Some(to) = moved {
            a.player.base.position = to;
            if let Some(m) = c.mover.as_mut() {
                m.position = to;
            }
        }
        if let Some(f) = c.fight.as_mut() {
            f.dying = Some(next.movement().map(str::to_string));
        }
        let started = next.movement().map(|mv| (mv, a.player.start(mv).unknown));
        let at_line = format!("{name} falls (fighting.md 7a)");
        self.world.fight_note(&name, format!("{note}{}", started.filter(|(_, u)| *u).map_or(String::new(), |(mv, _)| format!(" ('{mv}' not in its list: movement 0)"))));
        if next == ts::FallStage::Die2 {
            let before = self.world.items.objects.len();
            self.world.drop_items(i);
            if self.world.items.objects.len() > before {
                if let Some(t) = self.world.anims[i].character.as_deref_mut().and_then(|c| c.tower.as_mut()) {
                    t.dropped = self.world.items.objects.last().map(|o| o.name.clone());
                }
            }
        }
        for line in lines {
            let words: Vec<String> = line.split_whitespace().map(str::to_string).collect();
            self.world.note(format!("{at_line}: {line}"));
            if ScriptHost::world_command(&mut self.world, &words, &at_line).is_none() {
                self.world.note(format!("{at_line}: {line}: not a command this world knows; skipped"));
            }
        }
        let _ = now;
    }

    /// T-3: Cue 50 during the fall: the first says the scream's second
    /// part; the second brings the camera back to Connor with the controls
    /// on, gives the dropped item `chainmal.cs` and finishes the death
    /// (rule 32).
    fn tower_cue50(&mut self, j: usize, from: &str) {
        let now = self.world.now();
        let a = &mut self.world.anims[j];
        let name = a.player.name.clone();
        let Some(t) = a.character.as_deref_mut().and_then(|c| c.tower.as_mut()) else { return };
        t.cue50s += 1;
        let (first, dropped) = (t.cue50s == 1, t.dropped.clone());
        let at = format!("KQCueEvent 50 to {name}{from}");
        let lines: Vec<String> = if first {
            vec![format!("KQMonster::speak {name} {name} 2000 16 12 22 2 2")]
        } else {
            // Q195 b, Q197: a cut to Connor + (0, -5,000, 1,000) in his own axes,
            // looking at him; then the camera follows him; controls on, first
            // person allowed, and `KQMusic::pop mtower.aud` queued 0.2 s later.
            let (h, c) = (self.world.connor_heading, self.world.connor_at.unwrap_or([0.0; 3]));
            let (o, up) = (crate::tower_skeleton::BACK_TO_CONNOR[1], crate::tower_skeleton::BACK_TO_CONNOR[2]);
            let cam = [c[0] - o * h.sin(), c[1] + o * h.cos(), c[2] + up];
            let (tilt, heading) = crate::tower_skeleton::look_angles(cam, c);
            vec![
                format!("move KQCamera 0 {:.0} {:.0} {:.0} {tilt:.4} 0 {heading:.4}", cam[0], cam[1], cam[2]),
                "KQCamera::follow Connor".to_string(),
                "handsOff 0".to_string(),
                "setThirdPerson".to_string(),
                format!("KQMusic::pop {}", crate::tower_skeleton::MUSIC),
            ]
        };
        self.world.fight_note(&name, format!("{at}: {}", if first { "the scream's second part (fighting.md 7a step 2)" } else { "the camera cut to Connor + (0, -5,000, 1,000) in his axes, then follows him; controls on, first person allowed; KQMusic::pop mtower.aud queued 0.2 s later; its death finishes (7a step 5, rule 32, Q197)" }));
        for line in lines {
            let words: Vec<String> = line.split_whitespace().map(str::to_string).collect();
            self.world.note(format!("{at}: {line}"));
            if ScriptHost::world_command(&mut self.world, &words, &at).is_none() {
                self.world.note(format!("{at}: {line}: not a command this world knows; skipped"));
            }
        }
        if !first {
            if let Some(d) = dropped {
                if let Some(o) = self.world.items.objects.iter_mut().find(|o| o.name.eq_ignore_ascii_case(&d)) {
                    o.script = Some(crate::tower_skeleton::DROP_SCRIPT.to_string());
                    self.world.fight_note(&name, format!("its dropped {d} gets the script {} (7a)", crate::tower_skeleton::DROP_SCRIPT));
                }
            }
            if let Some(t) = self.world.anims[j].character.as_deref_mut().and_then(|c| c.tower.as_mut()) {
                t.fall = None;
            }
            self.world.death_ended(j, now);
        }
    }

    /// A `KQPaddleObject`'s push (`pushing.md` rules 11a–11g, Q173): no
    /// `Push` call; at once, in the rule's order, the steps the class
    /// takes, run as the matching script commands: controls and view,
    /// Connor put beside the paddle by his side of it, the camera, the
    /// collision types, his push movement, then `padpush.cs` /
    /// `padpush2.cs` with `$1` = the paddle.
    pub(crate) fn paddle_push(&mut self, name: &str) {
        let Some(paddle) = self.world.live_clickable(name).map(|i| self.world.clickables[i].placement) else { return };
        let at = format!("{name} ({PADDLE_CLASS} push, pushing.md rule 11)");
        let Some(connor) = self.world.connor_at else {
            self.world.note(format!("{at}: Connor's place not known; nothing"));
            return;
        };
        let p = paddle.position;
        let turn = kq8_data::objects::angles_of(paddle.rotation)[2];
        // Rule 11c, plainly ("Do not reproduce"): which side of the line
        // through the paddle along its facing (turn 0 looks along +y);
        // exactly on it is side A.
        let facing = [-turn.sin(), turn.cos()];
        let to = [connor[0] - p[0], connor[1] - p[1]];
        let side_a = facing[0] * to[1] - facing[1] * to[0] >= 0.0;
        // Rule 11d's table: fixed world offsets by side and pedestal pair.
        let west = p[0] < PADDLE_WEST_OF;
        let ((dx, dy), cam_dx, quarter) = match (side_a, west) {
            (true, true) => ((-600.0, -570.0), 2000.0, PADDLE_QUARTER),
            (true, false) => ((600.0, 570.0), -2000.0, PADDLE_QUARTER),
            (false, true) => ((570.0, -510.0), -2000.0, -PADDLE_QUARTER),
            (false, false) => ((-570.0, 510.0), 2000.0, -PADDLE_QUARTER),
        };
        let place = [p[0] + dx, p[1] + dy, p[2]];
        // Rule 11g: the movement by side and `Used`.
        let used = self.scripts.vars.get("DeadCity::Paddle::Used").map_or(0.0, number_value);
        let last = used == 3.0;
        let (movement, script) = match (side_a, last) {
            (true, false) => ("pushccw", "padpush.cs"),
            (true, true) => ("pushoff", "padpush.cs"),
            (false, false) => ("pushcw", "padpush2.cs"),
            (false, true) => ("pushoff2", "padpush2.cs"),
        };
        self.world.note(format!(
            "{at}: Connor at ({:.0}, {:.0}), the paddle at ({:.0}, {:.0}, {:.0}) turned {turn:.3}: side {} (11c), {} pedestal; DeadCity::Paddle::Used {used}: {movement}, then {script} (11g)",
            connor[0],
            connor[1],
            p[0],
            p[1],
            p[2],
            if side_a { "A" } else { "B" },
            if west { "west" } else { "east" }
        ));
        // Rule 11f: the paddle's type to 0x21, every live pedestal's to 0
        // (as `collisionType` takes bits away).
        let mut types = Vec::new();
        if let Some(t) = self.world.collision_type_of(name).filter(|t| t & !PADDLE_TYPE_AFTER != 0) {
            types.push(format!("KQObject::collisionType {name} -{}", t & !PADDLE_TYPE_AFTER));
        }
        for pedestal in PADDLE_PEDESTALS {
            if let Some(t) = self.world.collision_type_of(pedestal).filter(|t| *t != 0) {
                types.push(format!("KQObject::collisionType {pedestal} -{t}"));
            }
        }
        let mut lines = vec![
            // Rule 11b.
            "handsOff 1".to_string(),
            "setThirdPerson".to_string(),
            "KQMonster::setState Connor Wait".to_string(),
            // Rule 11d.
            format!("move Connor 0 {} {} {} 0 0 {}", place[0], place[1], place[2], turn + quarter),
            // Rule 11e (ours: `follow Connor` sets both switches on; in
            // normal play they are on already).
            format!("KQCamera::addCamLoc {} {} {} 1", p[0] + cam_dx, p[1], p[2]),
            format!("KQCamera::cutToCamLoc {} {} {} 0", place[0], place[1], place[2]),
            "KQCamera::follow Connor".to_string(),
        ];
        lines.extend(types);
        // Rule 11g.
        lines.push(format!("KQMonster::setState Connor Special AnimList=padpush.anm,AnimListOn,{movement}"));
        for line in lines {
            let words: Vec<String> = line.split_whitespace().map(str::to_string).collect();
            if ScriptHost::world_command(&mut self.world, &words, &at).is_none() {
                self.world.note(format!("{at}: {line}: not a command this world knows; skipped"));
            }
        }
        self.run_script(script, &[name.to_string()]);
    }

    /// One of Connor's play-once movements ended (`plain` name, e.g.
    /// `push`): his `getEndLoop` listener gets `Cue 300 0 <movement>`
    /// (`clicking.md` rule 21, `anim-scripts.md` rule 16). He has no
    /// script, so no `EndLoop`.
    pub fn connor_movement_ended(&mut self, movement: &str) {
        self.world.report_end("Connor", movement, false);
        if movement.eq_ignore_ascii_case("out") && self.world.river_dip.is_some() {
            let now = self.world.now();
            if matches!(self.world.river_dip.as_ref().map(|d| &d.stage), Some(RiverStage::WaitingPart2 { .. })) {
                self.finish_river_part2(now);
            }
            if matches!(self.world.river_dip.as_ref().map(|d| &d.stage), Some(RiverStage::WaitingOut)) {
                let dip = self.world.river_dip.take().unwrap();
                let river = self.world.river_controls[dip.river].name.clone();
                let at = format!("RiverControl {river} 'out' ended");
                self.world.note(format!("{at}: RiverControl dip ends; handsOff 0 (objects.md rule 3, U-10)"));
                self.world.requests.push(Request::HandsOff { on: false, at: at.clone() });
                self.world.force_third_person_pop(dip.was_fp, &at);
            }
        }
    }

    /// A scripted turn or walk of Connor ended (`anim-scripts.md` rules
    /// 24–25): `KQCueEvent <c> <d>` to the object the script named.
    pub fn connor_auto_cue(&mut self, cue: &crate::connor_auto::Cue, why: &str) {
        let now = self.world.now();
        let at = format!("Connor's scripted movement ({why})");
        self.world.note(format!("{at}: KQCueEvent {} {} to {}", cue.c, cue.d, cue.who));
        self.world.queue.send(now, 0.0, &cue.who, "KQCueEvent", &[cue.c.clone(), cue.d.clone()], &at);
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
            self.world.known.remove(&name.to_ascii_lowercase());
            self.world.dormant.insert(file.to_ascii_lowercase(), (name, script));
        }
    }

    /// Connor's starting stats and level (`Connor.kq`).
    pub fn set_connor_stats(&mut self, c: ConnorStats) {
        self.world.connor_stats = Some(c);
    }

    /// An object's starting stats (its `stats=` line).
    pub fn set_stats(&mut self, name: &str, s: Stats) {
        self.world.stats.insert(name.to_ascii_lowercase(), s);
    }

    /// `KQStatsChangeRequestEvent` (`anim-scripts.md` rule 19,
    /// `clicking.md` rule 24): the five numbers are added. An object other
    /// than Connor whose health drops below 0 gets `Die`.
    fn stats_change(&mut self, e: &Pending, from: &str) {
        let (mut d, problems) = Stats::parse(&e.data);
        // Rule 19: the event's own fourth number is cut to at most 100
        // when read (negative values stay).
        d.0[3] = d.0[3].min(crate::stats::FOURTH_CAP);
        let head = format!("KQStatsChangeRequestEvent {} to {}{from}", e.data.join(" "), e.target);
        for p in problems {
            self.world.note(format!("{head}: {p}"));
        }
        if e.target.eq_ignore_ascii_case("Connor") {
            let Some(c) = self.world.connor_stats.as_mut() else {
                self.world.note(format!("{head}: Connor's stats unknown (no Connor.kq); nothing"));
                return;
            };
            let before = *c;
            // Rule 19: "below 0" is checked right after the adding,
            // before the cap and any level-up heal.
            let dies = {
                let mut t = c.stats;
                t.add(d);
                t.dead()
            };
            let level = c.change(d);
            let after = *c;
            self.world.connor_stats_events += 1;
            self.world.note(format!(
                "{head}: Connor {:?} level {} -> {:?} level {} (health / second / third / fourth / experience){}",
                before.stats.0,
                before.level,
                after.stats.0,
                after.level,
                level.map_or(String::new(), |l| format!("; {l}"))
            ));
            if dies {
                self.world.note(format!("{head}: Connor's health is below 0: he would die (his Die state, M5; not done)"));
            }
            return;
        }
        let key = e.target.to_ascii_lowercase();
        let known = self.world.stats.contains_key(&key);
        let s = self.world.stats.entry(key).or_default();
        let before = *s;
        s.add(d);
        let after = *s;
        let start = if known { "" } else { " (no stats= line: started from 0 0 0 0 0, Q86 d stand-in)" };
        self.world.note(format!("{head}: {:?} -> {:?}{start}", before.0, after.0));
        if after.dead() {
            self.world.note(format!("{head}: health below 0: its script gets Die {DIE_KIND} (rules 19-20)"));
            if !self.call_named(&e.target, &["Die", DIE_KIND]) {
                self.world.note(format!("{}: no script by that name; Die not called", e.target));
            }
        }
    }

    /// Adds the other animated objects (3i-4), in the viewer's order.
    pub fn add_anims(&mut self, anims: impl IntoIterator<Item = AnimObject>) {
        for a in anims {
            self.world.known.insert(a.player.name.to_ascii_lowercase());
            {
                let p = &a.player;
                self.world.start_states.insert(p.name.to_ascii_lowercase(), (p.movement_name().to_string(), p.base, None));
            }
            // fighting.md rule 2 (M5 5c-1): what it brings to the fight.
            let mut a = a;
            // fighting.md rule 34 (M5 5c-9): holding a LongWeapon, doMode 1.
            let ranged = a.character.as_deref_mut().is_some_and(|c| {
                let r = c.fight.as_ref().is_some_and(|f| f.ranged());
                if let (true, Some(ai)) = (r, c.ai.as_mut()) {
                    ai.settings.do_mode = 1;
                }
                r
            });
            // fighting.md rule 3 (M5 5c-10): the combat level on entry.
            let factor = self.world.combat_level;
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
                self.world.anims.push(a);
                self.world.fight_note(&name, line);
                continue;
            }
            self.world.anims.push(a);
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

    /// Runs object `i`'s script with `args` (`$1` is its name).
    fn call_object(&mut self, i: usize, args: &[&str]) -> bool {
        let o = &self.world.objects[i];
        let name = o.name().to_string();
        let mut all = vec![name.clone()];
        all.extend(args.iter().map(|a| a.to_string()));
        match o.script.clone() {
            Some(script) => {
                self.world.note(format!("script {script} {}", all.join(" ")));
                self.scripts.call(&script, &all, &mut self.world);
                true
            }
            None => {
                self.world.note(format!("object {name} has no script; {} not called", all.join(" ")));
                false
            }
        }
    }

    /// Runs chest `i`'s script with `args` (`$1` is the chest's name).
    fn call_chest(&mut self, i: usize, args: &[&str]) {
        let c = &self.world.chests[i];
        let name = c.chest.name.clone();
        let mut all = vec![name.clone()];
        all.extend(args.iter().map(|a| a.to_string()));
        match c.script.clone() {
            Some(script) => {
                self.world.note(format!("script {script} {}", all.join(" ")));
                self.scripts.call(&script, &all, &mut self.world);
            }
            None => self.world.note(format!("chest {name} has no script; {} not called", all.join(" "))),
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

    /// Runs trap `i`'s script with `args` (`$1` is the trap's name); its
    /// lines go to the trap log.
    fn call_trap(&mut self, i: usize, args: &[&str]) {
        let was = std::mem::replace(&mut self.world.in_trap, true);
        let t = &self.world.traps[i];
        let name = t.settings.name.clone();
        let mut all = vec![name.clone()];
        all.extend(args.iter().map(|a| a.to_string()));
        match t.settings.script.clone() {
            Some(script) => {
                self.world.note(format!("script {script} {}", all.join(" ")));
                self.scripts.call(&script, &all, &mut self.world);
            }
            None => self.world.note(format!("trap {name} has no script; {} not called", all.join(" "))),
        }
        self.world.in_trap = was;
    }

    /// After an object's move (Connor's, in this step): every trap checks
    /// it and runs its script for `On`, `Off` or `Cue` (traps.md rules
    /// 6-9). Returns the calls made, as `<trap> <args>`.
    pub fn connor_moved(&mut self, v: &Visitor) -> Vec<String> {
        let calls = self.traps_check(v, false);
        self.world.hazers_check(v.position, "moved");
        calls
    }

    /// After another moving object's step (a pushed box or boulder,
    /// `traps.md` rules 4-6): every trap checks it and runs its script for
    /// `On`, `Off` or `Cue`. Returns the calls made, as `<trap> <args>`.
    pub fn object_moved(&mut self, v: &Visitor) -> Vec<String> {
        self.traps_check(v, false)
    }

    /// After a script's `move Connor` (traps.md rule 5 "Placed by a
    /// script", Q102 b): every trap he is inside runs its stay test at the
    /// new spot, so the one he was taken out of gets `Off` (or `Cue 302`)
    /// now; no trap is entered (that waits for his next ordinary move).
    pub fn connor_placed(&mut self, v: &Visitor) -> Vec<String> {
        let calls = self.traps_check(v, true);
        self.world.hazers_check(v.position, "placed");
        calls
    }

    fn traps_check(&mut self, v: &Visitor, placed: bool) -> Vec<String> {
        let mut calls = Vec::new();
        for i in 0..self.world.traps.len() {
            let shrunk_before = self.world.traps[i].shrunk;
            let c = if placed { self.world.traps[i].stay_check(v) } else { self.world.traps[i].check(v) };
            if !c.notes.is_empty() {
                let name = self.world.traps[i].settings.name.clone();
                let was = std::mem::replace(&mut self.world.in_trap, true);
                for note in &c.notes {
                    self.world.note(format!("trap {name}: {note}"));
                }
                self.world.in_trap = was;
            }
            let Some(args) = c.call else { continue };
            let t = &self.world.traps[i];
            let (name, gone) = (t.settings.name.clone(), t.gone);
            let change = match (shrunk_before, t.shrunk) {
                (true, false) => "; grows to full",
                (false, true) => "; shrinks again",
                _ => "",
            };
            let line = format!(
                "trap {name}: {}{} at ({:.0}, {:.0}, {:.0}): touching {}, box centre inside {}, {} box ({:.0}, {:.0}, {:.0})..({:.0}, {:.0}, {:.0}){change}; inside now: [{}]",
                args.join(" "),
                if placed { " (stay test right after a script's move, rule 5)" } else { "" },
                v.position[0],
                v.position[1],
                v.position[2],
                c.touching,
                c.centre_inside,
                if shrunk_before { "inner (shrunk)" } else { "full" },
                c.min[0],
                c.min[1],
                c.min[2],
                c.max[0],
                c.max[1],
                c.max[2],
                t.inside.join(", ")
            );
            let was = std::mem::replace(&mut self.world.in_trap, true);
            self.world.note(line);
            if gone {
                self.world.note(format!("trap {name}: one-shot, deleted after its On (rule 11)"));
            }
            self.world.in_trap = was;
            calls.push(format!("{name} {}", args.join(" ")));
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            self.call_trap(i, &refs);
            // traps.md "Spirit traps" (D-9b): Connor coming in first while
            // a spirit is passing.
            let t = &self.world.traps[i];
            if let (Some(damage), Some("On")) = (t.settings.spirit_damage, args.first().map(String::as_str)) {
                if v.name.eq_ignore_ascii_case(CONNOR) {
                    if t.spirit_here {
                        self.world.spirit_drain(&name, damage, "Connor came in while a spirit is passing");
                    } else {
                        self.trap_note(format!("spirit trap {name}: Connor came in, no spirit passing: nothing"));
                    }
                }
            }
        }
        calls
    }

    fn trap_note(&mut self, line: String) {
        let was = std::mem::replace(&mut self.world.in_trap, true);
        self.world.note(line);
        self.world.in_trap = was;
    }

    /// Runs the script of the object called `name` (door, chest, scripted
    /// object, clickable, building or trap) with `args`. `false`: no such
    /// object with a script.
    pub fn call_named(&mut self, name: &str, args: &[&str]) -> bool {
        let w = &self.world;
        if let Some(i) = w.door_index(name).filter(|&i| w.doors[i].script.is_some()) {
            self.call_door(i, args);
        } else if let Some(i) = w.chest_index(name).filter(|&i| w.chests[i].script.is_some()) {
            self.call_chest(i, args);
        } else if let Some(i) = w.object_index(name).filter(|&i| w.objects[i].script.is_some()) {
            self.call_object(i, args);
        } else if let Some(i) = w.clickables.iter().position(|c| c.script.is_some() && c.name.eq_ignore_ascii_case(name)) {
            self.call_clickable(i, args);
        } else if let Some(i) = w.trap_index(name).filter(|&i| w.traps[i].settings.script.is_some()) {
            self.call_trap(i, args);
        } else if let Some((n, script)) = w.anim_index(name).and_then(|i| Some((w.anims[i].player.name.clone(), w.anims[i].script.clone()?))) {
            let mut all = vec![n];
            all.extend(args.iter().map(|a| a.to_string()));
            self.world.note(format!("script {script} {}", all.join(" ")));
            self.scripts.call(&script, &all, &mut self.world);
        } else if let Some(b) = w.buildings.iter().find(|b| b.name.eq_ignore_ascii_case(name)).and_then(|b| Some((b.name.clone(), b.script.clone()?))) {
            let mut all = vec![b.0];
            all.extend(args.iter().map(|a| a.to_string()));
            self.world.note(format!("script {} {}", b.1, all.join(" ")));
            self.scripts.call(&b.1, &all, &mut self.world);
        } else if let Some((n, script)) = w.monsters.iter().find(|m| m.name.eq_ignore_ascii_case(name)).and_then(|m| Some((m.name.clone(), m.script.clone()?))) {
            // A monster's script (M4 4a-2: only for TalkComplete; monsters
            // don't get Init yet, M5).
            let mut all = vec![n];
            all.extend(args.iter().map(|a| a.to_string()));
            self.world.note(format!("script {script} {}", all.join(" ")));
            self.scripts.call(&script, &all, &mut self.world);
        } else {
            return false;
        }
        true
    }

    /// Runs door `i`'s script with `args` (`$1` is the door's name).
    fn call_door(&mut self, i: usize, args: &[&str]) -> bool {
        let d = &self.world.doors[i];
        let name = d.door.name.clone();
        let mut all = vec![name.clone()];
        all.extend(args.iter().map(|a| a.to_string()));
        match d.script.clone() {
            Some(script) => {
                self.world.note(format!("script {script} {}", all.join(" ")));
                self.scripts.call(&script, &all, &mut self.world);
                true
            }
            None => {
                self.world.note(format!("{name} has no script; {} not called", all.join(" ")));
                false
            }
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

    /// Updates a `KQBoulder` when physically pushed (`pushing.md` rule 12c):
    /// updates its position, and when Connor is in `Push` and it moved by at
    /// least `1e-6`, queues a `KQMoveEvent` `0.1 s` later facing `yaw + π` and
    /// advances `pushston.kqs` by one update while staying frozen.
    pub fn boulder_pushed(&mut self, name: &str, new_pos: [f32; 3], connor_pos: [f32; 3], connor_in_push: bool) {
        let Some(i) = self.world.anim_index(name).filter(|&i| !self.world.anims[i].gone && self.world.anims[i].boulder.is_some()) else {
            return;
        };
        let canonical = self.world.anims[i].player.name.clone();
        self.world.anims[i].player.base.position = new_pos;
        if !connor_in_push {
            return;
        }
        let Some(prev) = self.world.anims[i].boulder.map(|b| b.prev_pos) else {
            return;
        };
        if (0..3).all(|k| (new_pos[k] - prev[k]).abs() < 1e-6) {
            return;
        }
        let yaw = crate::connor_auto::heading_towards(connor_pos, [prev[0], prev[1]]);
        let rot_z = yaw + std::f32::consts::PI;
        if let Some(b) = self.world.anims[i].boulder.as_mut() {
            b.prev_pos = new_pos;
            b.frozen = false;
        }
        let lower = canonical.to_ascii_lowercase();
        self.world.frozen.remove(&lower);
        let step = self.world.anims[i].player.advance(1.0 / crate::UPDATES_PER_SECOND as f32);
        self.world.frozen.insert(lower);
        if let Some(b) = self.world.anims[i].boulder.as_mut() {
            b.frozen = true;
        }
        let now = self.world.now();
        let data = [
            "1".to_string(),
            "0".to_string(),
            "0".to_string(),
            "0".to_string(),
            "0".to_string(),
            "0".to_string(),
            format!("{rot_z:.6}"),
        ];
        self.world.queue.send(now, 0.1, &canonical, "KQMoveEvent", &data, "KQBoulder push (pushing.md rule 12c)");
        let (phase, frame) = (self.world.anims[i].player.phase, self.world.anims[i].player.frame());
        self.world.note(format!(
            "KQBoulder {canonical}: pushed ({:.1}, {:.1}, {:.1}) -> ({:.1}, {:.1}, {:.1}); yaw+pi {rot_z:.4}, advanced phase {:.4} -> {phase:.4} (frame {frame}) (pushing.md rule 12c)",
            prev[0], prev[1], prev[2], new_pos[0], new_pos[1], new_pos[2], step.from
        ));
    }

    /// traps.md rule 15a (D-9a): the trap posts itself the lookup notice
    /// through the event queue (delay 0: after what is running now).
    fn post_lookup(&mut self, i: usize, why: &str) {
        let name = self.world.traps[i].settings.name.clone();
        let now = self.world.now();
        self.world.queue.send(now, 0.0, &name, TRAP_LOOKUP, &[], &format!("trap {name} entered the world ({why}; traps.md rule 15a)"));
    }

    /// The nearest clickable box the ray `origin + t × dir` meets (rule
    /// 10): doors where they stand now, and the other clickable objects.
    /// Only those boxes are tested (stand-in, Q45 b).
    pub fn pick(&self, origin: [f32; 3], dir: [f32; 3]) -> Option<(String, f32)> {
        self.world.box_hits(origin, dir, CLICKABLE).into_iter().map(|(name, t, _)| (name, t)).min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// An attack click's target (M5 5c fix 4, **stand-in**, Q139): the
    /// nearest character that fights (not dying) whose box (`BOUNDS.KQ`,
    /// as it stands) the line meets, whatever its collision type: the
    /// creatures' type 0x42 has no clickable bit (`characters.md` rule 8,
    /// `clicking.md` rule 1), yet `fighting.md` rule 39 says the clicked
    /// character becomes his target. Fix 5: also an object with a script
    /// and a box (the barrels, type 0x141), which a hit can kill
    /// (`doors.md` rules 19-20). Name and distance along the line.
    pub fn pick_attack(&self, origin: [f32; 3], dir: [f32; 3]) -> Option<(String, f32)> {
        let off = |n: &str| self.world.is_switched_off(n);
        let objects = self
            .world
            .clickables
            .iter()
            .filter(|c| c.script.is_some() && !c.gone && !off(&c.name))
            .filter_map(|c| Some((c.name.clone(), ray_box(origin, dir, &c.placement, c.min, c.max)?)));
        let animated = self.world.objects.iter().filter(|o| o.script.is_some() && !o.hidden && !o.gone && !off(o.name())).filter_map(|o| {
            let (min, max) = o.bounds?;
            Some((o.name().to_string(), ray_box(origin, dir, &o.player.placement(), min, max)?))
        });
        self.world
            .anims
            .iter()
            .filter(|a| !a.gone && !self.world.is_switched_off(&a.player.name))
            .filter_map(|a| {
                let c = a.character.as_deref()?;
                let f = c.fight.as_ref()?;
                if f.dying.is_some() {
                    return None;
                }
                let (min, max) = c.bounds?;
                Some((a.player.name.clone(), ray_box(origin, dir, &a.player.placement(), min, max)?))
            })
            .chain(objects)
            .chain(animated)
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// The middle of a clickable object's box in the world (for the
    /// viewer's `--aim` test option).
    pub fn target_point(&self, name: &str) -> Option<[f32; 3]> {
        let mid = |p: &Placement, (min, max): ([f32; 3], [f32; 3])| p.to_world(std::array::from_fn(|k| 0.5 * (min[k] + max[k])));
        let w = &self.world;
        if let Some(i) = w.door_index(name) {
            return w.doors[i].bounds.map(|b| mid(&w.doors[i].door.placement(), b));
        }
        // A character's box (M5 5c fix 4: `--aim` at a creature).
        if let Some(j) = w.character_index(name) {
            return w.anims[j].character.as_ref()?.bounds.map(|b| mid(&w.anims[j].player.placement(), b));
        }
        if let Some(i) = w.chest_index(name) {
            return w.chests[i].bounds.map(|b| mid(&w.chests[i].chest.placement(), b));
        }
        if let Some(i) = w.object_index(name) {
            return w.objects[i].bounds.map(|b| mid(&w.objects[i].player.placement(), b));
        }
        if let Some(o) = w.items.get(name) {
            return Some(mid(&o.placement()?, w.items.click_box(o)?));
        }
        if let Some(i) = w.river_control_index(name).filter(|&i| !w.river_controls[i].gone) {
            let r = &w.river_controls[i];
            return Some(mid(&r.placement, (r.min, r.max)));
        }
        w.live_clickable(name).map(|i| &w.clickables[i]).map(|c| mid(&c.placement, (c.min, c.max)))
    }

    /// The click line from `origin` (the camera's eye) along `dir` (length
    /// 1), `clicking.md` rules 1-8: the nearest clickable box
    /// ([`Active::pick`]) or clickable building ([`ClickWalls`]), whichever
    /// comes first. The ground and objects without bit 0x20 are not
    /// tested.
    pub fn pick_line(&self, origin: [f32; 3], dir: [f32; 3], walls: &dyn ClickWalls) -> Pick {
        let boxed = self.pick(origin, dir);
        let length = boxed.as_ref().map_or(CLICK_LINE_LENGTH, |(_, t)| *t);
        let to: [f32; 3] = std::array::from_fn(|k| origin[k] + dir[k] * length);
        match (walls.first_hit(origin, to), boxed) {
            (Some((name, t)), behind) if behind.as_ref().is_none_or(|(_, tb)| t < *tb) => Pick::Building { name, t, behind },
            (_, Some((name, t))) => Pick::Seen { name, t },
            _ => Pick::Nothing,
        }
    }

    /// Connor clicks object `name` (rules 11–17). `feet`: his position;
    /// `attack_dist`: his `attackDist` (reach = twice that); `item`: what
    /// he holds.
    pub fn click(&mut self, name: &str, feet: [f32; 3], attack_dist: f32, item: Option<&Item>) -> ClickResult {
        let reach = 2.0 * attack_dist;
        // conversation.md rule 19 (M4 4e-4): in the talk state a world click
        // does nothing, except one on the partner with an item held.
        if let Some(c) = self.world.conversation.as_ref().filter(|c| c.entered()) {
            let partner = c.partner.clone();
            match item {
                Some(it) if name.eq_ignore_ascii_case(&partner) => {
                    let kind = self.world.items.kind(&it.kind).map_or_else(|| it.kind.clone(), |t| t.name.clone());
                    self.world.conversation_note(format!("click {name} with {} ({kind}) during the talk state: InvConv {kind} to its script, Connor leaves (with TalkExit), then the click goes on (rule 19)", it.object));
                    self.call_named(&partner, &["InvConv", &kind]);
                    self.conversation_leave("an item clicked on the partner", true);
                }
                _ => {
                    self.world.conversation_note(format!("click {name}{}: Connor is in his talk state: nothing (rule 19)", item.map_or(String::new(), |it| format!(" with {}", it.object))));
                    return ClickResult::Nothing;
                }
            }
        }
        if self.world.is_switched_off(name) {
            // object-lighting.md rule 41: no collider, nothing to click.
            self.world.note(format!("click {name}: its collider is out (far, off or hidden); nothing"));
            return ClickResult::Nothing;
        }
        let feet_text = format!("({:.0}, {:.0}, {:.0})", feet[0], feet[1], feet[2]);
        if let Some(i) = self.world.items.index(name) {
            return self.click_item(i, feet, reach, item);
        }
        if let Some(i) = self.world.chest_index(name) {
            return self.click_chest(i, feet, reach, item);
        }
        if let Some(i) = self.world.object_index(name) {
            return self.click_object(i, feet, reach, item);
        }
        if let Some(i) = self.world.river_control_index(name) {
            return self.click_river_control(i, feet, item);
        }
        if let Some(i) = self.building_index(name).filter(|_| self.world.door_index(name).is_none()) {
            return self.click_building(i, feet, reach, item);
        }
        let Some(i) = self.world.door_index(name) else {
            let found = self.world.clickables.iter().position(|c| c.name.eq_ignore_ascii_case(name));
            // conversation.md rule 5: a character with an info object.
            if let Some(i) = found.filter(|&i| {
                self.world.clickables[i].script.is_some()
                    || self.world.swamp_tiles.contains_key(&self.world.clickables[i].name.to_ascii_lowercase())
            }) {
                if let Some(info) = self.world.conv_infos.iter().find(|f| f.partner().eq_ignore_ascii_case(name)).cloned() {
                    return self.click_partner(i, &info, feet, item);
                }
                return self.click_clickable(i, feet, reach, item);
            }
            match found.map(|i| self.world.clickables[i].clone()) {
                Some(c) if c.gone => self.world.note(format!("click {}: deleted; nothing", c.name)),
                Some(c) if c.collision_type & CLICKABLE != 0 => {
                    let d = distance_to_box(feet, &c.placement, c.min, c.max);
                    self.world.note(format!(
                        "click {} (class {}): Connor at {feet_text}, distance to its box {d:.1}, reach {reach:.0}: {}; not a door, nothing done (only doors in this step)",
                        c.name,
                        c.class,
                        if d < reach { "in reach" } else { "out of reach" }
                    ));
                    return ClickResult::NotADoor;
                }
                Some(c) => self.world.note(format!("click {}: not clickable (collision type {:#x}); nothing", c.name, c.collision_type)),
                None => self.world.note(format!("click {name}: no clickable object by that name; nothing")),
            }
            return ClickResult::Nothing;
        };
        let d = self.world.doors[i].clone();
        if d.collision_type & CLICKABLE == 0 || d.gone {
            self.world.note(format!("click {}: not clickable now (collision type {:#x}); nothing", d.door.name, d.collision_type));
            return ClickResult::Nothing;
        }
        let Some((min, max)) = d.bounds else {
            self.world.note(format!("click {}: no box in BOUNDS.KQ; can't be clicked", d.door.name));
            return ClickResult::Nothing;
        };
        let distance = distance_to_box(feet, &d.door.placement(), min, max);
        let in_reach = distance < reach;
        let state = d.door.state.name();
        let head = format!(
            "click {}: Connor at {feet_text}, distance to its box {distance:.1}, reach {reach:.0} (2 x attackDist): {}; state {state}",
            d.door.name,
            if in_reach { "IN REACH" } else { "OUT OF REACH" }
        );
        let rules = ClickRules { name: &d.door.name, too_far_away_action: d.too_far_away_action };
        let args = match self.script_args(&head, in_reach, item, &rules) {
            Ok(a) => a,
            Err(r) => return r,
        };
        self.world.note(format!("{head}; script arguments: {} {}", d.door.name, args.join(" ")));
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let called = self.call_door(i, &refs);
        self.click_turn(&d.door.name, &args, called, d.door.placement().position, d.do_not_point_at);
        let mut full = vec![d.door.name.clone()];
        full.extend(args);
        ClickResult::Script(full)
    }

    /// The turn after a click (`clicking.md` rules 25–33, M4 4a-8): after
    /// a `ConnorAction` call (`args` = `ConnorAction`, `$3`, `$4`; `called`:
    /// a script ran) Connor is asked to turn to `position`, the object's
    /// placement point, unless it has `doNotPointAt` (rule 29). His state
    /// is looked at when the request is applied, after the script's own
    /// requests (rules 27–28). Logs the call kind and the outcome.
    fn click_turn(&mut self, name: &str, args: &[String], called: bool, position: [f32; 3], do_not_point_at: bool) {
        let call = match args.get(1).map(String::as_str) {
            Some(k @ ("do" | "TooFar" | "Special")) => k.to_string(),
            Some(object) => format!("item {object} ({})", args.get(2).map_or("?", |s| s.as_str())),
            None => "none".into(),
        };
        let outcome = if !called {
            "no script, no call: no turn (rule 26)".to_string()
        } else if do_not_point_at {
            "doNotPointAt: no turn (rule 29)".to_string()
        } else {
            let at = format!("click {name} ({call})");
            self.world.requests.push(Request::ClickTurn { name: name.to_string(), target: [position[0], position[1]], at });
            format!(
                "turn to {name} at ({:.0}, {:.0}) asked for; Connor's state is looked at after the script's requests (rules 27-28)",
                position[0], position[1]
            )
        };
        self.world.note(format!("click {name}: call {call}: {outcome}"));
    }

    /// The script arguments of a click (`doors.md` rules 12-14), or what
    /// happened instead (logged).
    fn script_args(&mut self, head: &str, in_reach: bool, item: Option<&Item>, rules: &ClickRules) -> Result<Vec<String>, ClickResult> {
        match (in_reach, item) {
            (true, None) => Ok(vec!["ConnorAction".into(), "do".into(), "do".into()]),
            (true, Some(it)) => {
                let accepts = self.world.accepts_of(rules.name);
                if !accepts.takes(&it.kind, &self.world.items.types) {
                    let remark = self.world.connor_remark(WONT_WORK, "This will not work");
                    self.world.note(format!(
                        "{head}; holds {} ({}): not accepted (accepts {}): {remark}; script not run; no call: no turn (clicking.md rule 26)",
                        it.object,
                        it.kind,
                        describe_accepts(&accepts)
                    ));
                    return Err(ClickResult::Refused);
                }
                // Rule 18: $4 is the item's type name as the type list
                // spells it.
                let kind = self.world.items.kind(&it.kind).map_or_else(|| it.kind.clone(), |t| t.name.clone());
                Ok(vec!["ConnorAction".into(), it.object.clone(), kind])
            }
            (false, _) if rules.too_far_away_action == 0 => {
                let remark = self.world.connor_remark(TOO_FAR, "too far");
                self.world.note(format!("{head}; tooFarAwayAction 0: {remark}; nothing sent; no call: no turn (clicking.md rule 26)"));
                Err(ClickResult::TooFar)
            }
            (false, _) => Ok(vec!["ConnorAction".into(), "TooFar".into(), "TooFar".into()]),
        }
    }

    /// Click on Dead City's `RiverControl` (`objects.md` "River controls", U-10).
    fn click_river_control(&mut self, i: usize, feet: [f32; 3], item: Option<&Item>) -> ClickResult {
        let r = self.world.river_controls[i].clone();
        if r.gone {
            self.world.note(format!("click RiverControl {}: deleted; nothing", r.name));
            return ClickResult::Nothing;
        }
        if self.world.river_dip.is_some() {
            self.world.note(format!("click RiverControl {}: dip already in progress; ignored", r.name));
            return ClickResult::Swallowed;
        }
        let Some(it) = item else {
            let remark = self.world.connor_remark(RIVER_EMPTY, "River of Death");
            self.world.note(format!("click RiverControl {} (no item): {remark} (objects.md rule 2)", r.name));
            return ClickResult::Swallowed;
        };
        let kind = self.world.items.kind(&it.kind).map_or_else(|| it.kind.clone(), |t| t.name.clone());
        let is_shield = kind.eq_ignore_ascii_case("INVITEM_BrokenShield") || kind.eq_ignore_ascii_case("BrokenShield");
        let is_lock = kind.eq_ignore_ascii_case("INVITEM_IronLock") || kind.eq_ignore_ascii_case("IronLock");
        let accepts_ok = r.accepts_inventory.is_none() || self.world.accepts_of(&r.name).takes(&it.kind, &self.world.items.types);
        if (!is_shield && !is_lock) || !accepts_ok {
            self.world.note(format!("click RiverControl {} with {} ({kind}): not accepted; nothing (objects.md rule 2)", r.name, it.object));
            return ClickResult::Refused;
        }
        let d = distance_to_box(feet, &r.placement, r.min, r.max);
        if d >= r.stretch_dist {
            let remark = self.world.connor_remark(NOT_CLOSE_ENOUGH, "I am not close enough");
            self.world.note(format!("click RiverControl {} with {} ({kind}): distance {d:.1} >= {:.0}: {remark} (objects.md rules 2, 6g)", r.name, it.object, r.stretch_dist));
            return ClickResult::TooFar;
        }
        let remark = self.world.connor_remark(RIVER_PART1, "RiverControl dip part 1");
        let was_fp = self.world.force_third_person_push(&format!("RiverControl {}", r.name));
        self.world.river_dip = Some(RiverDip { river: i, item_object: it.object.clone(), is_lock, stage: RiverStage::WaitingPart1, was_fp });
        self.world.note(format!("click RiverControl {} with {} ({kind}): distance {d:.1} < {:.0}: {remark} (objects.md rules 2-3)", r.name, it.object, r.stretch_dist));
        ClickResult::RiverDip
    }

    fn river_dip_after_part1(&mut self, f: &Finished, now: f64) {
        let Some(dip) = self.world.river_dip.as_mut() else { return };
        if f.issuer != CONNOR || f.tuple != RIVER_PART1 || dip.stage != RiverStage::WaitingPart1 {
            return;
        }
        let r = &self.world.river_controls[dip.river];
        let p = self.world.connor_at.unwrap_or([0.0; 3]);
        // objects.md rule 6(a): 1,300 along world Y toward the box's locY (- when locY <= cy).
        let dy = if r.placement.position[1] <= p[1] { -RIVER_REACH } else { RIVER_REACH };
        let face = [p[0], p[1] + dy];
        // objects.md rule 6(b): cut directly without stopping follow.
        let cam = [p[0] + 200.0, p[1] + 3700.0, p[2] + 1400.0];
        let at = format!("RiverControl {} part 1 ended", r.name);
        self.world.requests.push(Request::ConnorAuto { auto: crate::connor_auto::AutoMove::new(crate::connor_auto::AutoKind::Point, face, None), at: at.clone() });
        self.world.requests.push(Request::HandsOff { on: true, at: at.clone() });
        self.world.requests.push(Request::Move { who: "KQCamera".into(), flags: 0, position: cam, turn: [-0.2, 0.0, 3.0], at: at.clone() });
        dip.stage = RiverStage::WaitingSpecial { special_at: now + 0.5, part2_at: now + 3.5 };
        self.world.note(format!(
            "{at}: Connor turns toward ({:.0}, {:.0}, {:.0}) (box locY {:.0}), handsOff 1, camera cut to ({:.0}, {:.0}, {:.0}) tilt -0.200 heading 3.000; Special at t={:.3}, part 2 at t={:.3} (objects.md rules 3, 6a-c)",
            face[0], face[1], p[2], r.placement.position[1], cam[0], cam[1], cam[2], now + 0.5, now + 3.5
        ));
    }

    fn river_dip_step(&mut self, now: f64) {
        if let Some(RiverStage::WaitingSpecial { special_at, part2_at }) = self.world.river_dip.as_ref().map(|d| d.stage.clone()) {
            if now + 1e-9 >= special_at {
                let (river_idx, is_lock) = {
                    let dip = self.world.river_dip.as_mut().unwrap();
                    dip.stage = RiverStage::WaitingPart2 { part2_at };
                    (dip.river, dip.is_lock)
                };
                let mv = if is_lock { "dipLock" } else { "dipShield" };
                let river = self.world.river_controls[river_idx].name.clone();
                let at = format!("RiverControl {river} +0.5s");
                let items = format!("AnimList=river.anm,away,AnimListOn,{mv},AnimListOff,out");
                self.world.note(format!("{at}: setState Connor Special {items} (objects.md rules 3, 6c-d)"));
                self.world.requests.push(Request::ConnorSpecial { items, hold: false, at });
            }
        }
        if let Some(RiverStage::WaitingPart2 { part2_at }) = self.world.river_dip.as_ref().map(|d| d.stage.clone()) {
            if now + 1e-9 >= part2_at {
                self.finish_river_part2(now);
            }
        }
    }

    fn finish_river_part2(&mut self, _now: f64) {
        let Some(dip) = self.world.river_dip.as_mut() else { return };
        let river_idx = dip.river;
        let is_lock = dip.is_lock;
        let item_object = dip.item_object.clone();
        dip.stage = RiverStage::WaitingOut;
        let river_name = self.world.river_controls[river_idx].name.clone();
        let at = format!("RiverControl {river_name} +3.5s");
        let remark = self.world.connor_remark(RIVER_PART2, "RiverControl dip part 2");
        let old_kind = if is_lock { "INVITEM_IronLock" } else { "INVITEM_BrokenShield" };
        let new_kind = if is_lock { "INVITEM_RustedLock" } else { "INVITEM_RustedBrokenShield" };
        if !self.world.delete_one(&item_object, &at) {
            if let Some(found) = self.world.items.find(CONNOR, old_kind).map(|o| o.name.clone()) {
                self.world.delete_one(&found, &at);
            }
        }
        match self.world.items.make(new_kind, 1, Place::Carried(CONNOR.to_string())).map(|o| o.name.clone()) {
            Ok(new_name) => {
                self.world.known.insert(new_name.to_ascii_lowercase());
                let desc = self.world.items.describe(&new_name);
                self.world.item_note(format!("{at}: {item_object} swapped to {desc} (objects.md rule 3)"));
                crate::connor_inventory::receive(&mut self.world, &new_name, None, &at);
                self.world.note(format!("{at}: {remark}; swapped to {new_name}"));
            }
            Err(e) => self.world.note(format!("{at}: {remark}; failed to create {new_kind}: {e}")),
        }
        let first = !self.world.river_controls[river_idx].rusted_one;
        if first {
            self.world.river_controls[river_idx].rusted_one = true;
            let exp_line = crate::connor_inventory::connor_add(&mut self.world, crate::stats::Stats([0, 0, 0, 0, RIVER_EXP]), &format!("{at}: rustedOne"));
            self.world.item_note(exp_line.clone());
            self.world.note(exp_line);
        } else {
            self.world.note(format!("{at}: rustedOne already set on {river_name}; 0 extra experience (objects.md rule 6f)"));
        }
    }

    /// Connor clicks building `i` (`clicking.md` rules 9-12): the calls a
    /// door gets; with no script they are dropped (no remark, no turn).
    fn click_building(&mut self, i: usize, feet: [f32; 3], reach: f32, item: Option<&Item>) -> ClickResult {
        let b = self.world.buildings[i].clone();
        if b.collision_type & CLICKABLE == 0 {
            self.world.note(format!("click building {}: not clickable (type {:#x}); nothing", b.name, b.collision_type));
            return ClickResult::Nothing;
        }
        // Rule 9 (Q75): to the .dig box in the building's own axes.
        let distance = distance_to_box(feet, &b.placement, b.bounds.0, b.bounds.1);
        let in_reach = distance < reach;
        let head = format!(
            "click building {}: Connor at ({:.0}, {:.0}, {:.0}), distance to its .dig box (its own axes) {distance:.1}, reach {reach:.0}: {}",
            b.name,
            feet[0],
            feet[1],
            feet[2],
            if in_reach { "IN REACH" } else { "OUT OF REACH" }
        );
        let rules = ClickRules { name: &b.name, too_far_away_action: b.too_far_away_action };
        let args = match self.script_args(&head, in_reach, item, &rules) {
            Ok(a) => a,
            Err(r) => return r,
        };
        let Some(script) = b.script.clone() else {
            self.world.note(format!("{head}; {} {}: swallowed, no script: nothing happens, no call: no turn (rules 10, 26)", b.name, args.join(" ")));
            return ClickResult::Swallowed;
        };
        let mut all = vec![b.name.clone()];
        all.extend(args);
        self.world.note(format!("{head}; script {script} {}", all.join(" ")));
        self.scripts.call(&script, &all, &mut self.world);
        self.click_turn(&b.name, &all[1..], true, b.placement.position, b.do_not_point_at);
        ClickResult::Script(all)
    }

    /// Connor clicks scripted object `i` (3e-5): as a door (`doors.md`
    /// rules 11-16, `chests.md` rule 11).
    fn click_object(&mut self, i: usize, feet: [f32; 3], reach: f32, item: Option<&Item>) -> ClickResult {
        let o = self.world.objects[i].clone();
        let name = o.name().to_string();
        if o.collision_type & CLICKABLE == 0 || o.hidden {
            self.world.note(format!("click {name}: not clickable now (type {:#x}, hidden {}); nothing", o.collision_type, o.hidden));
            return ClickResult::Nothing;
        }
        let Some((min, max)) = o.bounds else {
            self.world.note(format!("click {name}: no box in BOUNDS.KQ; can't be clicked"));
            return ClickResult::Nothing;
        };
        let distance = distance_to_box(feet, &o.player.placement(), min, max);
        let in_reach = distance < reach;
        let head = format!(
            "click {name} (scripted object): Connor at ({:.0}, {:.0}, {:.0}), distance to its box {distance:.1}, reach {reach:.0}: {}; movement {}",
            feet[0],
            feet[1],
            feet[2],
            if in_reach { "IN REACH" } else { "OUT OF REACH" },
            o.player.movement_name()
        );
        let rules = ClickRules { name: &name, too_far_away_action: o.too_far_away_action };
        let args = match self.script_args(&head, in_reach, item, &rules) {
            Ok(a) => a,
            Err(r) => return r,
        };
        self.world.note(format!("{head}; script arguments: {name} {}", args.join(" ")));
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let called = self.call_object(i, &refs);
        self.click_turn(&name, &args, called, o.player.placement().position, o.do_not_point_at);
        let mut full = vec![name];
        full.extend(args);
        ClickResult::Script(full)
    }

    /// Connor clicks clickable object `i`, which has a script (3f): as a
    /// door (Q64 a stand-in).
    fn click_clickable(&mut self, i: usize, feet: [f32; 3], reach: f32, item: Option<&Item>) -> ClickResult {
        let c = self.world.clickables[i].clone();
        if c.gone || c.collision_type & CLICKABLE == 0 {
            self.world.note(format!("click {}: deleted or not clickable now (type {:#x}); nothing", c.name, c.collision_type));
            return ClickResult::Nothing;
        }
        let distance = distance_to_box(feet, &c.placement, c.min, c.max);
        let in_reach = distance < reach;
        let head = format!(
            "click {} (class {}, scripted): Connor at ({:.0}, {:.0}, {:.0}), distance to its box {distance:.1}, reach {reach:.0}: {}",
            c.name,
            c.class,
            feet[0],
            feet[1],
            feet[2],
            if in_reach { "IN REACH" } else { "OUT OF REACH" }
        );
        let rules = ClickRules { name: &c.name, too_far_away_action: c.too_far_away_action };
        let args = match self.script_args(&head, in_reach, item, &rules) {
            Ok(a) => a,
            Err(r) => return r,
        };
        self.world.note(format!("{head}; script arguments: {} {}", c.name, args.join(" ")));
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        self.call_clickable(i, &refs);
        self.click_turn(&c.name, &args, true, c.placement.position, c.do_not_point_at);
        let mut full = vec![c.name];
        full.extend(args);
        ClickResult::Script(full)
    }

    /// Connor clicks conversation partner `i` (`conversation.md` rule 5,
    /// M4 4e-4): no reach test; where he stands decides. In a special area
    /// (`box2`…): `ConnorAction Special Special`; else in the start area
    /// (`box0`): in reach whatever the distance (`do do`, or the held item
    /// as usual); else `TooFar TooFar` (`tooFarAwayAction` not looked at).
    /// The turn afterwards as for any click.
    fn click_partner(&mut self, i: usize, info: &kq8_data::conv_info::ConvInfo, feet: [f32; 3], item: Option<&Item>) -> ClickResult {
        let c = self.world.clickables[i].clone();
        if c.gone || c.collision_type & CLICKABLE == 0 {
            self.world.note(format!("click {}: deleted or not clickable now (type {:#x}); nothing", c.name, c.collision_type));
            return ClickResult::Nothing;
        }
        let p = [feet[0], feet[1]];
        let special = info.special_area(p);
        let start = info.in_area(0, p);
        let head = format!(
            "click {} (conversation partner, {}): Connor at ({:.0}, {:.0}, {:.0}): {}",
            c.name,
            info.name,
            feet[0],
            feet[1],
            feet[2],
            match (special, start) {
                (Some(k), _) => format!("in special area box{k}: Special (rule 5.1)"),
                (None, true) => "in the start area box0: in reach whatever the distance (rule 5.2)".to_string(),
                (None, false) => "in no area: TooFar (rule 5.3; tooFarAwayAction not looked at)".to_string(),
            }
        );
        let args = match (special, start) {
            (Some(_), _) => vec!["ConnorAction".to_string(), "Special".into(), "Special".into()],
            (None, true) => {
                let rules = ClickRules { name: &c.name, too_far_away_action: c.too_far_away_action };
                match self.script_args(&head, true, item, &rules) {
                    Ok(a) => a,
                    Err(r) => return r,
                }
            }
            (None, false) => vec!["ConnorAction".to_string(), "TooFar".into(), "TooFar".into()],
        };
        self.world.note(format!("{head}; script arguments: {} {}", c.name, args.join(" ")));
        self.world.conversation_note(format!("{head}: {} {}", c.name, args.join(" ")));
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        self.call_clickable(i, &refs);
        self.click_turn(&c.name, &args, true, c.placement.position, c.do_not_point_at);
        let mut full = vec![c.name];
        full.extend(args);
        ClickResult::Script(full)
    }

    /// Runs clickable `i`'s script with `args` (`$1` is its name).
    fn call_clickable(&mut self, i: usize, args: &[&str]) {
        let c = &self.world.clickables[i];
        let (name, script) = (c.name.clone(), c.script.clone());
        let mut all = vec![name.clone()];
        all.extend(args.iter().map(|a| a.to_string()));
        match script {
            Some(script) => {
                self.world.note(format!("script {script} {}", all.join(" ")));
                self.scripts.call(&script, &all, &mut self.world);
            }
            None => self.world.note(format!("{name} has no script; {} not called", all.join(" "))),
        }
    }

    /// Connor clicks item object `i` (items.md rules 6-8).
    fn click_item(&mut self, i: usize, feet: [f32; 3], reach: f32, item: Option<&Item>) -> ClickResult {
        let o = self.world.items.objects[i].clone();
        let (Some(placement), false) = (o.placement(), o.hidden) else {
            self.world.item_note(format!("click {}: not lying in the world (or hidden); nothing", o.name));
            return ClickResult::Nothing;
        };
        let Some((min, max)) = self.world.items.click_box(&o) else {
            self.world.item_note(format!("click {}: its type's shape has no box in BOUNDS.KQ; can't be clicked", o.name));
            return ClickResult::Nothing;
        };
        let distance = distance_to_box(feet, &placement, min, max);
        let head = format!(
            "click {} ({} x{}): Connor at ({:.0}, {:.0}, {:.0}), distance to its box {distance:.1}, reach {reach:.0}",
            o.name, o.kind, o.quantity, feet[0], feet[1], feet[2]
        );
        if distance >= reach {
            let remark = self.world.connor_remark(TOO_FAR, "too far");
            self.world.item_note(format!("{head}: OUT OF REACH: {remark}; nothing; no call: no turn (clicking.md rule 26)"));
            return ClickResult::TooFar;
        }
        if let Some(it) = item {
            let remark = self.world.connor_remark(WONT_WORK, "This will not work");
            self.world.item_note(format!("{head}: holds {} ({}): items accept nothing: {remark}; no call: no turn (clicking.md rule 26)", it.object, it.kind));
            return ClickResult::Refused;
        }
        let before = self.world.items.count("Connor", &o.kind);
        crate::connor_inventory::receive(&mut self.world, &o.name, Some(placement.position), "picked up");
        self.flush_calls();
        let after = self.world.items.count("Connor", &o.kind);
        let sound = self.world.pickup_sound(&o.kind);
        self.world.item_note(format!("{head}: IN REACH: picked up; Connor's {} {before} -> {after}; {sound}; gone from the world", o.kind));
        // Rule 7: then its script, as a normal click.
        let called = o.script.clone().map(|script| {
            let args: Vec<String> = [o.name.as_str(), "ConnorAction", "do", "do"].map(String::from).to_vec();
            self.world.item_note(format!("script {script} {}", args.join(" ")));
            self.scripts.call(&script, &args, &mut self.world);
        });
        let do_args = ["ConnorAction".to_string(), "do".into(), "do".into()];
        self.click_turn(&o.name, &do_args, called.is_some(), placement.position, o.do_not_point_at);
        ClickResult::PickedUp(o.name)
    }

    /// Connor clicks chest `i` (chests.md rules 4-10).
    fn click_chest(&mut self, i: usize, feet: [f32; 3], reach: f32, item: Option<&Item>) -> ClickResult {
        let c = self.world.chests[i].clone();
        let name = c.chest.name.clone();
        if c.collision_type & CLICKABLE == 0 || c.hidden || c.gone {
            self.world.note(format!("click {name}: not clickable now (type {:#x}, hidden {}, deleted {}); nothing", c.collision_type, c.hidden, c.gone));
            return ClickResult::Nothing;
        }
        let Some((min, max)) = c.bounds else {
            self.world.note(format!("click {name}: no box in BOUNDS.KQ; can't be clicked"));
            return ClickResult::Nothing;
        };
        let distance = distance_to_box(feet, &c.chest.placement(), min, max);
        let before = c.chest.state;
        let head = format!(
            "click {name} (chest): Connor at ({:.0}, {:.0}, {:.0}), distance to its box {distance:.1}, reach {reach:.0}",
            feet[0], feet[1], feet[2]
        );
        if distance >= reach {
            let remark = self.world.connor_remark(TOO_FAR, "too far");
            self.world.note(format!("{head}: OUT OF REACH: {remark}; nothing"));
            return ClickResult::TooFar;
        }
        if let Some(it) = item {
            // Rule 5: chests accept no item.
            let remark = self.world.connor_remark(WONT_WORK, "This will not work");
            self.world.note(format!("{head}: holds {} ({}): chests accept nothing: {remark}", it.object, it.kind));
            return ClickResult::Refused;
        }
        let at = format!("chest {name}");
        self.world.note(format!("click {name}: chest: no ConnorAction call: no click turn (clicking.md rule 33)"));
        match before {
            ChestState::Closed => {
                // Rule 7: open plays; the item appears at invLoc / invDir.
                let s = c.chest.settings.clone();
                let opened = self.world.chests[i].chest.play("open");
                let made = s.item.as_ref().map(|kind| self.world.make_world_item(kind, s.quantity, s.item_position, s.item_angles, &at));
                let (after, what) = match made {
                    Some(Ok(item_name)) => {
                        let line = format!("{at}: made {}", self.world.items.describe(&item_name));
                        self.world.item_note(line);
                        self.world.chests[i].chest.remembered = Some(item_name.clone());
                        (ChestState::Open, format!("item {item_name} put out, remembered"))
                    }
                    Some(Err(e)) => (ChestState::Empty, format!("ERROR item {:?}: {e}; counts as holding nothing (our choice)", s.item)),
                    None => (ChestState::Empty, "holds nothing".to_string()),
                };
                self.world.chests[i].chest.state = after;
                let play = match opened {
                    Ok(()) => "plays 'open'".to_string(),
                    Err(e) => e,
                };
                self.world.note(format!("{head}: IN REACH: 1st click (closed): {play}; {what}; state closed -> {}", after.name()));
            }
            ChestState::Open => {
                // Rule 8: the remembered item goes to Connor, then Take.
                let remembered = self.world.chests[i].chest.remembered.take();
                let what = match remembered.as_deref().and_then(|n| self.world.items.index(n)) {
                    Some(k) => {
                        let o = self.world.items.objects[k].clone();
                        if o.carried_by("Connor") {
                            // The note's stand-in ("Edge cases").
                            format!("item {} already in Connor's inventory: only the state changes", o.name)
                        } else if o.place == Place::Gone {
                            format!("item {} no longer exists", o.name)
                        } else {
                            let count = self.world.items.count("Connor", &o.kind);
                            let lay = o.placement().map(|p| p.position);
                            crate::connor_inventory::receive(&mut self.world, &o.name, lay, "from a chest");
                            let sound = self.world.pickup_sound(&o.kind);
                            let line = format!(
                                "{at}: 2nd click: {} moved into Connor's inventory ({} {count} -> {}); {sound}",
                                o.name,
                                o.kind,
                                self.world.items.count("Connor", &o.kind),
                            );
                            self.world.item_note(line);
                            format!("item {} moved into Connor's inventory", o.name)
                        }
                    }
                    None => format!("remembered item {remembered:?} no longer exists"),
                };
                let take = match c.chest.settings.take.filter(|r| r.said()) {
                    Some(r) => format!("; Take remark {}", self.world.chest_remark(&c, r)),
                    None => "; no Take remark".into(),
                };
                self.world.chests[i].chest.state = ChestState::Empty;
                self.world.note(format!("{head}: IN REACH: 2nd click (open): {what}{take}; state open -> empty"));
            }
            ChestState::Empty => {
                let empty = match c.chest.settings.empty.filter(|r| r.said()) {
                    Some(r) => format!("Empty remark {}", self.world.chest_remark(&c, r)),
                    None => "no Empty remark: nothing".into(),
                };
                self.world.note(format!("{head}: IN REACH: click (empty): {empty}"));
            }
        }
        self.flush_calls();
        ClickResult::Chest { before, after: self.world.chests[i].chest.state }
    }

    /// Lines for `items.log` since the last call.
    pub fn take_item_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.world.item_log)
    }

    /// The events due by `now`, in time order, until none is left: what
    /// they send with delay 0 is handled in the same pass (`anim-scripts.md`
    /// rule 8, Q119).
    fn handle_due(&mut self, now: f64) -> usize {
        let mut handled = 0;
        while let Some(e) = self.world.queue.take_due(now) {
            self.handle(e);
            handled += 1;
            if handled > 1000 {
                self.world.note("more than 1000 events in one update; the rest wait (a guard of ours)");
                break;
            }
        }
        handled
    }

    /// The viewer has handed over `name`, which a script's `loadKQ` brought
    /// in (after the update that loaded it, before drawing): the events
    /// held for it are handled now, in send order, then what they sent
    /// with delay 0.
    pub fn loaded(&mut self, name: &str) {
        let lower = name.to_ascii_lowercase();
        if !self.world.loading.remove(&lower) {
            return;
        }
        let (held, rest): (Vec<Pending>, Vec<Pending>) = std::mem::take(&mut self.world.held_for_load).into_iter().partition(|e| e.target.eq_ignore_ascii_case(name));
        self.world.held_for_load = rest;
        for e in held {
            self.world.note(format!("event {} {} to {name}: handed over now, the held event is handled", e.kind, e.data.join(" ")));
            self.handle(e);
        }
        self.handle_due(self.world.now());
    }

    /// One update (15 per second): events due, then the doors move; then
    /// the events sent meanwhile with delay 0 (the ends of movements,
    /// `EndLoop`, `Cue 300`, scripts' `sendEvent 0`), before the frame is
    /// drawn (`anim-scripts.md` rule 8, Q119; M4 4e-10).
    fn swamp_tile_armed(&self) -> bool {
        crate::swamp_tile::is_truthy(self.scripts.vars.get("Swamp::Tile::PowerOn"))
            && crate::swamp_tile::is_truthy(self.scripts.vars.get("Swamp::Tile::SwitchOn"))
    }

    fn is_swamp_tile_safe(&self, key: &str) -> bool {
        self.world
            .clickables
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(key))
            .is_some_and(|c| crate::swamp_tile::is_safe(c.script.as_deref()))
    }

    /// Drains 0-damage projectile/rock hits on `KQSwampTile`s (`tile-puzzle.md` rule 39).
    pub fn drain_swamp_tile_hits(&mut self) {
        for (name, shooter) in std::mem::take(&mut self.world.swamp_tile_hits) {
            let key = name.to_ascii_lowercase();
            let Some(tile) = self.world.swamp_tiles.get(&key).cloned() else { continue };
            if self.is_swamp_tile_safe(&key) {
                self.world.fight_note(&shooter, format!("hit on KQSwampTile {name}: safe tile (fiensafe.cs): no gas (tile-puzzle.md rule 39)"));
                continue;
            }
            if !self.swamp_tile_armed() {
                self.world.fight_note(&shooter, format!("hit on KQSwampTile {name}: unsafe tile, PowerOn/SwitchOn off: no gas (tile-puzzle.md rule 39)"));
                continue;
            }
            let Some(p) = self.world.place_of(&name) else { continue };
            let at = format!("KQSwampTile {name} projectile hit");
            let spawned = self.world.spawn_swamp_gas(tile.height_num, p.position, &at);
            self.world.fight_note(
                &shooter,
                format!(
                    "hit on unsafe armed KQSwampTile {name} (heightNum {}): spawns auto-deleted {} {spawned} at z+{:.0} (tile-puzzle.md rule 39)",
                    tile.height_num,
                    crate::swamp_tile::GAS_FILE,
                    crate::swamp_tile::gas_z_offset(tile.height_num),
                ),
            );
        }
    }

    /// Calls `Die Normal` on projectiles whose `script=` (`swmpfrbl.cs` etc.)
    /// ran to impact, `maxDistance`, or floor end (`ranged-weapons.md` rule 37, Q200).
    pub fn drain_bolt_die_calls(&mut self) {
        for (name, script, pos) in std::mem::take(&mut self.world.bolt_die_calls) {
            self.world.dead_bolt_pos = Some((name.clone(), pos));
            self.run_script(&script, &[name, "Die".into(), "Normal".into()]);
            self.world.dead_bolt_pos = None;
        }
    }

    /// Scripts run before `handle_due` (M3 3l-2): a trigger cue must fire
    /// at the very tick it arrives, not wait one frame for delayed handling.
    pub fn update(&mut self) {
        let now = self.world.now();
        self.run_tower_lines();
        self.tower_greeting_step();
        self.handle_due(now);
        self.world.characters_due(now);
        self.talk_step(now);
        self.river_dip_step(now);
        // M5 5g-2: the potions' whole seconds (potions.md rule 33).
        crate::connor_inventory::timers(&mut self.world);
        // M5 5g-9: what the characters are told (potions.md rule 26).
        self.world.note_connor_report();
        // M6 6a-1: the hook icon (ropeandhook.md rule 7).
        self.world.rope_icon_step();
        // M5 5g-7: Clarity's Reveal calls (potions.md rule 31; tile-puzzle.md rule 38 for KQSwampTile).
        for (name, on) in std::mem::take(&mut self.world.reveal_calls) {
            let key = name.to_ascii_lowercase();
            if let Some(tile) = self.world.swamp_tiles.get(&key).cloned() {
                let safe = self.is_swamp_tile_safe(&key);
                if on {
                    if safe {
                        let pairs = crate::swamp_tile::reveal_pairs(tile.height_num);
                        if !pairs.is_empty() {
                            let vec_pairs: Vec<(String, String)> = pairs.iter().map(|&(a, b)| (a.to_string(), b.to_string())).collect();
                            if let Some(t) = self.world.swamp_tiles.get_mut(&key) {
                                t.revealed = true;
                            }
                            self.world.bmp_swaps.insert(key, vec_pairs);
                        }
                        self.world.item_note(format!(
                            "clarity: KQSwampTile {name} (safe, heightNum {}): Reveal True -> green highlights ON (tile-puzzle.md rule 38)",
                            tile.height_num
                        ));
                    } else {
                        self.world.item_note(format!("clarity: KQSwampTile {name} (unsafe): Reveal True -> no highlight (tile-puzzle.md rule 38)"));
                    }
                } else {
                    if let Some(t) = self.world.swamp_tiles.get_mut(&key) {
                        t.revealed = false;
                    }
                    if self.world.bmp_swaps.remove(&key).is_some() {
                        self.world.item_note(format!("clarity: KQSwampTile {name}: Reveal False -> original textures restored (tile-puzzle.md rule 38)"));
                    } else {
                        self.world.item_note(format!("clarity: KQSwampTile {name}: Reveal False -> unchanged (tile-puzzle.md rule 38)"));
                    }
                }
                continue;
            }
            let word = if on { "True" } else { "False" };
            let line = if self.call_named(&name, &["Reveal", word]) { format!("{name}: its script gets Reveal {word}") } else { format!("{name}: no script: Reveal {word} not called") };
            self.world.item_note(format!("clarity: {line} (potions.md rule 31)"));
        }
        self.drain_swamp_tile_hits();
        self.drain_bolt_die_calls();
        let dt = (1.0 / crate::UPDATES_PER_SECOND) as f32;
        for i in 0..self.world.doors.len() {
            let a = self.world.doors[i].door.advance(dt);
            let d = &self.world.doors[i].door;
            let name = d.name.clone();
            if a.from != a.to {
                let line = format!(
                    "door {name}: movement {} phase {:.4} -> {:.4} frame {} turn {:.2} deg state {}",
                    a.finished_movement.as_deref().unwrap_or(d.movement_name()),
                    a.from,
                    a.to,
                    d.movement().map_or(0, |m| m.frame_at(a.to)),
                    turn_degrees(&d.movement().map_or_else(crate::door::identity, |m| m.turn_at_frame(m.frame_at(a.to)))),
                    d.state.name()
                );
                self.world.note(line);
            }
            let at = self.world.doors[i].door.player.base.position;
            for cue in &a.cues {
                let what = self.world.cue_action(&name, &format!("door {name}"), cue, at);
                self.world.note(format!("door {name}: cue '{cue}' fires ({what})"));
            }
            if let Some(st) = &a.started {
                let line = started_line(&format!("door {name}"), st, &self.world.doors[i].door.player.movements, "rule 8: the movement before it ended");
                self.world.note(line);
            }
            if let Some(p) = &a.problem {
                self.world.note(format!("door {name}: {p}"));
            }
            if let Some(m) = &a.finished_movement {
                let d = &self.world.doors[i].door;
                self.world.note(format!(
                    "door {name}: movement '{m}' finished; state {}, shows '{}' (frame {}, turn {:.2} deg){}",
                    d.state.name(),
                    d.movement_name(),
                    d.frame(),
                    turn_degrees(&d.turn()),
                    a.finished.map_or(String::new(), |c| format!("; calls its script with {c}"))
                ));
            }
            if let Some(call) = a.finished {
                self.call_door(i, &[call]);
            }
            // clicking.md rule 21: after Open/Close, EndLoop through the queue.
            if let Some(m) = &a.finished_movement {
                let has_script = self.world.doors[i].script.is_some();
                self.world.movement_ended(&name, m, has_script);
            }
        }
        for i in 0..self.world.chests.len() {
            let a = self.world.chests[i].chest.advance(dt);
            let c = &self.world.chests[i].chest;
            let name = c.name.clone();
            if a.from != a.to {
                let line = format!("chest {name}: movement {} phase {:.4} -> {:.4} frame {}", c.movement_name(), a.from, a.to, c.frame());
                self.world.note(line);
            }
            let at = self.world.chests[i].chest.placement().position;
            for cue in &a.cues {
                let what = self.world.cue_action(&name, &format!("chest {name}"), cue, at);
                self.world.note(format!("chest {name}: cue '{cue}' fires ({what})"));
            }
            if let Some(st) = &a.started {
                let why = if a.finished.is_some() { "rule 8: the movement before it ended" } else { "rule 3: no current movement name" };
                let line = started_line(&format!("chest {name}"), st, &self.world.chests[i].chest.player.movements, why);
                self.world.note(line);
            }
            if let Some(m) = a.finished {
                // chests.md rule 6, clicking.md rule 21: EndLoop through the queue.
                let after = if a.started.is_some() { "the waiting movement plays" } else { "stays on its last frame" };
                self.world.note(format!("chest {name}: movement '{m}' finished; {after}"));
                let has_script = self.world.chests[i].script.is_some();
                self.world.movement_ended(&name, &m, has_script);
            }
        }
        for i in 0..self.world.objects.len() {
            // U-3 (object-lighting.md rule 37): frozen far or off.
            if self.world.frozen.contains(&self.world.objects[i].player.name.to_ascii_lowercase()) {
                continue;
            }
            let a = self.world.objects[i].player.advance(dt);
            let p = &self.world.objects[i].player;
            let name = p.name.clone();
            if a.from != a.to {
                let line = format!("object {name}: movement {} phase {:.4} -> {:.4} frame {}", p.movement_name(), a.from, a.to, p.frame());
                self.world.note(line);
            }
            let at = self.world.objects[i].player.placement().position;
            for cue in &a.cues {
                let what = self.world.cue_action(&name, &format!("object {name}"), cue, at);
                self.world.note(format!("object {name}: cue '{cue}' fires ({what})"));
            }
            if let Some(st) = &a.started {
                let why = if a.finished.is_some() { "rule 8: the movement before it ended" } else { "rule 3: no current movement name" };
                let line = started_line(&format!("object {name}"), st, &self.world.objects[i].player.movements, why);
                self.world.note(line);
            }
            if let Some(m) = a.finished {
                if self.world.objects[i].player.once {
                    self.anim_once_ended(i, &m);
                    continue;
                }
                // anim-scripts.md rule 8, clicking.md rule 21: EndLoop
                // through the queue, naming the movement that ended.
                let after = if a.started.is_some() { "the waiting movement plays" } else { "stays on its last frame" };
                self.world.note(format!("object {name}: movement '{m}' finished; {after}"));
                let has_script = self.world.objects[i].script.is_some();
                self.world.movement_ended(&name, &m, has_script);
            }
        }
        // The other animated objects (3i-4): only starts, cues and ends
        // are logged here (their phases go to anim.log).
        let now = self.world.now();
        let update = self.world.updates;
        for i in 0..self.world.anims.len() {
            if self.world.anims[i].gone {
                continue;
            }
            // A character (M4 4d-3): its states drive the player, and only
            // while near or far (characters.md rule 11).
            // U-3: updated only with the tick (near), not when far.
            let lower = self.world.anims[i].player.name.to_ascii_lowercase();
            let in_range = self.world.characters_in_range.contains(&lower) && !self.world.frozen.contains(&lower);
            let boulder_frozen = self.world.anims[i].boulder.is_some_and(|b| b.frozen);
            if self.world.anims[i].character.is_none() && (self.world.frozen.contains(&lower) || boulder_frozen) {
                continue;
            }
            let connor_at = self.world.connor_at.map(|p| [p[0], p[1]]);
            let obj = &mut self.world.anims[i];
            let was_tree_base = obj
                .character
                .as_deref()
                .is_some_and(|c| c.mandragore_tree.is_some())
                .then_some((obj.player.base.position, obj.player.base.rotation));
            let (a, notes) = match obj.character.as_deref_mut() {
                Some(c) => {
                    c.in_range = in_range;
                    c.connor_at = connor_at;
                    let step = c.update(&mut obj.player, now, dt, update);
                    match step.played {
                        Some(a) => (a, step.notes),
                        None => continue,
                    }
                }
                None => {
                    let a = obj.player.advance(dt);
                    if obj.player.loops_move_base {
                        if let Some(own) = a.travel.filter(|_| a.started.is_none() || a.finished.is_some()) {
                            let r = &obj.player.base.rotation;
                            for j in 0..3 {
                                obj.player.base.position[j] += (0..3).map(|k| own[k] * r[k][j]).sum::<f32>();
                            }
                        }
                    }
                    (a, Vec::new())
                }
            };
            if let Some((old_pos, old_rot)) = was_tree_base {
                let now_base = self.world.anims[i].player.base;
                if now_base.position != old_pos || now_base.rotation != old_rot {
                    self.world.sync_mandragore_roots(i);
                }
            }
            let who = self.world.anims[i].player.name.clone();
            for n in notes {
                // M5 5c: the character's own fight lines go to fight.log too.
                match n.strip_prefix("fight: ") {
                    Some(f) => self.world.fight_note(&who, f),
                    None => self.world.character_note(&who, n),
                }
            }
            // A character's click box (or loops_move_base object like KQLavaTile) is where it is.
            if self.world.anims[i].character.is_some() || self.world.anims[i].player.loops_move_base {
                let now_at = self.world.anims[i].player.placement();
                if let Some(c) = self.world.clickables.iter_mut().find(|c| c.name.eq_ignore_ascii_case(&who)) {
                    c.placement = now_at;
                }
            }
            let p = &self.world.anims[i].player;
            let (name, at) = (p.name.clone(), p.placement().position);
            for cue in &a.cues {
                // fighting.md rule 13 (M5 5c): a fighter's `Do` cue.
                if cue.trim().eq_ignore_ascii_case("do") && self.world.anims[i].character.as_deref().is_some_and(|c| c.fight.is_some()) {
                    self.world.character_do(i);
                    continue;
                }
                let what = self.world.cue_action(&name, &format!("object {name}"), cue, at);
                self.world.note(format!("object {name}: cue '{cue}' fires ({what})"));
            }
            if let Some(st) = &a.started {
                let why = if a.finished.is_some() { "rule 8: the movement before it ended" } else { "rule 3: no current movement name" };
                let line = started_line(&format!("object {name}"), st, &self.world.anims[i].player.movements, why);
                self.world.note(line);
            }
            if let Some(m) = a.finished {
                // anim-scripts.md rule 11 (M5 5d-1): a KQAnimOnce's end.
                if self.world.anims[i].player.once {
                    self.world.note(format!("object {name} (KQAnimOnce): movement '{m}' finished: its script gets Die {DIE_KIND} (rules 11, 20)"));
                    if !self.call_named(&name, &["Die", DIE_KIND]) {
                        self.world.note(format!("object {name} (KQAnimOnce): no script; Die not called"));
                    }
                    self.world.report_end(&name, &m, false);
                    if self.world.anims[i].player.delete_when_done {
                        let at = format!("{name}: KQAnimOnce done");
                        if self.world.delete_one(&name, &at) {
                            self.world.note(format!("object {name} (KQAnimOnce): deleted (setDeleteWhenDone, rule 11.3)"));
                        }
                    }
                    continue;
                }
                let after = if a.started.is_some() { "the waiting movement plays" } else { "stays on its last frame" };
                self.world.note(format!("object {name}: movement '{m}' finished; {after}"));
                let w = &self.world;
                let has_script = w.anims[i].script.is_some() || w.clickables.iter().any(|c| c.script.is_some() && c.name.eq_ignore_ascii_case(&name));
                self.world.movement_ended(&name, &m, has_script);
                if self.world.anims[i].lava_tile.is_some() {
                    self.world.lava_tile_end_loop(i, &m, now);
                    continue;
                }
                if self.world.anims[i].push_tile.is_some() {
                    self.world.push_tile_end_loop(i, &m, now);
                    continue;
                }
                // T-3 (fighting.md 7a "Dying"): a stage of the tower
                // skeleton's fall ended: the next one.
                let stage = self.world.anims[i].character.as_deref().and_then(|c| c.tower.as_ref()).and_then(|t| t.fall);
                if stage.and_then(|f| f.movement()).is_some_and(|f| f.eq_ignore_ascii_case(&m)) {
                    self.tower_fall_next(i, now);
                    continue;
                }
                // fighting.md 7b (B3-4): root sinking (`Die`) enters underground wait;
                // root `Birth` resurfaces or enters permanent death if tree died.
                if m.eq_ignore_ascii_case("Die") && self.world.mandragore_root_die_ended(i, now) {
                    continue;
                }
                if m.eq_ignore_ascii_case("Birth") && self.world.mandragore_root_resurfaced(i, now) {
                    continue;
                }
                if m.eq_ignore_ascii_case("rebirth") && self.world.dragon_head_rebirth_ended(i, now) {
                    continue;
                }
                // fighting.md rule 32 (M5 5c-7): its die movement ended.
                let dying = self.world.anims[i].character.as_deref().and_then(|c| c.fight.as_ref()).and_then(|f| f.dying.clone());
                if dying.flatten().is_some_and(|d| d.eq_ignore_ascii_case(&m)) {
                    self.world.death_ended(i, now);
                }
            }
        }
        // fighting.md rules 31, 31a: `NewInvItem` is the item a death made
        // last (before the `Die` calls that may read it).
        if let Some(item) = self.world.new_inv_item.take() {
            self.world.note(format!("NewInvItem = {item} (made by a death, fighting.md rules 31, 31a)"));
            self.scripts.vars.set("NewInvItem", item);
        }
        // Rule 32.3: the dead's scripts get `Die <kind>`.
        for (name, kind) in std::mem::take(&mut self.world.die_calls) {
            if !self.call_named(&name, &["Die", kind]) {
                self.world.fight_note(&name, format!("no script: Die {kind} not called (rule 32)"));
            }
            // anim-scripts.md rule 38 (Q162): a dead character is removed
            // after its own `Die`; its corpse has no name of its own.
            if self.world.anims.iter().any(|a| a.gone && a.character.is_some() && a.player.name.eq_ignore_ascii_case(&name)) {
                self.world.deleted.insert(name.to_ascii_lowercase());
            }
        }
        for name in std::mem::take(&mut self.world.immune_calls) {
            if !self.call_named(&name, &["ProjImmune"]) {
                self.world.fight_note(&name, "no script: ProjImmune not called (ranged-weapons.md rule 30)");
            }
        }
        // azriel-hammer.md rule 8 (M6 6b-2): the hammer on the lever.
        for name in std::mem::take(&mut self.world.hammer_calls) {
            if !self.call_named(&name, &["ConnorAction"]) {
                self.world.fight_note(&name, "no script: ConnorAction from the hammer not called (azriel-hammer.md rule 8)");
            }
        }
        // characters.md rule 15 (Q156): state changes, handled below.
        self.world.state_changes();
        // Thrown items fly after the characters' movers (M5 5e-1:
        // `World::flights_step`, called with the buildings and objects).
        // Q119: nothing sent with delay 0 waits for the next update.
        let late = self.handle_due(now);
        if late > 0 {
            self.world.note(format!("{late} event(s) sent with delay 0 during this update handled before drawing (anim-scripts.md rule 8, Q119)"));
        }
        self.world.characters_due(now);
        self.world.updates += 1;
    }

    /// Rule 10 (`Options.cs`): case-insensitive `"true"` / `"1"` enable captions.
    pub(crate) fn captions_enabled(&self) -> bool {
        self.scripts
            .vars
            .get("Options::Captions")
            .is_some_and(|v| v.eq_ignore_ascii_case("true") || v == "1")
    }

    /// Remarks and speech, once per update after the events (M4 4a-2,
    /// `talking.md` rules 7, 10-11): waits after a turn, lines ending and
    /// starting, mouth changes; then each finished line's `TalkComplete`.
    fn talk_step(&mut self, now: f64) {
        // Rule 10: captions follow the console variable (Options.cs).
        let captions = self.captions_enabled();
        let mut talk = std::mem::take(&mut self.world.talk);
        let w = &self.world;
        let exists = |name: &str| w.known.contains(&name.to_ascii_lowercase()) && !w.is_gone(name);
        let fresh = talk.events.len();
        let finished = talk.update(now, captions, &exists);
        // Characters (M4 4d-5, characters.md rules 25-28): each mouth code
        // and line end.
        for e in &talk.events {
            match e {
                // conversation.md rule 18: Connor's gesture codes, for his
                // walker (the caller's).
                crate::talk::TalkEvent::Mouth { speaker, shape: shape @ 8..=16, .. } if speaker.eq_ignore_ascii_case(CONNOR) => {
                    self.world.connor_gestures.push(*shape);
                }
                crate::talk::TalkEvent::Mouth { speaker, shape, .. } => {
                    if let Some(i) = self.world.character_index(speaker) {
                        self.world.start_up_character(i, &format!("lip-sync code {shape}"));
                        let a = &mut self.world.anims[i];
                        let line = a.character.as_mut().unwrap().mouth_code(&mut a.player, *shape);
                        self.world.character_note(speaker, line);
                    }
                }
                crate::talk::TalkEvent::End { speaker, .. } => {
                    if let Some(i) = self.world.character_index(speaker) {
                        let c = self.world.anims[i].character.as_mut().unwrap();
                        if c.mouth_moves {
                            // talking.md rule 18a (Q179): the shape back
                            // to 0 is the texture mouth, which he hasn't.
                            self.world.character_note(speaker, "line ended: nothing, the last pose stays (talking.md rule 18a)");
                        } else if !c.geometry && c.mouth != 0 {
                            c.mouth = 0;
                            self.world.character_note(speaker, "line ended: mouth shape 0 (rule 25)");
                        }
                    }
                }
                _ => {}
            }
        }
        let goodbyes = std::mem::take(&mut talk.goodbyes_ended);
        // conversation.md rule 14: a conversation line with a camera number.
        let cuts: Vec<(String, u32, u64)> = talk.events[fresh..]
            .iter()
            .filter_map(|e| match e {
                crate::talk::TalkEvent::Start { issuer, camera: Some(n), conv: true, id, .. } => Some((issuer.clone(), *n, *id)),
                _ => None,
            })
            .collect();
        self.world.talk = talk;
        for (partner, n, id) in cuts {
            self.conversation_camera(&partner, n, id);
        }
        for f in finished {
            // conversation.md rule 15: the conversation's last line ends
            // Connor's talk state, TalkExit before its TalkComplete.
            let ends = f.conv && f.conv_end && self.world.conversation.as_ref().is_some_and(|c| c.entered() && c.partner.eq_ignore_ascii_case(&f.issuer));
            if ends {
                self.conversation_leave("the conversation's last line ended", true);
            }
            // talking.md rule 13a (Q117): the line marked last of a speak in
            // a character's queue: Stop and Wait, before its TalkComplete.
            if f.last {
                if let Some(i) = self.world.character_index(&f.issuer) {
                    self.world.start_up_character(i, "the end of its speak");
                    let a = &mut self.world.anims[i];
                    let line = a.character.as_mut().unwrap().after_speech(&mut a.player);
                    let name = a.player.name.clone();
                    self.world.character_note(&name, format!("line #{}: {line}", f.id));
                }
            }
            self.talk_complete(&f, now);
        }
        // Rule 22: a goodbye ended: TalkExit (no TalkComplete).
        for partner in goodbyes {
            self.talk_exit(&partner);
        }
    }

    /// Rule 13: after every line, `TalkComplete <file> <noun> <verb>
    /// <case> <sequence>` to the issuer's own script at once (never
    /// Connor's: he has none), and through the event queue to every
    /// object registered with `stateChangeNotify` for the issuer. A
    /// registration of the issuer for itself is skipped: that is the
    /// message coming back from the group ("Do not reproduce": the
    /// original decided this by a reused address and sometimes swallowed
    /// the next line's message; ours never does).
    fn talk_complete(&mut self, f: &Finished, now: f64) {
        let t = f.tuple;
        let data: Vec<String> = [t.file as u32, t.noun as u32, t.verb as u32, t.case as u32, t.seq as u32].iter().map(u32::to_string).collect();
        let mut args = vec!["TalkComplete"];
        args.extend(data.iter().map(String::as_str));
        let issuer = f.issuer.clone();
        let own = if issuer == CONNOR {
            "Connor has no script (rule 13)".to_string()
        } else if self.call_named(&issuer, &args) {
            "its own script ran".to_string()
        } else {
            "no script of its own".to_string()
        };
        let recipients = self.world.notify.get(&issuer.to_ascii_lowercase()).cloned().unwrap_or_default();
        let mut sent = Vec::new();
        for r in recipients {
            if r.eq_ignore_ascii_case(&issuer) {
                sent.push(format!("{r}: skipped (the issuer itself: the message coming back from its group)"));
                continue;
            }
            self.world.queue.send(now, 0.0, &r, "TalkComplete", &data, &format!("line #{} of {issuer}", f.id));
            sent.push(format!("{r}: queued"));
        }
        let line = format!(
            "{issuer}: TalkComplete {} (line #{}): {own}; notify group: {}",
            data.join(" "),
            f.id,
            if sent.is_empty() { "nobody".to_string() } else { sent.join(", ") }
        );
        self.world.talk.log.push(format!("t {now:8.3}: {line}"));
        self.world.note(line);
        self.river_dip_after_part1(f, now);
    }

    /// A `KQAnimOnce`'s movement ended (`anim-scripts.md` rule 11): its
    /// script gets `Die`, its listener `Cue 300 0 <movement>`, then it is
    /// deleted if `setDeleteWhenDone` asked. No `EndLoop`, no waiting
    /// movement.
    fn anim_once_ended(&mut self, i: usize, movement: &str) {
        let name = self.world.objects[i].name().to_string();
        self.world.note(format!("object {name} (KQAnimOnce): movement '{movement}' finished: its script gets Die {DIE_KIND} (rules 11, 20)"));
        self.call_object(i, &["Die", DIE_KIND]);
        self.world.report_end(&name, movement, false);
        if self.world.objects[i].delete_when_done {
            let at = format!("{name}: KQAnimOnce done");
            if self.world.delete_one(&name, &at) {
                self.world.note(format!("object {name} (KQAnimOnce): deleted (setDeleteWhenDone, rule 11.3)"));
            } else {
                self.world.note(format!("object {name} (KQAnimOnce): setDeleteWhenDone, but already deleted (by its script)"));
            }
        }
    }

    fn handle(&mut self, e: Pending) {
        let from = if e.from.is_empty() { String::new() } else { format!(" (sent by {})", e.from) };
        // sound.md rule 57f: a script's push or pop, now due.
        if e.target == MUSIC_TARGET {
            let name = e.data.first().cloned().unwrap_or_default();
            let req = if e.kind == "KQMusic::push" { MusicRequest::Push(name) } else { MusicRequest::Pop(name) };
            self.world.note(format!("{} now due{from}: handed to the music", req.describe()));
            self.world.music.push(req);
            return;
        }
        // talking.md rule 13: a notify group's TalkComplete, a moment after
        // the line ended.
        if e.kind == "TalkComplete" {
            let line = if self.world.is_gone(&e.target) {
                "deleted; dropped".to_string()
            } else {
                let mut args = vec!["TalkComplete"];
                args.extend(e.data.iter().map(String::as_str));
                if self.call_named(&e.target, &args) { "its script ran".to_string() } else { "no object with a script by that name; dropped".to_string() }
            };
            let line = format!("TalkComplete {} to {}{from}: {line}", e.data.join(" "), e.target);
            self.world.talk.log.push(format!("t {:8.3}: {line}", self.world.now()));
            self.world.note(line);
            return;
        }
        // T-4a (fighting.md 7a): the tower skeleton hears Connor's state
        // changes itself (it has no script).
        if e.kind == "StateChange" && self.tower_hears(&e, &from) {
            return;
        }
        // characters.md rule 15 (Q156): `$3` who changed, `$4` old, `$5` new.
        if e.kind == "StateChange" {
            let line = if self.world.is_gone(&e.target) {
                "deleted; dropped".to_string()
            } else {
                let mut args = vec!["StateChange"];
                args.extend(e.data.iter().map(String::as_str));
                if self.call_named(&e.target, &args) { "its script ran".to_string() } else { "no object with a script by that name; dropped".to_string() }
            };
            self.world.note(format!("StateChange {} to {}{from}: {line}", e.data.join(" "), e.target));
            return;
        }
        // clicking.md rule 21: reserved cue numbers.
        if e.kind == "KQCueEvent" && !self.world.is_gone(&e.target) {
            match e.data.first().map(String::as_str) {
                Some(CUE_END_LOOP) => {
                    let m = e.data.get(2).cloned().unwrap_or_default();
                    self.world.note(format!("KQCueEvent {CUE_END_LOOP} to {}{from}: EndLoop {m}", e.target));
                    if !self.call_named(&e.target, &["EndLoop", &m]) {
                        self.world.note(format!("{}: no object with a script by that name; EndLoop dropped", e.target));
                    }
                    return;
                }
                Some(CUE_PROJECTILE) => {
                    let n2 = e.data.get(1).and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
                    self.world.launch_object_projectile(&e.target, n2, &format!("KQCueEvent {CUE_PROJECTILE}{from}"));
                    // ranged-weapons.md rule 34 (Q200 a): falls through so the object's script receives `Cue 500 ...`.
                }
                _ => {}
            }
        }
        if let Some(i) = self.world.trap_index(&e.target) {
            let was = std::mem::replace(&mut self.world.in_trap, true);
            if e.kind == TRAP_LOOKUP {
                // traps.md rule 15a (D-9a).
                let t = &self.world.traps[i].settings;
                if t.lookup_call && t.script.is_some() {
                    self.world.note(format!("trap {}: lookup notice{from}: lookupCall=1: Lookup (traps.md rule 15a)", e.target));
                    self.call_trap(i, &["Lookup"]);
                } else {
                    self.world.note(format!("trap {}: lookup notice{from}: {}; nothing", e.target, if t.lookup_call { "no script" } else { "no lookupCall" }));
                }
            } else if e.kind == "KQCueEvent" {
                // traps.md "Spirit traps" (D-9b): Cue 1 a spirit is passing,
                // Cue 0 it has left; Cue 2 also counts as left (the user's
                // choice 2026-10-31: the data never sends 0).
                if let Some(damage) = self.world.traps[i].settings.spirit_damage {
                    let cue = e.data.first().map(String::as_str).unwrap_or("");
                    let t = &mut self.world.traps[i];
                    let connor_in = t.inside.iter().any(|n| n.eq_ignore_ascii_case(CONNOR));
                    match cue {
                        "1" => {
                            t.spirit_here = true;
                            self.world.note(format!("spirit trap {}: Cue 1: a spirit is passing; Connor inside: {connor_in}", e.target));
                            if connor_in {
                                self.world.spirit_drain(&e.target, damage, "a spirit came while Connor is inside");
                            }
                        }
                        "0" | "2" => {
                            t.spirit_here = false;
                            let ours = if cue == "2" { " (Cue 2 counted as left: the user's choice, not the original)" } else { "" };
                            self.world.note(format!("spirit trap {}: Cue {cue}: the spirit has left{ours}", e.target));
                        }
                        _ => self.world.note(format!("spirit trap {}: Cue {cue}: not a spirit cue; nothing", e.target)),
                    }
                }
                // traps.md rule 14, as doors (rule 23).
                let args = cue_args(&e.data);
                self.world.note(format!("KQCueEvent {} to trap {}{from}", e.data.join(" "), e.target));
                let refs: Vec<&str> = args.iter().map(String::as_str).collect();
                self.call_trap(i, &refs);
            } else {
                self.world.note(format!("event {} {} to trap {}{from}: not handled for traps", e.kind, e.data.join(" "), e.target));
            }
            self.world.in_trap = was;
            return;
        }
        if self.world.is_gone(&e.target) {
            self.world.note(format!("event {} {} to {}{from}: deleted; dropped", e.kind, e.data.join(" "), e.target));
            return;
        }
        if self.world.loading.contains(&e.target.to_ascii_lowercase()) {
            self.world.note(format!("event {} {} to {}{from}: loaded by loadKQ, handed over after this update: held until then (objects.md \"Where a world's objects come from\" rule 6)", e.kind, e.data.join(" "), e.target));
            self.world.held_for_load.push(e);
            return;
        }
        if e.kind == "KQStatsChangeRequestEvent" {
            self.stats_change(&e, &from);
            return;
        }
        if e.kind == "KQAttackEvent" {
            self.attack_event(&e, &from);
            return;
        }
        // emitters.md "KQPuzzleCommand" (Batch 6): controls a KQTerrainAnimator step-by-step.
        if e.kind == "KQPuzzleCommand" {
            let cmd = e.data.first().map(|s| number_value(s) as i32).unwrap_or(0);
            let at = format!("KQPuzzleCommand {cmd} to {}{from}", e.target);
            self.world.note(format!("{at}: handed to ground animators (emitters.md \"KQPuzzleCommand\")"));
            self.world.requests.push(Request::GroundAnimPuzzle {
                name: e.target,
                cmd,
                at,
            });
            return;
        }
        // fighting.md 7c (Batch 6): Cue 300 from dl_cut/dr_cut.kqs on KQDragonHead.
        if e.kind == "KQCueEvent" && e.data.first().map(String::as_str) == Some(CUE_HEARD_END) {
            if let Some(j) = self.world.character_index(&e.target).filter(|&j| {
                self.world.anims[j].character.as_deref().is_some_and(|c| c.dragon_head.is_some())
            }) {
                let now = self.world.now();
                self.world.dragon_head_cut_ended(j, now);
                self.flush_calls();
                return;
            }
        }
        // fighting.md 7a (Q195, U-2): the end of a camera flight sends
        // Cue 201 to Connor; unless he is in a Tile state he passes it on
        // to every object on his state-change list.
        if e.kind == "KQCueEvent" && e.target.eq_ignore_ascii_case(CONNOR) && e.data.first().map(String::as_str) == Some(crate::tower_skeleton::CUE_REAL_ALARM) {
            let tile = self.world.connor_state == Some(crate::character::state_number::TILE);
            let to: Vec<String> = self.world.notify.get("connor").cloned().unwrap_or_default().into_iter().filter(|r| !r.eq_ignore_ascii_case(CONNOR)).collect();
            if tile {
                self.world.note(format!("KQCueEvent 201 to Connor{from}: he is in a Tile state: not passed on (fighting.md 7a)"));
            } else {
                self.world.note(format!("KQCueEvent 201 to Connor{from}: passed on to his state-change list: {} (fighting.md 7a)", if to.is_empty() { "nobody".to_string() } else { to.join(", ") }));
                let now = self.world.now();
                for r in to {
                    self.world.queue.send(now, 0.0, &r, "KQCueEvent", &e.data, "Connor passes Cue 201 on");
                }
            }
            return;
        }
        // T-3 (fighting.md 7a "Dying"): Cue 50 during its fall.
        if e.kind == "KQCueEvent" && e.data.first().map(String::as_str) == Some(crate::tower_skeleton::CUE_FALL) {
            if let Some(j) = self.world.anims.iter().position(|a| a.player.name.eq_ignore_ascii_case(&e.target) && a.character.as_deref().and_then(|c| c.tower.as_ref()).is_some_and(|t| t.fall.is_some())) {
                self.tower_cue50(j, &from);
                return;
            }
        }
        // fighting.md 7a (T-1; U-2, Q195): Cue 201 after its greeting:
        // the camera follows Connor, controls and first person back, its
        // real alarm radius; its line if Connor is invisible.
        if e.kind == "KQCueEvent" && e.data.first().map(String::as_str) == Some(crate::tower_skeleton::CUE_REAL_ALARM) {
            if let Some(j) = self.world.character_index(&e.target) {
                if self.world.anims[j].character.as_deref().is_some_and(|c| c.tower.is_some()) {
                    self.tower_cue201(j, &from);
                    return;
                }
            }
        }
        // pushing.md rule 12c (B4-3): KQBoulder pauses on Cue 50 sent 0.5 s after add.
        if e.kind == "KQCueEvent" && e.data.first().map(String::as_str) == Some("50") {
            if let Some(i) = self.world.anim_index(&e.target).filter(|&i| !self.world.anims[i].gone && self.world.anims[i].boulder.is_some()) {
                let name = self.world.anims[i].player.name.clone();
                if let Some(b) = self.world.anims[i].boulder.as_mut() {
                    b.forced_active = false;
                    b.frozen = true;
                }
                self.world.frozen.insert(name.to_ascii_lowercase());
                self.world.requests.push(Request::MakeActive {
                    name: name.clone(),
                    on: false,
                    at: format!("KQCueEvent 50{from}"),
                });
                self.world.note(format!(
                    "KQCueEvent 50 to KQBoulder {name}{from}: forced active cleared, animation frozen (pushing.md rule 12c)"
                ));
                return;
            }
        }
        if self.deliver_lava_tile(&e, &from) {
            return;
        }
        // objects.md "Loops that move the whole object" rule 3 (batch 2,
        // D-1): on an object it is a `move` with the same flag bits; only
        // 7 numbers are read after the flags (the 8th is ignored). Also
        // handles `KQMoveEvent` targeting `Connor` (`tiletps.cs`/`tiletpn.cs`)
        // or `KQCamera` by forwarding to `move_command`.
        if e.kind == "KQMoveEvent" {
            let is_actor = !e.target.eq_ignore_ascii_case(CONNOR) && !e.target.eq_ignore_ascii_case("KQCamera");
            if is_actor {
                // Q176 (answered; I-2 not built, the user's choice
                // 2026-10-31): in the original a relative move from the
                // object's own cue nearly cancels its loop's leftover (the
                // death-hall stones keep +0.011 a cycle, about 18 units an
                // hour). We draw a loop's pose from its phase, so there is no
                // leftover and the stones stay level; the move is not applied.
                let own_cue = e.from.eq_ignore_ascii_case(&format!("a cue of {}", e.target));
                if own_cue && e.data.first().is_some_and(|f| number_value(f) as u32 & 1 != 0) {
                    self.world.note(format!("KQMoveEvent {} to {}{from}: a relative move from its own loop's cue: not applied, our loops leave no leftover (stand-in, Q176)", e.data.join(" "), e.target));
                    return;
                }
            }
            let mut words = vec!["move".to_string(), e.target.clone()];
            words.extend(e.data.iter().take(7).cloned());
            let at = format!("KQMoveEvent{from}");
            self.world.move_command(&words, &at);
            return;
        }
        // anim-scripts.md rules 4-5: Connor takes the request as every
        // animated object does; his walker is the viewer's.
        if e.kind == "KQAnimPlayEvent" && e.target.eq_ignore_ascii_case(CONNOR) {
            let movement = e.data.first().cloned().unwrap_or_default();
            self.world.note(format!("KQAnimPlayEvent {movement} to Connor{from}: handed to his walker (anim-scripts.md rules 4-5)"));
            self.world.requests.push(Request::ConnorAnim { movement, at: format!("KQAnimPlayEvent{from}") });
            return;
        }
        // anim-scripts.md rule 4 for the other animated objects (3i-4).
        if let Some(i) = self.world.anim_index(&e.target).filter(|_| e.kind == "KQAnimPlayEvent") {
            self.world.start_up_character(i, &format!("KQAnimPlayEvent {}", e.data.join(" ")));
            let line = anim_request(&mut self.world.anims[i].player, &e.data, &format!("object {}", e.target), &from);
            self.world.note(line);
            return;
        }
        // A cue to a character (or another animated object) with a script:
        // its own script gets `Cue …`, as for objects (anim-scripts.md
        // rule 37: the ravens' `Cue 10`; Daventry's Shadow gets `Cue 10`
        // from `sdwtrap1.cs`).
        if e.kind == "KQCueEvent" && self.world.anim_index(&e.target).is_some_and(|i| self.world.anims[i].script.is_some()) {
            let args = cue_args(&e.data);
            self.world.note(format!("KQCueEvent {} to {}{from}", e.data.join(" "), e.target));
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            self.call_named(&e.target, &refs);
            return;
        }
        if let Some(i) = self.world.clickables.iter().position(|c| c.script.is_some() && c.name.eq_ignore_ascii_case(&e.target)) {
            if e.kind == "KQCueEvent" {
                let args = cue_args(&e.data);
                self.world.note(format!("KQCueEvent {} to {}{from}", e.data.join(" "), e.target));
                let refs: Vec<&str> = args.iter().map(String::as_str).collect();
                self.call_clickable(i, &refs);
            } else {
                // Their animation belongs to the viewer's anim_view (3f).
                self.world.note(format!("event {} {} to {}{from}: not handled for this object (its animation isn't run here yet)", e.kind, e.data.join(" "), e.target));
            }
            return;
        }
        if let Some(i) = self.world.object_index(&e.target) {
            match e.kind.as_str() {
                "KQAnimPlayEvent" => {
                    let line = anim_request(&mut self.world.objects[i].player, &e.data, &format!("object {}", e.target), &from);
                    self.world.note(line);
                }
                "KQCueEvent" => {
                    let args = cue_args(&e.data);
                    self.world.note(format!("KQCueEvent {} to object {}{from}", e.data.join(" "), e.target));
                    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
                    self.call_object(i, &refs);
                }
                other => self.world.note(format!("event {other} {} to object {}{from}: not handled for scripted objects", e.data.join(" "), e.target)),
            }
            return;
        }
        if let Some(i) = self.world.chest_index(&e.target) {
            if e.kind == "KQCueEvent" {
                let args = cue_args(&e.data);
                self.world.note(format!("KQCueEvent {} to chest {}{from}", e.data.join(" "), e.target));
                let refs: Vec<&str> = args.iter().map(String::as_str).collect();
                self.call_chest(i, &refs);
            } else if e.kind == "KQAnimPlayEvent" {
                // anim-scripts.md rule 4: chests are ordinary animated objects.
                let line = anim_request(&mut self.world.chests[i].chest.player, &e.data, &format!("chest {}", e.target), &from);
                self.world.note(line);
            } else {
                self.world.note(format!("event {} {} to chest {}{from}: not handled for chests (not in chests.md)", e.kind, e.data.join(" "), e.target));
            }
            return;
        }
        let Some(i) = self.world.door_index(&e.target) else {
            let why = if e.kind == "KQStatsChangeRequestEvent" { "stats are M5" } else { "object kind not implemented yet" };
            self.world.note(format!("event {} {} to {}{from}: not handled ({why})", e.kind, e.data.join(" "), e.target));
            return;
        };
        match e.kind.as_str() {
            "KQDoorEvent" => {
                let value = match e.data.first() {
                    None => None,
                    Some(v) => match v.parse::<i64>() {
                        Ok(n) => Some(n),
                        Err(_) => {
                            self.world.note(format!("KQDoorEvent value '{v}' is not a whole number; counts as no number (toggle)"));
                            None
                        }
                    },
                };
                let door = &mut self.world.doors[i].door;
                let (before, note) = door.door_event(value);
                let (after, name) = (door.state, door.name.clone());
                self.world.note(format!(
                    "KQDoorEvent {} to {name}{from}: state {} -> {}: {note}",
                    value.map_or("(no number)".to_string(), |v| v.to_string()),
                    before.name(),
                    after.name()
                ));
            }
            "KQAnimPlayEvent" => {
                // anim-scripts.md rule 4 (doors.md rule 6: the state stays).
                let door = &mut self.world.doors[i].door;
                let what = format!("door {} (state {})", door.name, door.state.name());
                let line = anim_request(&mut door.player, &e.data, &what, &from);
                self.world.note(line);
            }
            "KQCueEvent" => {
                // Rule 23: Cue, $3, $4, and $5 only if non-zero.
                let args = cue_args(&e.data);
                self.world.note(format!("KQCueEvent {} to {}{from}", e.data.join(" "), e.target));
                let refs: Vec<&str> = args.iter().map(String::as_str).collect();
                self.call_door(i, &refs);
            }
            other => self.world.note(format!("event {other} {} to {}{from}: not handled for doors", e.data.join(" "), e.target)),
        }
    }

    /// Advances queued help popups for this update (`interface.md` rules 53–58).
    pub fn tick_help(&mut self, hands_off: bool, wait_or_move: bool) {
        let now = self.world.now();
        let speaking = self.world.talk.is_talking(crate::talk::CONNOR);
        let portal = self.world.portal_asking();
        let logs = self.world.help.tick(now, hands_off, wait_or_move, speaking, portal);
        for line in logs {
            self.world.note(line);
        }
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

#[cfg(test)]
mod tests {
    #[test]
    fn camera_numbers_are_read_as_c_atof() {
        // camera.md rule 4b (Q180).
        for (w, v) in [("-.6", -0.6), ("5.", 5.0), (".5", 0.5), ("  12abc", 12.0), ("abc", 0.0), ("-", 0.0), ("1e3", 1000.0), ("2e", 2.0), ("+7", 7.0), ("1.5e-1x", 0.15)] {
            assert!((c_atof(w) - v).abs() < 1e-9, "{w}: {}", c_atof(w));
        }
    }

    use super::*;
    use crate::door::{tests::test_door, DoorState};

    /// Made-up scripts in the style of the door scripts (not copies).
    const PLAIN: &str = "if test $2 == ConnorAction\n\tsendEvent 0 $1 KQDoorEvent 1\nendif\n";
    const FRONT: &str = "if test $2 == ConnorAction\n  if test $Front::Entered == 0\n    KQMonster::speak Connor $1 1000 11 14 10 1 0\n    set Front::Entered 1\n  endif\n  sendEvent 0 $1 KQDoorEvent 1\nelse if test $2 == Open\n  echo opened $1\nendif\nendif\n";
    const KEY: &str = "if test $2 == ConnorAction\n if test $4 == do\n  echo locked\n else if test $4 == INVITEM_Crystal\n  deleteObject $3\n  sendEvent 0 $1 KQDoorEvent 0\n  KQObject::collisionType $1 -32\n endif\n endif\nendif\n";
    const SWITCH: &str = "if test $3 == do\n if test $Sw::On == true\n  sendEvent 0 $1 KQDoorEvent 1\n  set Sw::On false\n else\n  sendEvent 0 $1 KQDoorEvent 2\n  set Sw::On true\n endif\nendif\n";
    const CUE: &str = "if test $2 == ConnorAction\n sendEvent .07 $1 KQCueEvent 1 0\nelse if test $2 == Cue\n echo cue $3 $4\nendif\nendif\n";

    fn door_box() -> Option<([f32; 3], [f32; 3])> {
        Some(([-630.0, -190.0, 0.0], [600.0, -60.0, 1730.0]))
    }

    pub(super) fn active(script: &'static str, vars: &[(&str, &str)]) -> Active {
        let mut d = ActiveDoor {
            door: test_door(None),
            script: Some("door.cs".into()),
            bounds: door_box(),
            collision_type: 0x5021,
            collision_mask: 0,
            accepts_inventory: Some("crystal".into()),
            accept_all_items: false,
            too_far_away_action: 0,
            do_not_point_at: false,
            gone: false,
        };
        d.door.player.base = Placement::at([0.0; 3]);
        let mut v = Vars::default();
        for (k, val) in vars {
            v.set(k, val.to_string());
        }
        let mut a = Active::new(v, vec![d], vec![], ["Connor".to_string()], [("door.cs".to_string(), script.as_bytes().to_vec())]);
        a.world.items = crate::item::tests::items();
        a
    }

    #[test]
    fn set_script_gives_the_new_script_init_at_once_and_none_calls_nothing() {
        // anim-scripts.md rule 33 (Q154).
        let mut d = active("", &[]).world.doors.remove(0);
        d.script = Some("door.cs".into());
        let name = d.door.name.clone();
        let scripts = [
            ("door.cs".to_string(), b"if test $2 == Init
 set D::init $1
endif
".to_vec()),
            ("new.cs".to_string(), b"if test $2 == Init
 set N::init $1
endif
".to_vec()),
            ("cmd.cs".to_string(), format!("KQObject::setScript {name} new.cs
set After $N::init
").into_bytes()),
            ("off.cs".to_string(), format!("KQObject::setScript {name} none
KQObject::setScript nobody new.cs
").into_bytes()),
        ];
        let mut a = Active::new(Vars::default(), vec![d], vec![], ["Connor".to_string()], scripts);
        a.start();
        assert_eq!(a.scripts.vars.get("D::init"), Some(name.as_str()));
        a.scripts.call("cmd.cs", &[], &mut a.world);
        // Inside the command: the next line already sees it.
        assert_eq!(a.scripts.vars.get("After"), Some(name.as_str()));
        assert_eq!(a.world.doors[0].script.as_deref(), Some("new.cs"));
        a.scripts.vars.set("N::init", "x".into());
        a.scripts.call("off.cs", &[], &mut a.world);
        assert_eq!((a.world.doors[0].script.as_deref(), a.scripts.vars.get("N::init")), (None, Some("x")));
    }

    #[test]
    fn set_accepts_adds_to_what_the_door_takes() {
        let mut a = active(KEY, &[]);
        a.start();
        let coins = Item { object: "coins.1".into(), kind: "INVITEM_SilverCoins".into() };
        assert_eq!(a.click("Condoor", NEAR, 2350.0, Some(&coins)), ClickResult::Refused);
        a.world.sources.insert("s.cs".into(), b"KQObject::setAccepts Condoor silverCoins,LadyBell\nset R $Console::Return\nKQObject::setAccepts nobody all\n".to_vec());
        a.scripts.call("s.cs", &[], &mut a.world);
        assert_eq!(a.scripts.vars.get("R"), Some("0"));
        assert!(matches!(a.click("Condoor", NEAR, 2350.0, Some(&coins)), ClickResult::Script(_)));
        // The crystal from its file is still accepted (setAccepts adds).
        let crystal = Item { object: "c.1".into(), kind: "INVITEM_Crystal".into() };
        assert!(matches!(a.click("Condoor", NEAR, 2350.0, Some(&crystal)), ClickResult::Script(_)));
        let log = a.take_log().join("\n");
        assert!(log.contains("Condoor accepts INVITEM_Crystal"), "{log}");
        assert!(log.contains("now accepts INVITEM_Crystal,INVITEM_SilverCoins; skipped unknown [\"LadyBell\"]"), "{log}");
        assert!(log.contains("ERROR KQObject::setAccepts: unknown object"), "{log}");
    }

    /// Connor 1,000 in front of the door (in reach).
    const NEAR: [f32; 3] = [0.0, -1190.0, 0.0];
    const FAR: [f32; 3] = [0.0, -6000.0, 0.0];

    fn state(a: &Active) -> DoorState {
        a.world.doors[0].door.state
    }

    #[test]
    fn click_in_reach_opens_for_15_updates_then_open_and_a_second_click_keeps_it_open() {
        let mut a = active(FRONT, &[("Front::Entered", "0")]);
        let r = a.click("condoor", NEAR, 2350.0, None);
        assert_eq!(r, ClickResult::Script(vec!["Condoor".into(), "ConnorAction".into(), "do".into(), "do".into()]));
        assert_eq!(a.scripts.vars.get("Front::Entered"), Some("1"));
        // The event (delay 0) is handled in the same update.
        a.update();
        assert_eq!(state(&a), DoorState::Opening);
        let mut opening = 1;
        while state(&a) == DoorState::Opening {
            a.update();
            opening += 1;
        }
        assert_eq!((opening, state(&a)), (16, DoorState::Opened), "started in update 1, moved in 2..16");
        let log = a.take_log().join("\n");
        assert!(log.contains("KQDoorEvent 1 to Condoor"), "{log}");
        assert!(log.contains("script door.cs Condoor Open") && log.contains("echo opened Condoor"), "{log}");
        assert!(log.contains("cue 'playsound door4.aud' fires (sound started)"), "{log}");
        // sound.md rule 35: a placed one-shot at the door, 5,000 / 25,000.
        let door_at = a.world.doors[0].door.player.base.position;
        assert_eq!(a.world.sounds, [Start::placed_one_shot("door4.aud", door_at, "door Condoor cue".into())]);
        // Second click: script runs, event ignored, door stays open.
        a.click("Condoor", NEAR, 2350.0, None);
        a.update();
        assert_eq!(state(&a), DoorState::Opened);
        assert!(a.take_log().join("\n").contains("open: ignored while opened"));
    }

    /// Made-up door script that writes down every call.
    const LISTEN: &str = "if test $2 == Init\n getEndLoop $1 $1 1\nendif\nif test $2 == ConnorAction\n sendEvent 0 $1 KQDoorEvent 1\nendif\nif test $2 == Open\n set D::Open yes\nendif\nif test $2 == EndLoop\n set D::End $3\nendif\nif test $2 == Cue\n set D::Cue $3 $4 $5\nendif\n";

    #[test]
    fn a_door_gets_end_loop_after_open_and_get_end_loop_relays() {
        let mut a = active(LISTEN, &[]);
        a.start();
        a.click("Condoor", NEAR, 2350.0, None);
        while state(&a) != DoorState::Opened {
            a.update();
        }
        // Open at once; EndLoop and the listener's cue go through the queue,
        // handled in the same update before drawing (anim-scripts.md rule 8,
        // Q119).
        assert_eq!(a.scripts.vars.get("D::Open"), Some("yes"));
        assert_eq!(a.scripts.vars.get("D::End"), Some("open"), "clicking.md rule 21: doors get EndLoop too");
        assert_eq!(a.scripts.vars.get("D::Cue"), Some("300 0 open"), "getEndLoop: Cue 300 0 <movement>");
        // getEndLoop ... 0 stops it; the door's own EndLoop stays.
        a.world.sources.insert("stop.cs".into(), b"getEndLoop Condoor Condoor 0\ngetEndLoop Condoor nobody 1\nset R $Console::Return\nsendEvent 0 Condoor KQCueEvent 500 0\nsendEvent 0 Condoor KQDoorEvent 0\n".to_vec());
        a.scripts.call("stop.cs", &[], &mut a.world);
        assert_eq!(a.scripts.vars.get("R"), Some("1"), "unknown object");
        a.scripts.vars.set("D::End", String::new());
        a.scripts.vars.set("D::Cue", String::new());
        for _ in 0..20 {
            a.update();
        }
        assert_eq!(state(&a), DoorState::Closed);
        assert_eq!(a.scripts.vars.get("D::End"), Some("close"));
        assert_eq!(a.scripts.vars.get("D::Cue"), Some("500 0"), "no EndLoop relay after getEndLoop 0, while cue 500 falls through (Q200 a)");
        let log = a.take_log().join("\n");
        assert!(log.contains("KQCueEvent 500 0 to Condoor"), "{log}");
    }

    #[test]
    fn a_switched_off_collider_is_not_clicked_and_scripts_ask_for_the_reference_point() {
        let mut a = active(PLAIN, &[]);
        assert!(a.switch_collider("condoor", false));
        assert!(!a.switch_collider("Condoor", false), "no change");
        assert_eq!(a.pick([0.0, -5000.0, 1000.0], [0.0, 1.0, 0.0]), None);
        assert_eq!(a.click("Condoor", NEAR, 2350.0, None), ClickResult::Nothing);
        assert!(a.switch_collider("Condoor", true));
        assert!(a.pick([0.0, -5000.0, 1000.0], [0.0, 1.0, 0.0]).is_some());
        a.world.sources.insert("c.cs".into(), b"setActiveCamera 1\nmakeActive Condoor 1\nmakeActive nobody 1\nset R $Console::Return\nsetActiveCamera\nsetActiveCamera 0\n".to_vec());
        a.scripts.call("c.cs", &[], &mut a.world);
        assert_eq!(a.scripts.vars.get("R"), Some("1"), "unknown object");
        let r: Vec<String> = a.world.requests.iter().map(|r| format!("{r:?}")).collect();
        assert_eq!(r.len(), 3, "{r:?}");
        assert!(matches!(&a.world.requests[0], Request::ActiveCamera { camera: true, .. }));
        assert!(matches!(&a.world.requests[1], Request::MakeActive { name, on: true, .. } if name == "Condoor"));
        assert!(matches!(&a.world.requests[2], Request::ActiveCamera { camera: false, .. }));
        assert!(a.take_log().join("\n").contains("usage: setActiveCamera"));
    }

    #[test]
    fn too_far_sends_nothing() {
        let mut a = active(PLAIN, &[]);
        assert_eq!(a.click("Condoor", FAR, 2350.0, None), ClickResult::TooFar);
        a.update();
        assert_eq!(state(&a), DoorState::Closed);
        assert!(a.world.queue.is_empty());
        // With tooFarAwayAction set the script gets TooFar TooFar.
        a.world.doors[0].too_far_away_action = 1;
        let r = a.click("Condoor", FAR, 2350.0, None);
        assert_eq!(r, ClickResult::Script(vec!["Condoor".into(), "ConnorAction".into(), "TooFar".into(), "TooFar".into()]));
    }

    #[test]
    fn an_accepted_item_unlocks_and_makes_the_door_unclickable() {
        let mut a = active(KEY, &[]);
        let wrong = Item { object: "bread.1".into(), kind: "INVITEM_Bread".into() };
        assert_eq!(a.click("Condoor", NEAR, 2350.0, Some(&wrong)), ClickResult::Refused);
        let key = Item { object: "key.1".into(), kind: "INVITEM_Crystal".into() };
        a.click("Condoor", NEAR, 2350.0, Some(&key));
        a.update();
        assert_eq!(state(&a), DoorState::Opening, "KQDoorEvent 0 toggles a closed door open");
        assert_eq!(a.world.doors[0].collision_type, 0x5001);
        assert_eq!(a.click("Condoor", NEAR, 2350.0, None), ClickResult::Nothing, "-32: no longer clickable");
        assert_eq!(a.pick([0.0, -5000.0, 1000.0], [0.0, 1.0, 0.0]), None);
        let log = a.take_log().join("\n");
        // key.1 is only the test's hand item, not an object: clicking.md rule 22's error line.
        assert!(log.contains("deleteObject: Object \"key.1\" doesn't exist"), "{log}");
    }

    #[test]
    fn a_switch_clicked_while_moving_gets_out_of_step() {
        // The edge case of doors.md: the variable flips on every click.
        let mut a = active(SWITCH, &[("Sw::On", "true")]);
        a.click("Condoor", NEAR, 2350.0, None);
        a.update();
        a.update();
        // Second click while it opens: the script asks to close (2), which
        // a moving door ignores, but the variable flips back to true.
        a.click("Condoor", NEAR, 2350.0, None);
        a.update();
        assert_eq!((state(&a), a.scripts.vars.get("Sw::On")), (DoorState::Opening, Some("true")));
        for _ in 0..20 {
            a.update();
        }
        // Opened, while the variable says "on" (as before the first click).
        assert_eq!((state(&a), a.scripts.vars.get("Sw::On")), (DoorState::Opened, Some("true")));
    }

    #[test]
    fn a_cue_event_reaches_the_script_two_updates_later() {
        let mut a = active(CUE, &[]);
        a.click("Condoor", NEAR, 2350.0, None);
        a.update();
        a.update();
        assert!(!a.take_log().join("\n").contains("echo cue"));
        a.update();
        let log = a.take_log().join("\n");
        assert!(log.contains("script door.cs Condoor Cue 1 0") && log.contains("echo cue 1 0"), "{log}");
    }

    #[test]
    fn unknown_objects_and_event_types_are_not_sent() {
        let mut a = active("sendEvent 0 nobody KQDoorEvent 1\nsendEvent 0 $1 KQFlyEvent\nsendEvent 0 $1\nsendEvent 0 Connor KQStatsChangeRequestEvent 0 0 0 0 25\n", &[]);
        a.click("Condoor", NEAR, 2350.0, None);
        assert_eq!(a.world.queue.len(), 1);
        a.update();
        let log = a.take_log().join("\n");
        assert!(log.contains("unknown object 'nobody'") && log.contains("'KQFlyEvent' unknown") && log.contains("usage: sendEvent"), "{log}");
        assert!(log.contains("KQStatsChangeRequestEvent 0 0 0 0 25 to Connor") && log.contains("Connor's stats unknown"), "{log}");
    }

    #[test]
    fn the_open_door_box_stands_out_of_the_doorway() {
        let mut a = active(PLAIN, &[]);
        let closed = a.world.doors[0].collider().unwrap();
        a.click("Condoor", NEAR, 2350.0, None);
        for _ in 0..20 {
            a.update();
        }
        let open = a.world.doors[0].collider().unwrap();
        // The middle of the doorway (own (0, -125, 900) when closed) is
        // inside the closed box and outside the open one.
        let middle = closed.placement.to_world([0.0, -125.0, 900.0]);
        let inside = |c: &BoxCollider| distance_to_box(middle, &c.placement, c.min, c.max) == 0.0;
        assert!(inside(&closed) && !inside(&open));
        // The pick ray finds the door when closed.
        assert_eq!(
            Active::pick(&active(PLAIN, &[]), [0.0, -5000.0, 900.0], [0.0, 1.0, 0.0]).map(|(n, t)| (n, t.round())),
            Some(("Condoor".to_string(), 4810.0))
        );
    }

    /// A made-up trap script in the style of `clifTrap.cs` (not a copy):
    /// on its first On it cues itself and switches itself off for Connor.
    const TRAP: &str = "if test $2 == Init\n set T::Init 1\nelse if test $2 == On\n set T::Who $3\n sendEvent 0 $1 KQCueEvent 10 0\n KQObject::collision $1 -4\nelse if test $2 == Off\n set T::Out $3\nelse if test $2 == Cue\n echo cue $3\nendif\nendif\nendif\nendif\n";

    fn with_trap(script: &'static str) -> Active {
        use crate::trap::TrapSettings;
        let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], [("trap.cs".to_string(), script.as_bytes().to_vec())]);
        a.add_traps([Trap::new(TrapSettings {
            name: "clifTrap".into(),
            position: [0.0; 3],
            min: [-500.0, -500.0, 0.0],
            max: [500.0, 500.0, 1000.0],
            script: Some("trap.cs".into()),
            mask: 4,
            trap_type: 0,
            inner_percent: None,
            lookup_call: false,
            spirit_damage: None,
        })]);
        a.start();
        a
    }

    #[test]
    fn a_watched_state_change_reaches_the_recipient_with_old_and_new() {
        // characters.md rules 14-17 (Q156): sdwtrap1.cs waits for $4 == 32.
        let mut a = with_trap("if test $2 == StateChange
 set L::seen $3 $4 $5
 if test $4 == 32
  set L::swapped 1
 endif
endif
");
        a.world.connor_state = Some(2);
        a.update();
        assert_eq!(a.scripts.vars.get("L::seen"), None, "not registered yet");
        a.world.state_change_notify(&["KQMonster::stateChangeNotify".into(), "clifTrap".into(), "Connor".into()], "t");
        a.world.connor_state = Some(32);
        a.update();
        assert_eq!(a.scripts.vars.get("L::seen"), Some("Connor 2 32"));
        assert_eq!(a.scripts.vars.get("L::swapped"), None);
        a.update();
        assert_eq!(a.scripts.vars.get("L::seen"), Some("Connor 2 32"), "no change, no message");
        a.world.connor_state = Some(2);
        a.update();
        assert_eq!(a.scripts.vars.get("L::seen"), Some("Connor 32 2"));
        assert_eq!(a.scripts.vars.get("L::swapped"), Some("1"));
        let log = a.take_log().join("
");
        assert!(log.contains("StateChange Connor 32 2 to clifTrap (sent by Connor's state change): its script ran"), "{log}");
    }

    #[test]
    fn load_object_makes_a_still_object_that_can_be_deleted() {
        // anim-scripts.md rule 34 (Q157): sprgnbow.cs's corpse.
        let mut a = with_trap("");
        a.test_command("loadObject deadsprg sp_cadth.kqs 224700 183000 8345 0 0 -1.57", "t");
        let c = a.world.corpses.last().unwrap().clone();
        assert_eq!((c.name.as_str(), c.shape.as_str(), c.position, c.loaded), ("deadsprg", "sp_cadth.kqs", [224700.0, 183000.0, 8345.0], true));
        assert_eq!(c.rotation, kq8_data::objects::rotation([0.0, 0.0, -1.57]));
        assert_eq!(c.drawn_name(), "deadsprg");
        // Missing numbers are 0; `@` gives an automatic name.
        a.test_command("loadObject @ rok.kqs 5", "t");
        let c = a.world.corpses.last().unwrap();
        assert!(c.name.starts_with("NoName") && c.position == [5.0, 0.0, 0.0], "{c:?}");
        // Other files make nothing.
        let n = a.world.corpses.len();
        a.test_command("loadObject hut hut.dig", "t");
        a.test_command("loadObject x x.kq", "t");
        assert_eq!(a.world.corpses.len(), n);
        // apothgnm.cs deletes its `mortar` later.
        a.world.requests.clear();
        a.test_command("deleteObject deadsprg", "t");
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::Delete { name, .. } if name == "deadsprg")), "{:?}", a.world.requests);
    }

    #[test]
    fn random_gives_whole_numbers_with_the_ends_half_as_often() {
        // anim-scripts.md rule 36 (Q158 b).
        let mut a = with_trap("");
        let mut counts = [0u32; 6];
        for _ in 0..12000 {
            let r: i64 = a.test_command("random 0 5", "t").unwrap().parse().unwrap();
            counts[r as usize] += 1;
        }
        assert!(counts[0] > 1000 && counts[0] < 1400 && counts[5] > 1000 && counts[5] < 1400, "{counts:?}");
        assert!(counts[1..5].iter().all(|&c| c > 2100 && c < 2700), "{counts:?}");
        for _ in 0..200 {
            let r: i64 = a.test_command("random 3.9 4.7", "t").unwrap().parse().unwrap();
            assert_eq!(r, 3 + (r - 3), "whole numbers");
            assert!((3..=4).contains(&r));
            let r: i64 = a.test_command("random", "t").unwrap().parse().unwrap();
            assert!((0..=100).contains(&r));
        }
    }

    #[test]
    fn a_send_event_cue_with_at_goes_to_the_object_playing_it_now() {
        // anim-scripts.md rule 35 (Q158 a): raven.anm's cue at 0.0.
        let mut a = with_trap("if test $2 == Cue
 set T::cue $3 $4
endif
");
        let line = a.world.cue_event("clifTrap", "sendEvent @ KQCueEvent 10 0").unwrap();
        assert!(line.contains("queued for now"), "{line}");
        a.update();
        assert_eq!(a.scripts.vars.get("T::cue"), Some("10 0"));
        assert_eq!(a.world.cue_event("clifTrap", "playsound x.wav"), None);
        assert!(a.world.cue_event("clifTrap", "sendEvent nobody KQCueEvent 1").unwrap().contains("unknown object"));
    }

    fn connor_at(a: &mut Active, x: f32) -> Vec<String> {
        let balls = crate::collide::BallStack::from_box([-200.0, -200.0, 0.0], [200.0, 200.0, 1300.0]);
        let p = [x, 0.0, 0.0];
        let v = Visitor { name: "Connor", collision_type: CONNOR_TYPE, from: p, position: p, min: [-200.0, -200.0, 0.0], max: [200.0, 200.0, 1300.0], balls: &balls };
        a.connor_moved(&v)
    }

    #[test]
    fn a_trap_loaded_while_playing_works_only_from_its_load_kq() {
        // objects.md rule 6, traps.md rules 1, 2: `ax.cs` loads
        // `henchtp.kq` when Connor takes the axe; its box counts from then.
        use crate::trap::TrapSettings;
        let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], [("trap.cs".to_string(), TRAP.as_bytes().to_vec())]);
        let settings = TrapSettings { name: "Henchtp".into(), position: [0.0; 3], min: [-500.0, -500.0, 0.0], max: [500.0, 500.0, 500.0], script: Some("trap.cs".into()), mask: 4, trap_type: 0, inner_percent: None, lookup_call: false, spirit_damage: None };
        a.add_traps([Trap { gone: true, ..Trap::new(settings) }]);
        a.set_dormant([("henchtp.kq".to_string(), "Henchtp".to_string(), Some("trap.cs".to_string()))]);
        a.start();
        assert_eq!(a.scripts.vars.get("T::Init"), None, "no Init before its loadKQ");
        assert!(connor_at(&mut a, 0.0).is_empty(), "switched off: Connor walks through");
        connor_at(&mut a, 5000.0);
        assert_eq!(a.test_command("loadKQ henchtp.kq", "t").as_deref(), Some("0"));
        assert!(!a.world.traps[0].gone, "its box is in place");
        assert!(a.take_log().join("
").contains("its trap box is in place now"));
        assert_eq!(connor_at(&mut a, 0.0), vec!["Henchtp On Connor".to_string()]);
    }

    #[test]
    fn an_attack_event_hurts_connor_by_the_shared_rule() {
        // connor-collision.md rules 16-17: Dead City's rivrtrap.cs sends 5000.
        let mut a = with_trap("");
        a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 0, 0, 0]), level: 1 });
        a.test_command("sendEvent 0 Connor KQAttackEvent rivrtrap 0 5000 1", "t");
        a.update();
        let c = a.world.connor_stats.unwrap();
        assert!(c.stats.0[0] < 0, "health {}", c.stats.0[0]);
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::ConnorDies { .. })), "{:?}", a.world.requests);
    }

    #[test]
    fn direction_numbers_follow_the_surface_direction() {
        // connor-collision.md rule 9.
        assert_eq!(direction_number([0.0, 0.0, 1.0]), 1);
        assert_eq!(direction_number([0.9, 0.0, 0.1]), 1, "any upward part");
        assert_eq!(direction_number([0.0, 0.3, -0.2]), 6);
        assert_eq!(direction_number([1.0, 0.0, 0.0]), 2);
        assert_eq!(direction_number([0.3, -0.9, 0.0]), 3);
        assert_eq!(direction_number([-1.0, 0.2, 0.0]), 4);
        assert_eq!(direction_number([-0.1, 0.9, 0.0]), 5);
        // x = 0: not bumped to 4 / 6 ("Do not reproduce").
        assert_eq!(direction_number([0.0, -1.0, 0.0]), 3);
    }

    #[test]
    fn connor_collision_runs_once_per_direction_until_0_2_s_without_touch() {
        // connor-collision.md rules 7-10 (D-10a): heart.cs tests $3 == 1.
        let mut a = with_trap("if test $2 == ConnorCollision\n set T::Dir $3\n set T::Calls $3\nendif\n");
        a.world.con_collision.insert("cliftrap".into());
        let up = [0.0, 0.0, 1.0];
        let calls = |a: &mut Active, normal: [f32; 3], mask: u32| {
            a.scripts.vars.set("T::Calls", "none".to_string());
            a.connor_touch("clifTrap", normal, mask);
            a.scripts.vars.get("T::Calls").unwrap_or("").to_string()
        };
        // The clocks start at 0: nothing in the first 0.2 s of game time.
        assert_eq!(calls(&mut a, up, 4), "none");
        for _ in 0..4 {
            a.update();
        }
        assert_eq!(calls(&mut a, up, 4), "1", "landing on top, 0.267 s after the touch at 0 s");
        a.update();
        assert_eq!(calls(&mut a, up, 4), "none", "still standing on it: no repeat");
        assert_eq!(calls(&mut a, [1.0, 0.0, 0.0], 4), "2", "another direction has its own clock");
        for _ in 0..4 {
            a.update();
        }
        assert_eq!(calls(&mut a, up, 4), "1", "again after more than 0.2 s without a touch");
        for _ in 0..4 {
            a.update();
        }
        assert_eq!(calls(&mut a, up, 0x1), "none", "its mask doesn't cover 4: not told");
        assert!(a.connor_touch("other", up, 4).is_none(), "no conCollisionAction");
    }

    #[test]
    fn a_spirit_trap_drains_connor_only_while_a_spirit_passes() {
        // traps.md "Spirit traps" (D-9b): Dead City spirtp1-4, damage .2;
        // Cue 2 counts as "left" (the user's choice).
        use crate::trap::TrapSettings;
        let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], std::iter::empty::<(String, Vec<u8>)>());
        a.add_traps([Trap::new(TrapSettings {
            name: "spirtp1".into(),
            position: [0.0; 3],
            min: [-250.0, -400.0, 0.0],
            max: [250.0, 400.0, 3000.0],
            script: None,
            mask: 4,
            trap_type: 0,
            inner_percent: None,
            lookup_call: false,
            spirit_damage: Some(0.2),
        })]);
        a.start();
        // Level 5 (maximum 50); protection 100, so the 1-point hit costs nothing (fighting.md rule 16).
        a.set_connor_stats(ConnorStats { stats: Stats([50, 10, 0, 100, 0]), level: 5 });
        let health = |a: &Active| a.world.connor_stats.unwrap().stats.0[0];
        let cue = |a: &mut Active, n: &str| {
            a.test_command(&format!("sendEvent 0 spirtp1 KQCueEvent {n} 0"), "t");
            a.update();
        };
        connor_at(&mut a, 0.0);
        assert_eq!(health(&a), 50, "no spirit: nothing");
        cue(&mut a, "1");
        assert_eq!(health(&a), 40, "a spirit comes while he is inside: 20 % of 50");
        cue(&mut a, "2");
        connor_at(&mut a, 2000.0);
        connor_at(&mut a, 0.0);
        assert_eq!(health(&a), 40, "Cue 2: the spirit has left");
        connor_at(&mut a, 2000.0);
        cue(&mut a, "1");
        a.set_connor_stats(ConnorStats { stats: Stats([3, 10, 0, 100, 0]), level: 5 });
        connor_at(&mut a, 0.0);
        assert_eq!(health(&a), 0, "entering while a spirit passes: below 1 %: whole part of (5 x 0.1) = 0 (Q188)");
        let log = a.world.fight_log.join("\n");
        assert!(log.contains("spirit trap spirtp1 (Connor came in while a spirit is passing): loss = whole part of (level 5 x 0.2 x 10) = 10; below 1 % of maximum 50: set to whole part of (level x 0.1) = 0: health 3 -> 0"), "{log}");
        assert!(!log.contains("first hit by a character"), "not by a character (Q188 c): {log}");
    }

    #[test]
    fn a_thrown_rock_flies_its_arc_and_keeps_a_plate_down() {
        // ranged-weapons.md 8c-8d, traps.md 8a-8b (U-9b + Q202): Dead City's plates.
        use crate::trap::TrapSettings;
        let mut a = fighter();
        let (rock_types, _) = kq8_data::items::ItemTypes::parse(
            b"[InventoryItemTypeList]\nnumItems=1\nitem0=KQInventoryItemType\tINVITEM_Rock\t2050\t0\t0\t0\t0\t0\t1\tQuestItem\tIDBMP_X\t1 0 0 1\tNoModeChange\t0\t1\tnone\tnone\tnone\trok.kqs\tnone\t1\t256\n",
        );
        a.world.items = crate::item::Items::new(rock_types, [("rok.kqs".into(), [-30.0, -30.0, 0.0], [30.0, 30.0, 40.0])]);
        a.world.items.make("INVITEM_Rock", 2, Place::Carried("Connor".into())).unwrap();
        a.set_connor_stats(ConnorStats { stats: Stats([50, 10, 7, 0, 0]), level: 5 });
        a.add_traps([Trap::new(TrapSettings {
            name: "triptrp2".into(),
            position: [0.0, 2000.0, 0.0],
            min: [-250.0, -250.0, 0.0],
            max: [250.0, 250.0, 475.0],
            script: None,
            mask: 519,
            trap_type: 0,
            inner_percent: None,
            lookup_call: false,
            spirit_damage: None,
        })]);
        let text = b"[Rock]\nclassType=KQProjectile\nshapeName=rok.kqs\nvelocity=2500\nmaxDistance=2500\nmeshName=rock\nscript=rockHit.cs\nparabola=1\npeakHeightOffset=500\nupVelocity=2500\n";
        let keys = kq8_data::characters::ProjectileKeys::from_section(&kq8_data::kq_text::parse(text)[0]).unwrap();
        assert!(keys.parabola && keys.peak_height_offset == 500.0 && keys.script.as_deref() == Some("rockHit.cs"));
        // Facing +y (heading pi), Connor's feet at the origin.
        a.world.launch_rock("prrock.kq", &keys, [0.0; 3], std::f32::consts::PI, [0.0, 2000.0, 0.0]);
        let b = &a.world.bolts[0];
        let r = b.rock.as_ref().unwrap();
        assert!((b.position[2] - 1349.0).abs() < 1.0, "starts 500 below the hand: {:?}", b.position);
        assert!((r.range - 1777.0).abs() < 1.0, "{}", r.range);
        assert!((r.at(r.range / 3.0)[2] - 1849.0).abs() < 1.0, "the top is the hand a third of the way");
        let mut n = 0;
        while !a.world.bolts.is_empty() && n < 40 {
            a.world.bolts_step(&FlatGround, &[], &[]);
            a.rocks_after_flight();
            n += 1;
        }
        let log = a.world.fight_log.join("\n");
        let trap_log = a.world.trap_log.join("\n");
        assert!(a.world.bolts.is_empty(), "{log}");
        assert!(log.contains("triptrp2 On") || log.contains("On rock"), "the plate's trap gets On: {log}");
        assert!(log.contains("reaches the floor grid"), "{log}");
        assert!(trap_log.contains("Cue 301 NoName"), "dropped rock enters before projectile leaves: {trap_log}");
        assert!(log.contains("Cue 302"), "projectile leaving drops count 2 -> 1 without Off: {log}");
        assert_eq!(a.world.traps[0].inside.len(), 1, "dropped rock keeps plate down: {log}");
        assert!(!log.contains(" Off "), "{log}");
    }

    #[test]
    fn picking_up_thrown_rock_raises_plate_on_merge_and_non_merge_and_no_drop_sends_off() {
        // Q202 (traps.md rules 8a-8b, ranged-weapons.md 8d).
        use crate::trap::TrapSettings;
        let script = b"if test $2 == On\n  set plateOn $1\n  set countOn 1\n  return\nendif\nif test $2 == Cue\n  if test $3 == 301\n    set cue301 $4\n  endif\n  if test $3 == 302\n    set cue302 $4\n  endif\n  return\nendif\nif test $2 == Off\n  set plateOff $3\n  return\nendif\n";
        let (rock_types, _) = kq8_data::items::ItemTypes::parse(
            b"[InventoryItemTypeList]\nnumItems=1\nitem0=KQInventoryItemType\tINVITEM_Rock\t2050\t0\t0\t0\t0\t0\t1\tQuestItem\tIDBMP_X\t1 0 0 1\tNoModeChange\t0\t1\tnone\tnone\tnone\trok.kqs\tnone\t1\t256\n",
        );
        let text = b"[Rock]\nclassType=KQProjectile\nshapeName=rok.kqs\nvelocity=2500\nmaxDistance=2500\nmeshName=rock\nscript=rockHit.cs\nparabola=1\npeakHeightOffset=500\nupVelocity=2500\n";
        let keys = kq8_data::characters::ProjectileKeys::from_section(&kq8_data::kq_text::parse(text)[0]).unwrap();
        let make_world = |rock_count: i64| {
            let mut a = active("", &[]);
            a.world.sources.insert("triptrp1.cs".into(), script.to_vec());
            a.world.items = crate::item::Items::new(rock_types.clone(), [("rok.kqs".into(), [-30.0, -30.0, 0.0], [30.0, 30.0, 40.0])]);
            if rock_count > 0 {
                a.world.items.make("INVITEM_Rock", rock_count, Place::Carried("Connor".into())).unwrap();
            }
            a.add_traps([Trap::new(TrapSettings {
                name: "triptrp1".into(),
                position: [0.0, 2000.0, 0.0],
                min: [-250.0, -250.0, 0.0],
                max: [250.0, 250.0, 475.0],
                script: Some("triptrp1.cs".into()),
                mask: 517,
                trap_type: 0,
                inner_percent: None,
                lookup_call: false,
                spirit_damage: None,
            })]);
            a
        };

        // Case 1: Connor carries 2 rocks -> stack merge on pickup -> Off.
        let mut a = make_world(2);
        a.world.launch_rock("prrock.kq", &keys, [0.0; 3], std::f32::consts::PI, [0.0, 2000.0, 0.0]);
        for _ in 0..40 {
            if a.world.bolts.is_empty() {
                break;
            }
            a.world.bolts_step(&FlatGround, &[], &[]);
            a.rocks_after_flight();
        }
        assert_eq!(a.scripts.vars.get("plateOn"), Some("triptrp1"));
        assert!(a.scripts.vars.get("cue301").is_some());
        assert!(a.scripts.vars.get("cue302").is_some());
        assert_eq!(a.scripts.vars.get("plateOff"), None);
        assert_eq!(a.world.traps[0].inside.len(), 1);
        let dropped = a.world.traps[0].inside[0].clone();
        let click = a.click(&dropped, [0.0, 1980.0, 0.0], 500.0, None);
        assert!(matches!(click, ClickResult::PickedUp(_)), "{click:?}");
        assert!(a.world.traps[0].inside.is_empty());
        assert_eq!(a.scripts.vars.get("plateOff"), Some(dropped.as_str()));

        // Case 2: Connor carries 1 rock -> drop leaves 0 in inventory -> non-merging pickup -> Off.
        let mut b = make_world(1);
        b.world.launch_rock("prrock.kq", &keys, [0.0; 3], std::f32::consts::PI, [0.0, 2000.0, 0.0]);
        for _ in 0..40 {
            if b.world.bolts.is_empty() {
                break;
            }
            b.world.bolts_step(&FlatGround, &[], &[]);
            b.rocks_after_flight();
        }
        assert_eq!(b.world.items.count("Connor", "INVITEM_Rock"), 0);
        assert_eq!(b.scripts.vars.get("plateOff"), None);
        let dropped_b = b.world.traps[0].inside[0].clone();
        let click_b = b.click(&dropped_b, [0.0, 1980.0, 0.0], 500.0, None);
        assert!(matches!(click_b, ClickResult::PickedUp(_)), "{click_b:?}");
        assert!(b.world.traps[0].inside.is_empty());
        assert_eq!(b.scripts.vars.get("plateOff"), Some(dropped_b.as_str()));

        // Case 3: Connor has 0 rocks when projectile lands -> nothing dropped -> projectile Die sends Off.
        let mut c = make_world(0);
        c.world.launch_rock("prrock.kq", &keys, [0.0; 3], std::f32::consts::PI, [0.0, 2000.0, 0.0]);
        for _ in 0..40 {
            if c.world.bolts.is_empty() {
                break;
            }
            c.world.bolts_step(&FlatGround, &[], &[]);
            c.rocks_after_flight();
        }
        assert!(c.world.traps[0].inside.is_empty());
        assert!(c.scripts.vars.get("plateOff").is_some());
    }

    #[test]
    fn drop_item_takes_one_from_the_stack_and_lays_a_new_one() {
        // ranged-weapons.md 8f (U-9a): rockHit.cs's line.
        // (The test list's stacking type stands in for the rock.)
        let mut a = fighter();
        a.world.items = crate::item::tests::items();
        a.world.items.make("INVITEM_Crystal", 2, crate::item::Place::Carried("Connor".into())).unwrap();
        a.test_command("KQMonster::dropItem Connor INVITEM_Crystal 100 200 300", "t");
        assert_eq!(a.world.items.count("Connor", "INVITEM_Crystal"), 1);
        let laid: Vec<_> = a.world.items.objects.iter().filter(|o| o.kind == "INVITEM_Crystal" && o.in_world()).collect();
        assert_eq!(laid.len(), 1);
        assert_eq!((laid[0].quantity, laid[0].placement().map(|p| p.position)), (1, Some([100.0, 200.0, 300.0])));
        a.test_command("KQMonster::dropItem Connor INVITEM_Crystal 0 0 0", "t");
        a.test_command("KQMonster::dropItem Connor INVITEM_Crystal 0 0 0", "t");
        assert!(a.world.log.iter().any(|l| l.contains("Connor is not carrying INVITEM_Crystal")), "{:?}", a.world.log);
        assert_eq!(a.world.items.objects.iter().filter(|o| o.kind == "INVITEM_Crystal" && o.in_world()).count(), 2);
    }

    #[test]
    fn an_attack_event_on_a_character_is_the_ordinary_hit() {
        // fighting.md rule 29a (Q190, U-5): lever1.cs's `KQAttackEvent $1 0 1 0`.
        let mut a = fighter();
        let name = a.world.anims[0].player.name.clone();
        let health = |a: &Active| a.world.anims[0].character.as_ref().unwrap().fight.as_ref().unwrap().stats.0[0];
        let before = health(&a);
        a.test_command(&format!("sendEvent 0 {name} KQAttackEvent lever1 0 1 0"), "t");
        a.update();
        let log = a.world.fight_log.join("\n");
        assert!(log.contains("the ordinary hit (fighting.md rule 29a)"), "{log}");
        assert!(health(&a) < before, "{log}");
        // Kind 4 (the rock) counts as Normal.
        a.test_command(&format!("sendEvent 0 {name} KQAttackEvent lever1 4 1 0"), "t");
        a.update();
        assert!(a.world.fight_log.join("\n").contains("kind Normal damage 1: the ordinary hit"), "{:?}", a.world.fight_log);
    }

    #[test]
    fn the_spirit_drain_in_whole_numbers() {
        // traps.md "Spirit traps" (Q188): loss 2 x level; floor 0 up to level 10, 1 from 11 to 20.
        use crate::fight::spirit_numbers;
        assert_eq!(spirit_numbers(1, 0.2), (2, 0));
        assert_eq!(spirit_numbers(3, 0.2), (6, 0));
        assert_eq!(spirit_numbers(10, 0.2), (20, 0));
        assert_eq!(spirit_numbers(11, 0.2), (22, 1));
        assert_eq!(spirit_numbers(20, 0.2), (40, 1));
    }

    #[test]
    fn a_trap_with_lookup_call_gets_lookup_after_init_through_the_queue() {
        // traps.md rule 15a (D-9a): Dead City trptrp12-15.
        use crate::trap::TrapSettings;
        let script = "if test $2 == Init\n set T::Init $1\nelse if test $2 == Lookup\n set T::Lookup $1\nendif\nendif\n";
        let settings = |name: &str, lookup_call: bool| TrapSettings {
            name: name.into(),
            position: [0.0; 3],
            min: [-500.0, -500.0, 0.0],
            max: [500.0, 500.0, 1000.0],
            script: Some("trap.cs".into()),
            mask: 4,
            trap_type: 0,
            inner_percent: None,
            lookup_call,
            spirit_damage: None,
        };
        let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], [("trap.cs".to_string(), script.as_bytes().to_vec())]);
        a.add_traps([Trap::new(settings("trptrp12", true)), Trap::new(settings("plain", false))]);
        a.start();
        // Not yet: the notice waits in the queue for the first update.
        assert_eq!((a.scripts.vars.get("T::Init"), a.scripts.vars.get("T::Lookup")), (Some("plain"), None));
        a.update();
        assert_eq!(a.scripts.vars.get("T::Lookup"), Some("trptrp12"));
        let log = a.take_trap_log().join("\n");
        assert!(log.contains("trap trptrp12: lookup notice") && log.contains("lookupCall=1: Lookup"), "{log}");
        assert!(log.contains("trap plain: lookup notice") && log.contains("no lookupCall; nothing"), "{log}");
    }

    #[test]
    fn a_trap_gets_init_on_and_off_with_its_name_and_connors() {
        let mut a = with_trap("if test $2 == Init\n set T::Init $1\nelse if test $2 == On\n set T::Who $3\nelse if test $2 == Off\n set T::Out $3\nendif\nendif\nendif\n");
        assert_eq!(a.scripts.vars.get("T::Init"), Some("clifTrap"));
        assert!(connor_at(&mut a, -2000.0).is_empty());
        assert_eq!(connor_at(&mut a, -600.0), ["clifTrap On Connor"]);
        assert_eq!(a.scripts.vars.get("T::Who"), Some("Connor"));
        assert!(connor_at(&mut a, 0.0).is_empty());
        assert_eq!(connor_at(&mut a, 800.0), ["clifTrap Off Connor"]);
        assert_eq!(a.scripts.vars.get("T::Out"), Some("Connor"));
        let log = a.take_trap_log().join("\n");
        assert!(log.contains("script trap.cs clifTrap Init") && log.contains("trap clifTrap: On Connor at (-600, 0, 0)"), "{log}");
        assert!(a.take_log().is_empty(), "trap lines stay out of doors.log");
    }

    #[test]
    fn a_script_s_move_out_of_a_trap_gives_off_at_once() {
        let mut a = with_trap("if test $2 == On\n set T::Who $3\nelse if test $2 == Off\n set T::Out $3\nendif\nendif\n");
        assert_eq!(connor_at(&mut a, 0.0), ["clifTrap On Connor"]);
        let balls = crate::collide::BallStack::from_box([-200.0, -200.0, 0.0], [200.0, 200.0, 1300.0]);
        let far = [20_000.0, 0.0, 0.0];
        let v = Visitor { name: "Connor", collision_type: CONNOR_TYPE, from: far, position: far, min: [-200.0, -200.0, 0.0], max: [200.0, 200.0, 1300.0], balls: &balls };
        assert_eq!(a.connor_placed(&v), ["clifTrap Off Connor"]);
        assert_eq!(a.scripts.vars.get("T::Out"), Some("Connor"));
        // Put back inside by a script: not entered until he moves.
        let v = Visitor { from: [0.0; 3], position: [0.0; 3], ..v };
        assert!(a.connor_placed(&v).is_empty());
        assert!(a.take_trap_log().join("\n").contains("Off Connor (stay test right after a script's move, rule 5)"));
    }

    #[test]
    fn a_trap_cues_itself_and_switches_itself_off_for_connor() {
        let mut a = with_trap(TRAP);
        assert_eq!(connor_at(&mut a, 0.0), ["clifTrap On Connor"]);
        assert_eq!(a.world.traps[0].settings.mask, 0, "bit 4 removed (rule 16)");
        // The cue (delay 0) is handled in the next update's events.
        a.update();
        let log = a.take_trap_log().join("\n");
        assert!(log.contains("KQCueEvent 10 0 to trap clifTrap") && log.contains("echo cue 10"), "{log}");
        assert!(log.contains("mask 0x4 -> 0x0; inside now: Connor"), "{log}");
        // Leaving: he was inside, so he still gets the Off (rule 16) ...
        assert_eq!(connor_at(&mut a, 5000.0), ["clifTrap Off Connor"]);
        assert_eq!(a.scripts.vars.get("T::Out"), Some("Connor"));
        // ... but can't come in again.
        assert!(connor_at(&mut a, 0.0).is_empty());
    }

    /// Made-up scripts in the style of `WorldInv.cs` and `Tavcoin.cs` (not
    /// copies).
    const MAKE: &str = "KQMonster::inventory world Crystal 3 1000 0 500 0 0 1.57\nKQObject::setScript $NewInvItem coin.cs\nset First $NewInvItem\nKQMonster::inventory\tworld\tcrystal\t1\t2000\t0\t-1\t0\t0\t0\ngive silverCoins 5\nset Gave $NewInvItem\n";
    const COIN: &str = "if test $2 == ConnorAction\n KQMonster::speak Connor Connor 1000 15 14 108 1 0\n KQObject::setScript $1 none\n set Coin::Said $1\nendif\n";

    fn with_items(script: &'static str) -> Active {
        let sources = [("s.cs".to_string(), script.as_bytes().to_vec()), ("coin.cs".to_string(), COIN.as_bytes().to_vec())];
        let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], sources);
        a.world.items = crate::item::tests::items();
        // Floor 700 below the surface everywhere (for z -1 / -2).
        a.world.heights = Some(Box::new(|_, _, floor| Some(if floor { 100.0 } else { 800.0 })));
        a.scripts.call("s.cs", &[], &mut a.world);
        a
    }

    #[test]
    fn scripts_make_items_in_the_world_and_in_inventories() {
        let a = with_items(MAKE);
        let v = |k: &str| a.scripts.vars.get(k).map(str::to_string);
        assert_eq!((v("First"), v("Gave"), v("NewInvItem")), (Some("NoName0".into()), Some("NoName2".into()), Some("NoName2".into())));
        let it = &a.world.items;
        let c = it.get("noname0").unwrap();
        assert_eq!((c.quantity, c.place.clone(), c.script.as_deref()), (3, Place::World { position: [1000.0, 0.0, 500.0], angles: [0.0, 0.0, 1.57] }, Some("coin.cs")));
        // z -1 is the floor height there.
        assert_eq!(it.get("NoName1").unwrap().place, Place::World { position: [2000.0, 0.0, 100.0], angles: [0.0; 3] });
        assert_eq!(it.count("Connor", "INVITEM_SilverCoins"), 5);
        assert_eq!(a.scripts.vars.get(crate::script::RETURN), Some("0"));
        assert!(a.world.known.contains("noname0"), "new items are known objects");
        assert!(a.world.item_log.iter().any(|l| l.contains("made NoName0: INVITEM_Crystal x3 in the world at (1000, 0, 500)")), "{:?}", a.world.item_log);
    }

    #[test]
    fn errors_make_nothing() {
        let a = with_items("KQMonster::inventory world ladybell 1 0 0 0\nset R1 $Console::Return\nKQMonster::inventory world Crystal 1\nset R2 $Console::Return\nKQMonster::inventory nobody Crystal\nset R3 $Console::Return\nKQMonster::inventory world Crystal 1 5 6\nset R4 $Console::Return\n");
        for r in ["R1", "R2", "R3", "R4"] {
            assert_eq!(a.scripts.vars.get(r), Some("1"), "{r}");
        }
        assert!(a.world.items.objects.is_empty());
        assert_eq!(a.scripts.vars.get("NewInvItem"), None);
    }

    #[test]
    fn check_inventory_answers_1_for_found() {
        let a = with_items("give Crystal 2\nif KQMonster::checkInventory Connor crystal Found\n set A no\nelse\n set A yes\nendif\nKQMonster::checkInventory Connor SilverCoins\nset B $Console::Return\nKQMonster::checkInventory world Crystal\nset C $Console::Return\nKQMonster::checkInventory Connor NoSuchThing\nset D $Console::Return\n");
        let v = |k: &str| a.scripts.vars.get(k);
        // Rule 10: 1 = found, so an `if` on it takes the else branch.
        assert_eq!((v("A"), v("Found")), (Some("yes"), Some("NoName0")));
        assert_eq!((v("B"), v("C"), v("D")), (Some("0"), Some("0"), Some("0")));
    }

    #[test]
    fn exist_gives_0_when_the_object_is_there() {
        // anim-scripts.md rule 38 (Q162): rooftrap.cs `if exist sprgnbow`.
        let script = "if exist Connor\n set A yes\nelse\n set A no\nendif\nexist nobody\nset B $Console::Return\nexist\nset C $Console::Return\nexist a b\nset D $Console::Return\ndeleteObject table\nexist TABLE\nset E $Console::Return\n";
        let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string(), "table".to_string()], [("s.cs".to_string(), script.as_bytes().to_vec())]);
        a.scripts.call("s.cs", &[], &mut a.world);
        let v = |a: &Active, k: &str| a.scripts.vars.get(k).map(str::to_string);
        assert_eq!(v(&a, "A").as_deref(), Some("yes"));
        assert_eq!(v(&a, "B").as_deref(), Some("1"));
        // Wrong word count: 0, which an `if` reads as yes.
        assert_eq!((v(&a, "C").as_deref(), v(&a, "D").as_deref()), (Some("0"), Some("0")));
        // Deleted: still there until the deleting event ends.
        assert_eq!(v(&a, "E").as_deref(), Some("0"));
        ScriptHost::event_done(&mut a.world);
        assert_eq!(a.test_command("exist table", "t").as_deref(), Some("1"));
        assert!(a.world.log.iter().any(|l| l.contains("exist TABLE: deleted in this same event: still there: 0")), "{:?}", a.world.log);
    }

    #[test]
    fn ter_anim_switch_hands_the_animator_and_flag_over() {
        // emitters.md "terAnimSwitch": Dead City scale.cs, Daventry milltree.cs.
        let mut a = with_trap("");
        assert_eq!(a.test_command("terAnimSwitch Blood1", "t").as_deref(), Some("0"));
        assert_eq!(a.test_command("terAnimSwitch FullStream 0", "t").as_deref(), Some("0"));
        assert_eq!(a.test_command("terAnimSwitch", "t").as_deref(), Some("0"));
        let got: Vec<(String, Option<bool>)> = a
            .world
            .requests
            .iter()
            .filter_map(|r| match r {
                Request::TerAnimSwitch { name, flag, .. } => Some((name.clone(), *flag)),
                _ => None,
            })
            .collect();
        assert_eq!(got, vec![("Blood1".to_string(), None), ("FullStream".to_string(), Some(false))]);
        assert!(a.world.log.iter().any(|l| l.contains("usage: terAnimSwitch")), "{:?}", a.world.log);
    }

    #[test]
    fn match_heights_hands_five_whole_numbers_over() {
        // terrain.md "matchHeights": Dead City scale.cs Cue 1.
        let mut a = with_trap("");
        assert_eq!(a.test_command("matchHeights 184000 170000 190500 178500 1", "t").as_deref(), Some("0"));
        assert_eq!(a.test_command("matchHeights 1 2 3", "t").as_deref(), Some("0"));
        let got: Vec<[i64; 5]> = a.world.requests.iter().filter_map(|r| match r {
            Request::MatchHeights { words, .. } => Some(*words),
            _ => None,
        }).collect();
        assert_eq!(got, vec![[184000, 170000, 190500, 178500, 1]]);
        assert!(a.world.log.iter().any(|l| l.contains("usage: matchHeights")), "{:?}", a.world.log);
    }

    #[test]
    fn set_haze_hands_the_number_over_and_answers_0() {
        // object-lighting.md rule 33a (Q161): shadow.cs `setHaze 5000`.
        let mut a = with_trap("");
        assert_eq!(a.test_command("setHaze 5000", "t").as_deref(), Some("0"));
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::SetHaze { haze, .. } if *haze == 5000.0)), "{:?}", a.world.requests);
        assert!(a.world.log.iter().any(|l| l.contains("setHaze 5000: haze 5000, visible 7500")), "{:?}", a.world.log);
        // Wrong word count: the usage line, nothing changes, still 0.
        a.world.requests.clear();
        assert_eq!(a.test_command("setHaze", "t").as_deref(), Some("0"));
        assert_eq!(a.test_command("setHaze 1 2", "t").as_deref(), Some("0"));
        assert!(a.world.requests.is_empty());
    }

    #[test]
    fn get_con_inventory_gives_each_place_s_id() {
        // inventory.md rules 20–26 (Q166): ID #s as in Invinfo.itl.
        let rows = [
            ("INVITEM_Fists", 1280, "ShortWeapon"),
            ("INVITEM_SmallAx", 1020, "ShortWeapon"),
            ("INVITEM_NoRanged", 1310, "LongWeapon"),
            ("INVITEM_NoArmor", 2120, "Armor"),
            ("INVITEM_FullArmor", 2080, "FullArmor"),
            ("INVITEM_LeatherGloves", 2000, "Gloves"),
        ];
        let mut text = format!("[InventoryItemTypeList]\nnumItems={}\n", rows.len());
        for (n, (name, id, cat)) in rows.iter().enumerate() {
            text.push_str(&format!("item{n}=\tKQInventoryItemType\t{name}\t{id}\t0\t0\t0\t0\t0\t0\t{cat}\tIDBMP_X\t1 0 0 1\tNoModeChange\t0\t1\tnone\tnone\tnone\tx.kqs\tnone\t1\t256\n"));
        }
        let script = "getConInventory\nset R $Console::Return\n";
        let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], [("s.cs".to_string(), script.as_bytes().to_vec())]);
        a.world.items = crate::item::Items::new(kq8_data::items::ItemTypes::parse(text.as_bytes()).0, []);
        let connor = || Place::Carried("Connor".into());
        for k in ["INVITEM_Fists", "INVITEM_NoRanged", "INVITEM_NoArmor"] {
            a.world.items.make(k, 1, connor()).unwrap();
        }
        // A glove lying in the world is not carried.
        a.world.items.make("INVITEM_LeatherGloves", 1, Place::World { position: [0.0; 3], angles: [0.0; 3] }).unwrap();
        a.scripts.call("s.cs", &[], &mut a.world);
        let v = |a: &Active, k: &str| a.scripts.vars.get(&format!("ConInv::{k}")).map(str::to_string);
        // Rule 23: the placeholders; the other six 0.
        let start: Vec<_> = ["Long", "Short", "Armor", "FullArmor", "UnderArmor", "Pants", "Gloves", "Helmet", "Boots"].iter().map(|k| v(&a, k)).collect();
        let want: Vec<_> = ["1310", "1280", "2120", "0", "0", "0", "0", "0", "0"].iter().map(|s| Some(s.to_string())).collect();
        assert_eq!(start, want);
        assert_eq!(a.scripts.vars.get("R"), Some("0"));
        assert!(a.world.item_log.iter().any(|l| l.ends_with("getConInventory: ConInv::Long:       1310")), "{:?}", a.world.item_log);
        // The small axe in place of the fists (rule 8 deletes the
        // placeholder): Short 1020. A full suit shows only in FullArmor.
        a.world.items.objects.retain(|o| o.kind != "INVITEM_Fists" && o.kind != "INVITEM_NoArmor");
        a.world.items.make("INVITEM_SmallAx", 1, connor()).unwrap();
        a.world.items.make("INVITEM_FullArmor", 1, connor()).unwrap();
        a.scripts.call("s.cs", &[], &mut a.world);
        assert_eq!((v(&a, "Short"), v(&a, "FullArmor"), v(&a, "Armor"), v(&a, "Gloves")), (Some("1020".into()), Some("2080".into()), Some("0".into()), Some("0".into())));
    }

    #[test]
    fn clicking_an_item_in_reach_picks_it_up_and_runs_its_script_once() {
        let mut a = with_items(MAKE);
        // NoName0 at (1000, 0, 500), box x -60..70 turned 90 degrees.
        let near = [1000.0, -3000.0, 500.0];
        assert_eq!(a.click("NoName0", [1000.0, -9000.0, 500.0], 2350.0, None), ClickResult::TooFar);
        let bread = Item { object: "bread.1".into(), kind: "INVITEM_Bread".into() };
        assert_eq!(a.click("NoName0", near, 2350.0, Some(&bread)), ClickResult::Refused);
        assert!(a.world.items.get("NoName0").unwrap().in_world());
        // The pick ray finds it.
        assert_eq!(a.pick([1000.0, -5000.0, 600.0], [0.0, 1.0, 0.0]).map(|(n, _)| n), Some("NoName0".to_string()));
        assert_eq!(a.click("NoName0", near, 2350.0, None), ClickResult::PickedUp("NoName0".into()));
        let c = a.world.items.get("NoName0").unwrap();
        assert!(c.carried_by("Connor") && c.script.is_none(), "script removed by itself (setScript none)");
        assert_eq!(a.scripts.vars.get("Coin::Said"), Some("NoName0"));
        assert_eq!(a.world.items.count("Connor", "INVITEM_Crystal"), 3);
        let log = a.take_item_log().join("\n");
        assert!(log.contains("Connor's INVITEM_Crystal 0 -> 3; pickup sound energy.aud"), "{log}");
        assert!(a.world.sounds.iter().any(|s| s.name == "energy.aud" && s.placed.is_none()), "items.md rule 7: a plain sound");
        assert!(log.contains("script coin.cs NoName0 ConnorAction do do"), "{log}");
        // Gone from the world: not picked, a second click does nothing.
        assert_eq!(a.pick([1000.0, -5000.0, 600.0], [0.0, 1.0, 0.0]), None);
        assert_eq!(a.click("NoName0", near, 2350.0, None), ClickResult::Nothing);
    }

    #[test]
    fn hidden_and_deleted_items_cant_be_clicked() {
        let mut a = with_items("KQMonster::inventory world Crystal 1 0 0 0\nKQObject::setHidden $NewInvItem 1\nKQMonster::inventory world Crystal 1 0 5000 0\ndeleteObject $NewInvItem\nKQObject::setDontLook NoName0 0\nKQObject::setHidden smlchst3 1\n");
        let it = &a.world.items;
        assert!(it.get("NoName0").unwrap().hidden && !it.get("NoName0").unwrap().do_not_point_at);
        assert_eq!(it.get("NoName1").unwrap().place, Place::Gone);
        assert_eq!(a.pick([0.0, -5000.0, 100.0], [0.0, 1.0, 0.0]), None);
        assert_eq!(a.click("NoName0", [0.0, -500.0, 0.0], 2350.0, None), ClickResult::Nothing);
        // setHidden on another placed object (3k-2): here it isn't loaded.
        assert!(a.take_log().join("\n").contains("setHidden: unknown object 'smlchst3'"));
    }

    /// A made-up chest script in the style of Swamp's `chest.cs` (not a
    /// copy): it records every call.
    const CHEST: &str = "set C::Last $2 $3\nif test $2 == EndLoop\n set C::EndLoop $3\nendif\nif test $2 == ConnorAction\n set C::Clicked 1\nendif\n";

    fn with_chest(item: Option<&str>) -> Active {
        let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], [("chest.cs".to_string(), CHEST.as_bytes().to_vec())]);
        a.world.items = crate::item::tests::items();
        a.add_chests([ActiveChest {
            chest: crate::chest::tests::test_chest(item),
            script: Some("chest.cs".into()),
            // chest2.kqs's box (BOUNDS.KQ).
            bounds: Some(([-480.0, -310.0, 0.0], [470.0, 290.0, 2060.0])),
            collision_type: crate::chest::CHEST_TYPE,
            collision_mask: 0,
            hidden: false,
            do_not_point_at: false,
            gone: false,
        }]);
        a.start();
        a
    }

    /// Connor 1,000 in front of the chest.
    const BY_CHEST: [f32; 3] = [0.0, -1310.0, 0.0];

    fn chest_state(a: &Active) -> ChestState {
        a.world.chests[0].chest.state
    }

    #[test]
    fn a_chest_opens_then_gives_its_item_then_is_empty() {
        let mut a = with_chest(Some("INVITEM_Crystal"));
        assert_eq!(a.scripts.vars.get("C::Last"), Some("Init"), "Init at the start");
        // 1st click: open plays, the item appears at invLoc.
        let r = a.click("smlchst3", BY_CHEST, 2350.0, None);
        assert_eq!(r, ClickResult::Chest { before: ChestState::Closed, after: ChestState::Open });
        let crystal = a.world.items.get("NoName0").unwrap().clone();
        assert_eq!((crystal.quantity, crystal.place), (3, Place::World { position: [0.0, 0.0, 301.0], angles: [0.0, 0.0, -2.5] }));
        assert_eq!(a.world.chests[0].chest.remembered.as_deref(), Some("NoName0"));
        assert_eq!(a.scripts.vars.get("C::Clicked"), None, "rule 6: the script is not run on a click");
        // The crystal lies inside the chest's box: the ray picks the chest.
        assert_eq!(a.pick([0.0, -5000.0, 400.0], [0.0, 1.0, 0.0]).map(|(n, _)| n), Some("smlchst3".to_string()));
        // `open` ends after 1 s (started in update 1, moves in 2..16); its
        // cue 3333 goes through the queue, handled in that same update
        // (Q119).
        for _ in 0..15 {
            a.update();
        }
        assert_eq!(a.scripts.vars.get("C::EndLoop"), None);
        a.update();
        assert_eq!(a.scripts.vars.get("C::EndLoop"), Some("open"));
        let log = a.take_log().join("\n");
        assert!(log.contains("cue 'playsound chstopen' fires (sound started)") && log.contains("script chest.cs smlchst3 EndLoop open"), "{log}");
        assert!(a.world.sounds.iter().any(|s| s.name == "chstopen" && s.placed.is_some_and(|p| p.min == 5_000.0 && p.max == 25_000.0)));
        // 2nd click: into Connor's inventory.
        let r = a.click("smlchst3", BY_CHEST, 2350.0, None);
        assert_eq!(r, ClickResult::Chest { before: ChestState::Open, after: ChestState::Empty });
        assert!(a.world.items.get("NoName0").unwrap().carried_by("Connor"));
        assert_eq!(a.world.items.count("Connor", "INVITEM_Crystal"), 3);
        assert_eq!(a.world.chests[0].chest.remembered, None);
        // 3rd click: the Empty remark, nothing else. Connor is not in Wait
        // or Move here (the test's default): he still turns to the chest
        // and the remark waits 0.5 s (Q103 e).
        a.world.requests.clear();
        assert!(!a.world.connor_can_turn);
        let r = a.click("smlchst3", BY_CHEST, 2350.0, None);
        assert_eq!(r, ClickResult::Chest { before: ChestState::Empty, after: ChestState::Empty });
        assert!(matches!(&a.world.requests[..], [Request::ConnorAuto { auto, .. }] if auto.target == [0.0, 0.0] && auto.cue.is_none()));
        let log = a.take_log().join("\n");
        assert!(log.contains("Empty remark 0 109 14 33 1…1: Connor (not Wait or Move) turns to face the chest"), "{log}");
        assert!(log.contains("waits 0.5 s"), "{log}");
        assert_eq!(a.world.items.objects.len(), 1, "no second item");
        // With doNotPointAt: no turn, at once.
        a.world.requests.clear();
        a.world.chests[0].do_not_point_at = true;
        a.world.talk.clear("Connor", a.world.now());
        a.click("smlchst3", BY_CHEST, 2350.0, None);
        assert!(a.world.requests.is_empty());
        assert!(a.take_log().join("\n").contains("doNotPointAt: no turn"));
    }

    #[test]
    fn a_chest_without_an_item_goes_straight_to_empty() {
        let mut a = with_chest(None);
        a.click("smlchst3", BY_CHEST, 2350.0, None);
        assert_eq!(chest_state(&a), ChestState::Empty);
        assert!(a.world.items.objects.is_empty());
        assert_eq!(a.world.chests[0].chest.movement_name(), "open", "open still plays");
    }

    #[test]
    fn an_item_already_picked_up_only_changes_the_state() {
        let mut a = with_chest(Some("Crystal"));
        a.click("smlchst3", BY_CHEST, 2350.0, None);
        // Picked up directly (possible when an item lies outside the box).
        assert_eq!(a.click("NoName0", BY_CHEST, 2350.0, None), ClickResult::PickedUp("NoName0".into()));
        a.click("smlchst3", BY_CHEST, 2350.0, None);
        assert_eq!((chest_state(&a), a.world.items.count("Connor", "INVITEM_Crystal")), (ChestState::Empty, 3));
        assert!(a.take_log().join("\n").contains("already in Connor's inventory: only the state changes"));
    }

    #[test]
    fn far_away_with_an_item_in_hand_or_unclickable_nothing_happens() {
        let mut a = with_chest(Some("Crystal"));
        assert_eq!(a.click("smlchst3", [0.0, -6000.0, 0.0], 2350.0, None), ClickResult::TooFar);
        let bread = Item { object: "bread.1".into(), kind: "INVITEM_Bread".into() };
        assert_eq!(a.click("smlchst3", BY_CHEST, 2350.0, Some(&bread)), ClickResult::Refused);
        assert_eq!(chest_state(&a), ChestState::Closed);
        // `wizchest.cs`-style: hidden and not clickable until revealed.
        a.scripts.call("chest.cs", &[], &mut a.world);
        a.world.chests[0].collision_type = 1;
        assert_eq!(a.click("smlchst3", BY_CHEST, 2350.0, None), ClickResult::Nothing);
        assert_eq!(a.pick([0.0, -5000.0, 400.0], [0.0, 1.0, 0.0]), None);
        let reveal = "KQObject::setHidden smlchst3 0\nKQObject::collisionType smlchst3 32\n";
        let mut b = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], [("r.cs".to_string(), reveal.as_bytes().to_vec())]);
        b.add_chests(a.world.chests.drain(..));
        b.world.chests[0].hidden = true;
        b.scripts.call("r.cs", &[], &mut b.world);
        assert_eq!((b.world.chests[0].hidden, b.world.chests[0].collision_type), (false, 0x21));
        assert_eq!(b.click("smlchst3", BY_CHEST, 2350.0, None), ClickResult::Chest { before: ChestState::Closed, after: ChestState::Empty }, "no item types loaded here: holds nothing");
    }

    /// A building wall: the plane y = `y` of building `Pub`, entered by
    /// every line crossing it, if `clickable`.
    struct Wall {
        y: f32,
        clickable: bool,
    }

    impl ClickWalls for Wall {
        fn first_hit(&self, from: [f32; 3], to: [f32; 3]) -> Option<(String, f32)> {
            let (a, b) = (from[1] - self.y, to[1] - self.y);
            if !self.clickable || a * b > 0.0 || a == b {
                return None;
            }
            let len = (0..3).map(|k| (to[k] - from[k]).powi(2)).sum::<f32>().sqrt();
            Some(("Pub".into(), a / (a - b) * len))
        }
    }

    #[test]
    fn a_clickable_wall_in_front_takes_the_click() {
        let a = with_chest(Some("Crystal"));
        // The chest's box starts at y -310; the camera looks along +y.
        let (from, dir) = ([0.0, -5000.0, 400.0], [0.0, 1.0, 0.0]);
        let chest = Some(("smlchst3".to_string(), 4690.0));
        assert_eq!(a.pick_line(from, dir, &Wall { y: -3000.0, clickable: true }), Pick::Building { name: "Pub".into(), t: 2000.0, behind: chest });
        // A wall behind the camera or behind the chest: the chest.
        assert_eq!(a.pick_line(from, dir, &Wall { y: -6000.0, clickable: true }), Pick::Seen { name: "smlchst3".into(), t: 4690.0 });
        assert_eq!(a.pick_line(from, dir, &Wall { y: 0.0, clickable: true }), Pick::Seen { name: "smlchst3".into(), t: 4690.0 });
        // A building that isn't clickable (colliderType 136) is not tested.
        assert_eq!(a.pick_line(from, dir, &Wall { y: -3000.0, clickable: false }), Pick::Seen { name: "smlchst3".into(), t: 4690.0 });
        // Looking away: only a wall can be hit.
        match a.pick_line(from, [0.0, -1.0, 0.0], &Wall { y: -6000.0, clickable: true }) {
            Pick::Building { name, t, behind: None } => assert!(name == "Pub" && (t - 1000.0).abs() < 0.01, "{t}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(a.pick_line(from, [0.0, -1.0, 0.0], &Wall { y: -3000.0, clickable: true }), Pick::Nothing);
    }

    fn building(script: Option<&str>, collision_type: u32) -> ActiveBuilding {
        ActiveBuilding {
            name: "Pub".into(),
            collision_type,
            script: script.map(String::from),
            accepts_inventory: None,
            accept_all_items: false,
            too_far_away_action: BUILDING_TOO_FAR_AWAY_ACTION,
            do_not_point_at: false,
            bounds: ([0.0, 0.0, 0.0], [1000.0, 1000.0, 1000.0]),
            placement: Placement::at([0.0; 3]),
        }
    }

    #[test]
    fn reach_to_a_building_is_in_its_own_axes() {
        // The 1000-unit box turned 45 degrees about z: its corner (1000, 0)
        // goes to (707, 707), (0, 1000) to (-707, 707). The point (650, 50)
        // is inside the axis-aligned box around it, but about 424 outside
        // the turned box itself (rule 9).
        let mut a = with_building(None, 0x28);
        let c = std::f32::consts::FRAC_1_SQRT_2;
        a.world.buildings[0].placement = Placement { rotation: [[c, c, 0.0], [-c, c, 0.0], [0.0, 0.0, 1.0]], position: [0.0; 3] };
        let feet = [650.0, 50.0, 10.0];
        let own = a.world.buildings[0].placement.to_own(feet);
        assert!(own[1] < 0.0, "outside the turned box: {own:?}");
        // Reach 400: out; reach 450: in ("that doesn't work" with an item).
        let bread = Item { object: "bread.1".into(), kind: "INVITEM_Bread".into() };
        assert_eq!(a.click("Pub", feet, 200.0, Some(&bread)), ClickResult::Swallowed);
        assert_eq!(a.click("Pub", feet, 225.0, Some(&bread)), ClickResult::Refused);
        let log = a.take_log().join("
");
        assert!(log.contains("distance to its .dig box (its own axes) 424.3"), "{log}");
    }

    fn with_building(script: Option<&str>, collision_type: u32) -> Active {
        let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], [("b.cs".to_string(), b"set B::Got $2 $3\n".to_vec())]);
        a.add_buildings([building(script, collision_type)]);
        a
    }

    #[test]
    fn a_building_without_a_script_swallows_the_click() {
        let mut a = with_building(None, 0x28);
        assert!(a.clickable_building(0));
        // In reach, and out of reach (tooFarAwayAction 1): swallowed.
        assert_eq!(a.click("Pub", [500.0, -100.0, 0.0], 2350.0, None), ClickResult::Swallowed);
        assert_eq!(a.click("Pub", [500.0, -9000.0, 0.0], 2350.0, None), ClickResult::Swallowed);
        // An item in hand, in reach: "that doesn't work" (rule 12).
        let bread = Item { object: "bread.1".into(), kind: "INVITEM_Bread".into() };
        assert_eq!(a.click("Pub", [500.0, -100.0, 0.0], 2350.0, Some(&bread)), ClickResult::Refused);
        let log = a.take_log().join("\n");
        assert!(log.contains("swallowed, no script"), "{log}");
        // With a script it gets the calls as a door (DeadCity's doorways).
        let mut a = with_building(Some("b.cs"), 0x28);
        let call = ["Pub", "ConnorAction", "TooFar", "TooFar"].map(String::from).to_vec();
        assert_eq!(a.click("Pub", [500.0, -9000.0, 0.0], 2350.0, None), ClickResult::Script(call));
        assert_eq!(a.scripts.vars.get("B::Got"), Some("ConnorAction TooFar"));
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::ClickTurn { .. })), "a building with a script turns Connor");
        // clicking.md rule 36 (Q105 c): its doNotPointAt is read.
        let mut a = with_building(Some("b.cs"), 0x28);
        a.world.buildings[0].do_not_point_at = true;
        a.click("Pub", [500.0, -9000.0, 0.0], 2350.0, None);
        assert!(!a.world.requests.iter().any(|r| matches!(r, Request::ClickTurn { .. })));
        assert!(a.take_log().join("\n").contains("doNotPointAt: no turn"));
        // colliderType 136: not clickable.
        let mut a = with_building(None, 0x88);
        assert!(!a.clickable_building(0));
        assert_eq!(a.click("Pub", [500.0, -100.0, 0.0], 2350.0, None), ClickResult::Nothing);
    }

    /// Made-up scripts in the style of `basket1.cs` and `smlchst1.cs` (not
    /// copies).
    const BASKET: &str = "if test $2 == ConnorAction\n if test $B::full == true\n  set B::full false\n  give crystal 5\n  sendEvent 0 $1 KQAnimPlayEvent open\n endif\nendif\nif test $2 == EndLoop\n set B::ended $3\nendif\nif test $2 == Init\n set B::init $1\nendif\n";
    const SMALL_CHEST: &str = "if test $2 == ConnorAction\n if test $S::full == true\n  set S::full false\n  KQMonster::inventory world SilverCoins 35 300 0 0 0 0 1.57\n  KQObject::setScript $NewInvItem coin.cs\n  sendEvent 0 $1 KQAnimPlayEvent open\n else\n  KQMonster::speak Connor Connor 0 109 14 33 1 1\n endif\nendif\n";

    fn with_object(script: &'static str, var: &str) -> Active {
        let sources = [("o.cs".to_string(), script.as_bytes().to_vec()), ("coin.cs".to_string(), COIN.as_bytes().to_vec())];
        let mut v = Vars::default();
        v.set(var, "true".into());
        let mut a = Active::new(v, vec![], vec![], ["Connor".to_string()], sources);
        a.world.items = crate::item::tests::items();
        let mut player = crate::named_anim::tests::still_then_open("basket1");
        player.movements[0].name = "stop".into();
        a.add_objects([ActiveObject {
            player,
            script: Some("o.cs".into()),
            bounds: Some(([-200.0, -200.0, 0.0], [200.0, 200.0, 400.0])),
            collision_type: 33,
            collision_mask: 0,
            accepts_inventory: None,
            accept_all_items: false,
            too_far_away_action: 0,
            do_not_point_at: false,
            hidden: false,
            gone: false,
            delete_when_done: false,
        }]);
        a.start();
        a
    }

    #[test]
    fn a_kq_anim_once_reports_die_tells_its_listener_and_is_deleted() {
        // Made-up script: on a click, ask to be deleted when done, have
        // Connor listen, and play `open` (16 frames over 1 s).
        let script = "if test $2 == ConnorAction\n setDeleteWhenDone $1 1\n getEndLoop $1 Connor 1\n sendEvent 0 $1 KQAnimPlayEvent open\nendif\nif test $2 == Die\n set D::died $1 $3\nendif\n";
        let mut a = with_object(script, "x");
        // Not a KQAnimOnce yet: setDeleteWhenDone finds nothing (rule 13).
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        assert!(a.take_log().join("\n").contains("setDeleteWhenDone: could not find object 'basket1'"));
        a.world.objects[0].player.once = true;
        a.world.objects[0].player.start("stop");
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        assert!(a.world.objects[0].delete_when_done);
        let mut log = String::new();
        for _ in 0..20 {
            a.update();
            log.push_str(&a.take_log().join("\n"));
        }
        assert_eq!(a.scripts.vars.get("D::died"), Some("basket1 Normal"), "{log}");
        assert!(log.contains("tells Connor (getEndLoop: Cue 300 0 open)"), "{log}");
        assert!(!log.contains("EndLoop open"), "no EndLoop for a KQAnimOnce: {log}");
        assert!(a.world.is_deleted("basket1") && a.world.objects[0].gone, "{log}");
    }

    #[test]
    fn a_kq_anim_once_among_the_other_animated_objects_reports_die_too() {
        // M5 5d-1 (the barrels' burst): rule 11 for `world.anims`.
        let script = "if test $2 == Init\n setDeleteWhenDone $1 1\n sendEvent 0 $1 KQAnimPlayEvent open\nendif\nif test $2 == Die\n set D::died $1 $3\nendif\n";
        let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], [("o.cs".to_string(), script.as_bytes().to_vec())]);
        let mut player = crate::named_anim::tests::still_then_open("burst");
        player.once = true;
        a.add_anims([AnimObject { player, script: Some("o.cs".into()), gone: false, character: None, translucency: None, boulder: None, lava_tile: None, push_tile: None }]);
        a.call_named("burst", &["Init"]);
        let mut log = String::new();
        for _ in 0..25 {
            a.update();
            log.push_str(&a.take_log().join("\n"));
        }
        assert_eq!(a.scripts.vars.get("D::died"), Some("burst Normal"), "{log}");
        assert!(log.contains("(KQAnimOnce): deleted (setDeleteWhenDone"), "{log}");
        assert!(!log.contains("EndLoop open"), "no EndLoop for a KQAnimOnce: {log}");
    }

    #[test]
    fn load_kq_while_playing_makes_new_copies_by_the_name_and_place_rules() {
        // M5 5d-2: objects.md rules 2, 6; anim-scripts.md rule 12.
        let script = "if test $2 == ConnorAction\n loadKQ burst.kq @ 100 200 300 0 0 1.57\n set T::n $ObjectName\n loadKQ burst.kq @ 400 200 300\n set T::m $ObjectName\n loadKQ wreck.kq same\n loadKQ wreck.kq same\n loadKQ wreck.kq other\nendif\n";
        let mut a = with_object(script, "x");
        let player = crate::named_anim::tests::still_then_open("barrelsm");
        let at = Placement::at([0.0; 3]);
        a.world.set_templates([
            ("BURST.KQ".to_string(), Template { name: "barrelsm".into(), script: None, placement: at, kind: TemplateKind::Anim(Box::new(player)), dithered: 2, class: "KQAnimOnce".into() }),
            ("wreck.kq".to_string(), Template { name: "barelded".into(), script: None, placement: Placement::at([7.0, 8.0, 9.0]), kind: TemplateKind::Still { bounds: Some(([-1.0; 3], [1.0; 3])), collision_type: 0x41 }, dithered: 0, class: "KQObject".into() }),
        ]);
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        let log = a.take_log().join("\n");
        let (n, m) = (a.scripts.vars.get("T::n").map(str::to_string), a.scripts.vars.get("T::m").map(str::to_string));
        assert_eq!((n.as_deref(), m.as_deref()), (Some("NoName0"), Some("NoName1")), "@: the counter, at the line: {log}");
        let burst = a.world.anims.iter().find(|o| o.player.name == "NoName0").expect("in the world at once");
        assert_eq!(burst.player.base.position, [100.0, 200.0, 300.0]);
        assert!((burst.player.base.rotation[0][0] - 1.57f32.cos()).abs() < 1e-4, "the angles given");
        let second = a.world.anims.iter().find(|o| o.player.name == "NoName1").unwrap();
        assert_eq!(second.player.base.rotation, kq8_data::objects::rotation([0.0; 3]), "no angles: 0 0 0");
        let wreck = a.world.clickables.iter().find(|c| c.name == "barelded").expect("same: the file's name");
        assert_eq!(wreck.placement.position, [7.0, 8.0, 9.0], "no place: the file's");
        assert!(log.contains("ERROR loadKQ wreck.kq: a live object already has that name (barelded)"), "{log}");
        assert!(a.world.clickables.iter().any(|c| c.name == "other"));
        let spawns = a.world.requests.iter().filter(|r| matches!(r, Request::Spawn { .. })).count();
        assert_eq!(spawns, 4);
        // objects.md "Dithered objects" rule 8 (Q165): a copy applies its
        // file's `dithered=` when added; one with 0 has none.
        assert_eq!((a.world.dithered.get("noname0"), a.world.dithered.get("noname1")), (Some(&2), Some(&2)));
        assert!(!a.world.dithered.contains_key("barelded"));
    }

    #[test]
    fn toss_items_throws_one_of_each_type_from_the_object_raised() {
        // M5 5d-5: items.md rule 12.
        let script = "if test $2 == ConnorAction\n KQObject::tossItems $1 100 Crystal,INVITEM_Crystal\n KQObject::tossItems nosuch 0 Crystal\nendif\n";
        let mut a = with_object(script, "x");
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        let log = a.world.item_log.join("\n");
        assert_eq!(a.world.flights.len(), 2, "{log}");
        assert!(a.world.flights.iter().all(|f| f.from == [0.0, 0.0, 100.0]), "raised by offsetZ: {log}");
        assert!(a.take_log().join("\n").contains("ERROR tossItems: no object 'nosuch'; nothing made"));
    }

    #[test]
    fn pause_anim_toggles_and_set_anim_pos_sets_the_phase() {
        let script = "if test $2 == ConnorAction\n sendEvent 0 $1 KQAnimPlayEvent open\n pauseAnim $1\n pauseAnim nosuch\nendif\nif test $2 == Cue\n pauseAnim $1\n setAnimPos $1 0.5\nendif\n";
        let mut a = with_object(script, "x");
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        let log = a.take_log().join("\n");
        assert!(log.contains("pauseAnim: basket1, 0: paused (rule 14)"), "{log}");
        assert!(log.contains("pauseAnim:  could not find anim nosuch"), "{log}");
        for _ in 0..30 {
            a.update();
        }
        let p = &a.world.objects[0].player;
        assert_eq!((p.movement_name(), p.phase, p.paused), ("open", 0.0, true), "paused: the request started it but it doesn't move");
        a.world.queue.send(a.world.now(), 0.0, "basket1", "KQCueEvent", &["1".into()], "test");
        a.update();
        let log = a.take_log().join("\n");
        assert!(log.contains("resumed (rule 14)") && log.contains("setAnimPos: basket1, 0.5"), "{log}");
        a.update();
        assert!(a.world.objects[0].player.phase > 0.5);
    }

    #[test]
    fn scripts_reach_the_other_animated_objects() {
        let script = "if test $2 == ConnorAction\n sendEvent 0 water KQAnimPlayEvent blocked\n pauseAnim water\n pauseAnim water\nendif\n";
        let mut a = with_object(script, "x");
        let mut player = crate::named_anim::tests::still_then_open("water");
        player.movements[1].name = "blocked".into();
        a.add_anims([AnimObject { player, script: None, gone: false, character: None, translucency: None, boulder: None, lava_tile: None, push_tile: None }]);
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        a.update();
        let log = a.take_log().join("\n");
        assert!(log.contains("pauseAnim: water, 0: paused") && log.contains("pauseAnim: water, 0: resumed"), "{log}");
        assert!(log.contains("KQAnimPlayEvent blocked to object water"), "{log}");
        assert_eq!(a.world.anims[0].player.movement_name(), "blocked");
        let mut log = String::new();
        for _ in 0..20 {
            a.update();
            log.push_str(&a.take_log().join("\n"));
        }
        assert!(log.contains("cue 'playsound chstopen' fires") && log.contains("object water: movement 'blocked' finished"), "{log}");
        let mut d = with_object("deleteObject water\n", "x");
        d.add_anims([AnimObject { player: crate::named_anim::tests::still_then_open("water"), script: None, gone: false, character: None, translucency: None, boulder: None, lava_tile: None, push_tile: None }]);
        d.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        assert!(d.world.anims[0].gone && d.world.is_deleted("water"));
    }

    #[test]
    fn a_character_s_click_box_follows_it() {
        let mut a = with_object("x\n", "x");
        let mut player = crate::named_anim::tests::still_then_open("wiz");
        player.movements[0].name = "stop".into();
        let character = crate::character::Character::new(false, 0x20, 0.0, false, false, true, 1);
        a.add_anims([AnimObject { player, script: None, gone: false, character: Some(Box::new(character)), translucency: None, boulder: None, lava_tile: None, push_tile: None }]);
        let at = Placement { rotation: crate::door::identity().m, position: [0.0; 3] };
        a.world.clickables.push(Clickable::plain("wiz", "KQMonster", [-100.0; 3], [100.0; 3], at, 33));
        a.world.characters_in_range.insert("wiz".into());
        assert_eq!(a.test_command("move wiz 0 5000 0 0 0 0 0", "t").as_deref(), Some("0"));
        a.update();
        let c = a.world.clickables.iter().find(|c| c.name == "wiz").unwrap();
        assert_eq!(c.placement.position, [5000.0, 0.0, 0.0]);
    }

    #[test]
    fn the_swing_pick_meets_a_click_box_with_no_solid_box() {
        // ranged-weapons.md rule 32: clickables (0x21) are in the swing
        // pick; the bell a script brings in has a click box but no solid
        // box (the user's report: the swing met nothing). Away from the test's
        // own object at the origin.
        let mut a = with_object("x\n", "x");
        let at = Placement { rotation: crate::door::identity().m, position: [20000.0, 1000.0, 0.0] };
        a.world.clickables.push(Clickable::plain("bell", "KQAnimObject", [-100.0; 3], [100.0; 3], at, 0x8021));
        let hit = a.world.mask_pick([20000.0, 0.0, 0.0], [0.0, 1.0, 0.0], crate::weapons::SWING_PICK, &[], &[]);
        assert_eq!(hit.as_ref().map(|h| (h.name.as_str(), h.collision_type)), Some(("bell", 0x8021)));
        assert_eq!(hit.map(|h| h.point[1].round()), Some(900.0));
        assert_eq!(a.world.mask_pick([20000.0, 0.0, 0.0], [0.0, 1.0, 0.0], crate::weapons::AIM_PICK, &[], &[]), None, "no 0x40 or 0x08");
        assert_eq!(a.pick([20000.0, 0.0, 0.0], [0.0, 1.0, 0.0]).map(|(n, t)| (n, t.round())), Some(("bell".to_string(), 900.0)));
    }

    struct FlatGround;
    impl crate::connor_mover::GroundLookup for FlatGround {
        fn ground(&self, _x: f32, _y: f32) -> Option<(f32, [f32; 3])> {
            Some((100.0, [0.0, 0.0, 1.0]))
        }
    }

    /// M5 5a-3: a goblin walking −Y at 917 for 25 updates from (0, 0,
    /// 100) (it moves 24 × 917 / 15 = 1,467; not long enough for a stuck
    /// escape); where does it end?
    fn walk_into(setup: impl FnOnce(&mut Active, &mut Vec<crate::collide::BoxCollider>)) -> ([f32; 3], String) {
        let mut a = with_object("x\n", "x");
        let (mut c, mut p) = crate::character::tests::walker(917.0, 3068.0);
        p.name = "gob".into();
        c.collision_type = 0x42;
        c.bounds = Some(([-350.0, -800.0, 0.0], [350.0, 800.0, 1300.0]));
        a.add_anims([AnimObject { player: p, script: None, gone: false, character: Some(Box::new(c)), translucency: None, boulder: None, lava_tile: None, push_tile: None }]);
        a.world.characters_in_range.insert("gob".into());
        a.world.characters_solid.insert("gob".into());
        let mut objects = Vec::new();
        setup(&mut a, &mut objects);
        assert_eq!(a.test_command("KQMonster::setState gob Move", "t").as_deref(), Some("0"));
        for _ in 0..25 {
            a.update();
            a.world.characters_gravity(&FlatGround, &[], &objects);
        }
        let log = a.world.character_log.join("\n");
        (a.world.anims[0].player.base.position, log)
    }

    #[test]
    fn a_character_s_own_move_meets_objects_characters_and_connor() {
        // character-movement.md rule 33 (Q128): obstacles in its own move.
        let (free, _) = walk_into(|_, _| {});
        assert!((free[1] + 1467.0).abs() < 1.0, "nothing in the way: {free:?}");
        // A plain object (type 0x41) across its way at y −2000: it stops
        // with its ball a radius (800) short of the box, less 25.
        let (at, log) = walk_into(|_, o| {
            let mut b = crate::collide::BoxCollider { name: "cart".into(), min: [-3000.0, -100.0, 0.0], max: [3000.0, 100.0, 1000.0], placement: Placement { rotation: crate::door::identity().m, position: [0.0, -2000.0, 100.0] }, kind: Default::default() };
            b.kind.collision_type = 0x41;
            o.push(b);
        });
        assert!(at[1] > -1100.0 && at[1] < -1000.0, "{at:?}");
        assert!(log.contains("own move: across pass hit cart"), "{log}");
        // A trap (0x10): nothing.
        let (at, _) = walk_into(|_, o| {
            let mut b = crate::collide::BoxCollider { name: "trap".into(), min: [-3000.0, -100.0, 0.0], max: [3000.0, 100.0, 1000.0], placement: Placement { rotation: crate::door::identity().m, position: [0.0, -2000.0, 100.0] }, kind: Default::default() };
            b.kind.collision_type = 0x10;
            o.push(b);
        });
        assert!((at[1] + 1467.0).abs() < 1.0, "{at:?}");
        // Connor standing in its way (stand-in cylinder, radius 200): it
        // stops 800 + 200 from his position, less 25.
        let (at, log) = walk_into(|a, _| a.world.connor_at = Some([0.0, -2300.0, 100.0]));
        assert!(at[1] > -1300.0 && at[1] < -1250.0, "{at:?} {log}");
        assert!(log.contains("hit Connor"), "{log}");
        // Another goblin, standing (solid): 800 + 800.
        let (at, log) = walk_into(|a, _| {
            let mut player = crate::named_anim::tests::still_then_open("gob2");
            player.movements[0].name = "stop".into();
            player.base.position = [0.0, -2800.0, 100.0];
            let mut c = crate::character::Character::new(false, 0x20, 0.0, false, false, false, 2);
            c.bounds = Some(([-350.0, -800.0, 0.0], [350.0, 800.0, 1300.0]));
            a.add_anims([AnimObject { player, script: None, gone: false, character: Some(Box::new(c)), translucency: None, boulder: None, lava_tile: None, push_tile: None }]);
            a.world.characters_solid.insert("gob2".into());
        });
        assert!(at[1] > -1200.0 && at[1] < -1150.0, "{at:?} {log}");
        assert!(log.contains("hit gob2"), "{log}");
        // colliderMask 0 (the Wizard, the Knight): through everything.
        let (at, _) = walk_into(|a, _| {
            a.world.connor_at = Some([0.0, -2300.0, 100.0]);
            a.world.anims[0].character.as_mut().unwrap().collision_mask = 0;
        });
        assert!((at[1] + 1467.0).abs() < 1.0, "{at:?}");
    }

    /// M5 5a-4: standing characters with their movement rules, in Wait.
    fn watchers(names: &[(&str, Option<&str>, f32)]) -> Active {
        let mut a = with_object("x\n", "x");
        for (k, (name, team, alarm)) in names.iter().enumerate() {
            let mut player = crate::named_anim::tests::still_then_open(name);
            player.movements[0].name = "stop".into();
            player.base.position = [k as f32 * 1000.0, 0.0, 100.0];
            let mut c = crate::character::Character::new(false, 0x20, 0.0, false, false, false, k as u64);
            c.bounds = Some(([-350.0, -800.0, 0.0], [350.0, 800.0, 1300.0]));
            let kq = kq8_data::kq_text::parse(b"[Gob]\nclassType=KQMonster\nanimFile=g.anm\n");
            let mut s = kq8_data::characters::AiSettings::from_keys(&kq8_data::characters::CharacterKeys::from_section(&kq[0]).unwrap());
            s.team = team.map(str::to_string);
            s.alarm_radius = *alarm;
            c.ai = Some(crate::character_ai::Ai::new(s, player.base.position, 1300.0, false));
            a.add_anims([AnimObject { player, script: None, gone: false, character: Some(Box::new(c)), translucency: None, boulder: None, lava_tile: None, push_tile: None }]);
            a.world.characters_in_range.insert(name.to_ascii_lowercase());
        }
        a.world.connor_at = Some([0.0, -5000.0, 100.0]);
        a
    }

    /// Updates until update `to`, with the movement rules.
    fn watch(a: &mut Active, objects: &[crate::collide::BoxCollider], to: u64) {
        while a.world.updates < to {
            a.update();
            a.world.characters_ai(&FlatGround, &[], objects);
            a.world.characters_gravity(&FlatGround, &[], objects);
        }
    }

    #[test]
    fn characters_see_connor_and_join_the_active_list() {
        // Rule 20: the sight test every 15th update, from the box top; in
        // Wait, seen → active (at most MaxMonsters).
        let mut a = watchers(&[("g1", None, 0.0), ("g2", None, 0.0), ("g3", Some("windguys"), 0.0)]);
        a.world.max_monsters = 2;
        watch(&mut a, &[], 14);
        assert!(!a.world.character_log.join("\n").contains("sight"), "the first test is at update 15");
        assert!(a.world.active_list.is_empty());
        watch(&mut a, &[], 16);
        let log = a.world.character_log.join("\n");
        assert!(log.contains("update 15: g1: sight (rule 20): can see Connor (a clear line; eye 1300"), "{log}");
        assert!(log.contains("g1: status:") && log.contains("Connor 5000 away"), "{log}");
        // g1 and g2 fill the two places; g3 (a team) takes g1's.
        assert_eq!(a.world.active_list, ["g2", "g3"], "{}", a.world.character_log.join("\n"));
        let log = a.world.character_log.join("\n");
        assert!(log.contains("g1: leaves the active list (rule 21): pushed off the active list by g3 (team windguys)"), "{log}");
        // Alarm radius 0: Connor is always farther than twice it: home.
        assert!(log.contains("put back on its home point (0, 0, 100) at once"), "{log}");
    }

    #[test]
    fn a_plain_object_blocks_the_sight_line_a_character_does_not() {
        let mut a = watchers(&[("g1", None, 0.0)]);
        // A wall of a box between them (type 0x41).
        let mut wall = crate::collide::BoxCollider { name: "cart".into(), min: [-3000.0, -100.0, 0.0], max: [3000.0, 100.0, 3000.0], placement: Placement { rotation: crate::door::identity().m, position: [0.0, -2500.0, 100.0] }, kind: Default::default() };
        wall.kind.collision_type = 0x41;
        watch(&mut a, std::slice::from_ref(&wall), 20);
        let log = a.world.character_log.join("\n");
        assert!(log.contains("g1: sight (rule 20): can't see Connor (blocked by object cart"), "{log}");
        assert!(a.world.active_list.is_empty());
        // A character's type (0x42) is not in the line's mask: no block.
        wall.kind.collision_type = 0x42;
        watch(&mut a, std::slice::from_ref(&wall), 31);
        assert_eq!(a.world.active_list, ["g1"], "{}", a.world.character_log.join("\n"));
        // Going off takes it off the list; Connor near (alarm 3,000:
        // within 6,000): it stays where it is.
        a.world.anims[0].character.as_mut().unwrap().ai.as_mut().unwrap().settings.alarm_radius = 3000.0;
        a.world.anims[0].player.base.position = [0.0, -1000.0, 100.0];
        a.world.characters_in_range.clear();
        watch(&mut a, &[], 32);
        assert!(a.world.active_list.is_empty());
        assert_eq!(a.world.anims[0].player.base.position, [0.0, -1000.0, 100.0]);
        assert!(a.world.character_log.join("\n").contains("went off (neither near nor far); Connor 4000 away (2 × alarm radius 6000)"));
    }

    /// M5 5a-5: a goblin walker (917 / 3,068) at (0, 0, 100) with the
    /// movement field `wander`, seeing Connor.
    fn wanderer(wander: kq8_data::characters::Wander) -> Active {
        let mut a = with_object("x\n", "x");
        let (mut c, mut p) = crate::character::tests::walker(917.0, 3068.0);
        p.name = "gob".into();
        c.bounds = Some(([-350.0, -800.0, 0.0], [350.0, 800.0, 1300.0]));
        let kq = kq8_data::kq_text::parse(b"[Gob]\nclassType=KQMonster\nanimFile=g.anm\n");
        let mut s = kq8_data::characters::AiSettings::from_keys(&kq8_data::characters::CharacterKeys::from_section(&kq[0]).unwrap());
        s.wanders = wander.wanders();
        s.wander = wander;
        s.alarm_radius = 1000.0;
        c.ai = Some(crate::character_ai::Ai::new(s, p.base.position, 1300.0, false));
        a.add_anims([AnimObject { player: p, script: None, gone: false, character: Some(Box::new(c)), translucency: None, boulder: None, lava_tile: None, push_tile: None }]);
        a.world.characters_in_range.insert("gob".into());
        a.world.connor_at = Some([20_000.0, 0.0, 100.0]);
        a
    }

    #[test]
    fn an_active_wanderer_follows_its_points() {
        // Rules 9–11: active → Move; the first point (its own position) is
        // reached at once, it turns to the second and walks there, then
        // back to the first.
        use kq8_data::characters::Wander;
        let mut a = wanderer(Wander::Loop(vec![[0.0, 0.0, -1.0], [0.0, -5000.0, -1.0]]));
        watch(&mut a, &[], 14);
        assert_eq!(a.world.anims[0].character.as_ref().unwrap().state, crate::character::State::Wait, "not active before the first sight test");
        watch(&mut a, &[], 18);
        let log = a.world.character_log.join("\n");
        assert!(log.contains("wander points (rule 10): loop: (0, 0) (0, -5000)"), "{log}");
        assert!(log.contains("state Move (from Wait; wandering"), "{log}");
        assert!(log.contains("point 1 reached (0 < 250); heads for point 2 (0, -5000), 5000 away"), "{log}");
        // 5,000 − 250 at 917 a second: about 5.2 s.
        watch(&mut a, &[], 18 + 15 * 6);
        let log = a.world.character_log.join("\n");
        assert!(log.contains("point 2 reached") && log.contains("heads for point 1 (0, 0)"), "{log}");
        assert!(!log.contains("is stuck"), "{log}");
        // It turns round (3.5 rad/s) and walks back.
        watch(&mut a, &[], 18 + 15 * 8);
        let y = a.world.anims[0].player.base.position[1];
        assert!(y > -4600.0, "on its way back: {y}");
    }

    #[test]
    fn an_active_character_fidgets_then_walks_on() {
        // Rules 15–18: the first fidget as soon as it is active, then Wait's
        // Stop and walking; the next due 2–12 s after the fidget ended; a
        // walking wanderer stops for it.
        use kq8_data::characters::Wander;
        let mut a = wanderer(Wander::Loop(vec![[0.0, 0.0, -1.0], [0.0, -50_000.0, -1.0]]));
        a.world.anims[0].player.movements.push(crate::named_anim::tests::movement("idle:react", 0.0, 1.0, false, false, vec![]));
        watch(&mut a, &[], 17);
        let log = a.world.character_log.join("\n");
        assert!(log.contains("idle time: fidget 'react' (1 of 1, at random) starts at once"), "{log}");
        assert!(!log.contains("state Move"), "no walking during the fidget: {log}");
        // The fidget lasts 1 s; then Stop, and walking on.
        watch(&mut a, &[], 40);
        let log = a.world.character_log.join("\n");
        let due_line = log.lines().find(|l| l.contains("fidget 'react' ended")).expect("ended");
        assert!(log.contains("'idle:react' ended in Wait: asks for Stop again"), "{log}");
        assert!(log.contains("state Move (from Wait; wandering"), "{log}");
        let secs: f64 = due_line.split("due in ").nth(1).unwrap().split(' ').next().unwrap().parse().unwrap();
        assert!((2.0..=12.0).contains(&secs), "{due_line}");
        // When it is due again it stops walking and fidgets.
        watch(&mut a, &[], 40 + ((secs + 1.0) * 15.0) as u64);
        let log = a.world.character_log.join("\n");
        assert!(log.contains("idle time: stops walking for a fidget"), "{log}");
        assert_eq!(log.matches("idle time: fidget 'react'").count(), 2, "{log}");
    }

    #[test]
    fn an_alarmed_character_chases_stops_at_reach_gives_up_and_goes_home() {
        // Rules 23–28 (the fight itself is the next study).
        use kq8_data::characters::Wander;
        let mut a = wanderer(Wander::None);
        {
            let ai = a.world.anims[0].character.as_mut().unwrap().ai.as_mut().unwrap();
            (ai.settings.alarm_radius, ai.settings.attack_dist, ai.settings.home_radius, ai.settings.chase_radius) = (4000.0, 1500.0, 3000.0, 6000.0);
        }
        a.world.connor_at = Some([0.0, -3500.0, 100.0]);
        watch(&mut a, &[], 16);
        let log = a.world.character_log.join("\n");
        assert!(log.contains("alarmed: sees Connor 3500 away, within its alarm radius 4000 (rule 23); reacts in"), "{log}");
        // Within 1 s it reacts: after him (walking or running).
        watch(&mut a, &[], 32);
        let log = a.world.character_log.join("\n");
        assert!(log.contains("state Move (from Wait; after Connor"), "{log}");
        // It stops within its attack distance, facing him.
        watch(&mut a, &[], 90);
        let log = a.world.character_log.join("\n");
        assert!(log.contains("within its attack distance 1500, and he has no forward / back key: stops, facing him") && log.contains("its attack is not due yet"), "{log}");
        let y = a.world.anims[0].player.base.position[1];
        assert!(y < -1900.0 && y > -2100.0, "1,500 short of him, give or take one update: {y}");
        // Connor runs far off (beyond twice the alarm radius): after the
        // chase timer it gives up and goes home, where it waits.
        a.world.connor_at = Some([0.0, -20_000.0, 100.0]);
        watch(&mut a, &[], 120);
        let log = a.world.character_log.join("\n");
        assert!(log.contains("gives up: Connor") && log.contains("beyond twice its alarm radius (rule 27); on its way home"), "{log}");
        watch(&mut a, &[], 300);
        let log = a.world.character_log.join("\n");
        assert!(log.contains("home reached (0, 0)"), "{log}");
        assert_eq!(a.world.anims[0].character.as_ref().unwrap().state, crate::character::State::Wait);
    }

    #[test]
    fn a_zombie_rises_chases_and_sinks_back() {
        // character-movement.md rules 28, 30 (M5 5a-8).
        let mut a = with_object("x\n", "x");
        let (_, mut p) = crate::character::tests::walker(511.0, 511.0);
        p.name = "zom".into();
        p.movements.push(crate::named_anim::tests::movement("birth", 0.0, 1.0, false, false, vec![]));
        p.movements.push(crate::named_anim::tests::movement("hide", 0.0, 1.0, false, false, vec![]));
        let mut c = crate::character::Character::new(false, 0x10, 1.0, true, false, true, 3);
        c.in_range = true;
        c.unborn = true;
        c.bounds = Some(([-350.0, -350.0, 0.0], [350.0, 350.0, 1750.0]));
        c.mover = Some(Box::new(crate::connor_mover::Mover::character(p.base.position, true, [-350.0, -350.0, 0.0], [350.0, 350.0, 1750.0], (0x42, 0x281F), (325.0, 325.0), -1)));
        let kq = kq8_data::kq_text::parse(b"[Zombie]\nclassType=KQMonster\nanimFile=zombie.anm\nwanders=0\n");
        let mut s = kq8_data::characters::AiSettings::from_keys(&kq8_data::characters::CharacterKeys::from_section(&kq[0]).unwrap());
        (s.alarm_radius, s.attack_dist, s.home_radius, s.chase_radius) = (4000.0, 1100.0, 8000.0, 12000.0);
        let mut ai = crate::character_ai::Ai::new(s, p.base.position, 1750.0, true);
        ai.has_birth = true;
        c.ai = Some(ai);
        a.add_anims([AnimObject { player: p, script: None, gone: false, character: Some(Box::new(c)), translucency: None, boulder: None, lava_tile: None, push_tile: None }]);
        a.world.characters_in_range.insert("zom".into());
        a.world.connor_at = Some([0.0, -3000.0, 100.0]);
        watch(&mut a, &[], 16);
        let log = a.world.character_log.join("\n");
        assert!(log.contains("alarmed: seen from underground within its alarm radius (rule 30)") && log.contains("rises in 1 s"), "{log}");
        assert!(a.world.anims[0].character.as_ref().unwrap().unborn, "still underground");
        watch(&mut a, &[], 32);
        let log = a.world.character_log.join("\n");
        assert!(log.contains("rises (rule 30): Connor 3000 away") && log.contains("'birth' starts at once"), "{log}");
        let c = a.world.anims[0].character.as_ref().unwrap();
        assert!(!c.unborn && c.state != crate::character::State::Birth);
        // After 'birth' it comes after him.
        watch(&mut a, &[], 60);
        assert!(a.world.character_log.join("\n").contains("state Move (from Wait; after Connor"));
        // Connor far away: it gives up, sinks back ('hide'), underground again.
        a.world.connor_at = Some([0.0, -50_000.0, 100.0]);
        watch(&mut a, &[], 140);
        let log = a.world.character_log.join("\n");
        assert!(log.contains("its list has hide: Birth, 'hide'") && log.contains("'hide' ended in Birth: underground again"), "{log}");
        assert!(a.world.anims[0].character.as_ref().unwrap().unborn);
        // When `hide` ended it left the list and is back on its home point.
        assert!(log.contains("underground (rule 30): its 'hide' ended; off the active list") && log.contains("on its home point (0, 0, 100)"), "{log}");
        assert!(a.world.active_list.is_empty());
        assert_eq!(a.world.anims[0].player.base.position, [0.0, 0.0, 100.0]);
        // Connor comes back within its alarm radius: it rises again by the
        // rising test (rule 30), from home.
        a.world.connor_at = Some([0.0, -3000.0, 100.0]);
        watch(&mut a, &[], 200);
        let log = a.world.character_log.join("\n");
        assert_eq!(log.matches("alarmed: seen from underground").count(), 2, "{log}");
        assert_eq!(log.matches("rises (rule 30)").count(), 2, "{log}");
        assert!(!a.world.anims[0].character.as_ref().unwrap().unborn);
    }

    #[test]
    fn within_reach_it_follows_a_connor_who_holds_a_move_key() {
        // Rule 25 (Q133 b, the user's check): it stops only while he has no
        // forward / back key.
        use kq8_data::characters::Wander;
        let mut a = wanderer(Wander::None);
        {
            let ai = a.world.anims[0].character.as_mut().unwrap().ai.as_mut().unwrap();
            (ai.settings.alarm_radius, ai.settings.attack_dist, ai.settings.home_radius, ai.settings.chase_radius) = (4000.0, 1500.0, 3000.0, 6000.0);
        }
        a.world.connor_at = Some([0.0, -3500.0, 100.0]);
        a.world.connor_move_key = true;
        // (He doesn't really move here: held long enough, it would walk
        // into him, be stuck and run off, rule 7.)
        watch(&mut a, &[], 70);
        let log = a.world.character_log.join("
");
        assert!(log.contains("within reach but moving (forward / back key): it follows him at reach"), "{log}");
        assert!(!log.contains("stops, facing him"), "{log}");
        // He lets go of the key: it stops.
        a.world.connor_move_key = false;
        watch(&mut a, &[], 73);
        let log = a.world.character_log.join("\n");
        assert!(log.contains("he has no forward / back key: stops, facing him"), "{log}");
    }

    /// goblin22 for the fight (M5 5c): the wanderer with `attack` (1 s,
    /// cut short until 0.1875, `Do` at 0.5), alarm 4,000, reach 1,500,
    /// stats 15 / 2 / 2 / 0 / 3, attack delay 1 s.
    fn fighter() -> Active {
        use crate::door::Cue;
        let mut a = wanderer(kq8_data::characters::Wander::None);
        let cue = |phase: f32, action: &str| Cue { phase, action: action.into() };
        let o = &mut a.world.anims[0];
        o.player.movements.push(crate::named_anim::tests::movement("attack", 0.0, 1.0, false, false, vec![cue(0.0, "interruptable 1"), cue(0.1875, "interruptable 0"), cue(0.5, "do")]));
        let c = o.character.as_mut().unwrap();
        c.fight = Some(crate::fight::Fight::new(crate::fight::tests::settings([15, 2, 2, 0, 3], 1.0)));
        let ai = c.ai.as_mut().unwrap();
        (ai.settings.alarm_radius, ai.settings.attack_dist, ai.settings.home_radius, ai.settings.chase_radius) = (4000.0, 1500.0, 3000.0, 6000.0);
        a
    }

    #[test]
    fn the_tower_skeleton_greets_connor_once_on_a_rope_and_hears_a_ranged_weapon() {
        // fighting.md 7a (T-4a).
        let mut a = fighter();
        let name = a.world.anims[0].player.name.clone();
        a.world.anims[0].character.as_mut().unwrap().tower = Some(crate::tower_skeleton::TowerSkeleton::new(Some(5000.0), None, None, 0.0));
        let tell = |a: &mut Active, old: &str, new: &str| {
            let now = a.world.now();
            a.world.queue.send(now, 0.0, &name, "StateChange", &["Connor".into(), old.into(), new.into()], "test");
            a.update();
        };
        tell(&mut a, "2", "4096");
        let log = a.world.fight_log.join("\n");
        assert!(log.contains("Connor goes on a rope the first time: the greeting"), "{log}");
        assert!(a.world.log.iter().any(|l| l.contains("speak") && l.contains("2000 16 0 18")), "{:?}", a.world.log);
        // Its line is not said in this test world: the greeting ends at
        // once; with no camera place known, the controls come back here.
        a.update();
        assert!(a.world.fight_log.join("\n").contains("no flight back (so no Cue 201), controls on (ours)"), "{:?}", a.world.fight_log);
        for _ in 0..4 {
            a.update();
        }
        assert!(a.world.fight_log.join("\n").contains("greeting (fighting.md 7a): the music mtower.aud"), "0.2 s later: {:?}", a.world.fight_log);
        tell(&mut a, "2", "4096");
        assert_eq!(a.world.fight_log.iter().filter(|l| l.contains("the greeting")).count(), 1, "only once");
        // A swap ending with a ranged weapon ready; one ending with none: nothing.
        a.world.weapon_mode = crate::weapons::WeaponMode::Ranged;
        tell(&mut a, "32", "2");
        a.world.weapon_mode = crate::weapons::WeaponMode::None;
        tell(&mut a, "32", "2");
        assert_eq!(a.world.fight_log.iter().filter(|l| l.contains("readies a ranged weapon")).count(), 1);
    }

    #[test]
    fn the_greeting_flies_the_camera_back_and_cue_201_from_connor_wakes_the_tower_skeleton() {
        // fighting.md 7a (Q195, U-2).
        let mut a = fighter();
        let name = a.world.anims[0].player.name.clone();
        a.world.anims[0].character.as_mut().unwrap().tower = Some(crate::tower_skeleton::TowerSkeleton::new(Some(5000.0), None, None, 0.0));
        a.world.anims[0].character.as_mut().unwrap().ai.as_mut().unwrap().settings.alarm_radius = 0.0;
        a.world.state_change_notify(&["KQMonster::stateChangeNotify".into(), name.clone(), "Connor".into()], "t");
        let cue201 = |a: &mut Active| {
            a.world.camera_flight_ended();
            a.update();
            a.update();
        };
        // Before the greeting: passed on, but nothing.
        cue201(&mut a);
        let log = a.world.fight_log.join("\n");
        assert!(log.contains("before its greeting: nothing"), "{log}");
        assert!(a.world.log.iter().any(|l| l.contains("passed on to his state-change list") && l.contains(&name)), "{:?}", a.world.log);
        // The greeting with the camera's place known: the cut, then the flight back.
        a.world.camera_at = Some([100.0, -6000.0, 2000.0]);
        let now = a.world.now();
        a.world.queue.send(now, 0.0, &name, "StateChange", &["Connor".into(), "2".into(), "4096".into()], "test");
        a.update();
        assert!(a.world.log.iter().any(|l| l.contains("move KQCamera 0 ")), "the cut: {:?}", a.world.log);
        a.update();
        assert!(a.world.log.iter().any(|l| l.contains("KQCamera::addCamLoc 100 -6000 2000 1")), "{:?}", a.world.log);
        assert!(a.world.log.iter().any(|l| l.contains("KQCamera::flyToCamLoc")), "{:?}", a.world.log);
        // The flight's end: its real alarm radius.
        cue201(&mut a);
        let log = a.world.fight_log.join("\n");
        assert!(log.contains("after its greeting: the camera follows Connor, controls on") && log.contains("-> 5000 (realAlarm)"), "{log}");
        assert_eq!(a.world.anims[0].character.as_ref().unwrap().ai.as_ref().unwrap().settings.alarm_radius, 5000.0);
    }

    #[test]
    fn tower_cue50_second_cuts_to_connor_follows_and_pops_music_after_death() {
        // fighting.md 7a (Q197): Cue 50 #2 cuts in front of Connor (-Y),
        // follows him, finishes death, and queues KQMusic::pop 0.2 s later.
        use crate::character::state_number::*;
        assert_eq!((TILE2, TILE3, SCALES, FALL), (16_384, 65_536, 131_072, 262_144));

        let mut a = fighter();
        let name = a.world.anims[0].player.name.clone();
        a.world.anims[0].character.as_mut().unwrap().tower = Some(crate::tower_skeleton::TowerSkeleton::new(Some(5000.0), None, None, 0.0));
        a.world.anims[0].character.as_mut().unwrap().tower.as_mut().unwrap().fall = Some(crate::tower_skeleton::FallStage::Waiting);
        a.world.connor_at = Some([1000.0, 2000.0, 500.0]);
        a.world.connor_heading = 0.0; // faces -Y

        // Cue 50 #1: scream part 2 only.
        let now = a.world.now();
        a.world.queue.send(now, 0.0, &name, "KQCueEvent", &["50".into(), "0".into()], "test");
        a.update();
        assert!(a.world.music.is_empty());

        // Cue 50 #2: cut to (1000, -3000, 1500), follow Connor, death finishes.
        a.world.requests.clear();
        let now = a.world.now();
        a.world.queue.send(now, 0.0, &name, "KQCueEvent", &["50".into(), "0".into()], "test");
        a.update();
        assert!(a.world.anims[0].gone, "death_ended marks skeleton gone on Cue 50 #2");
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::Move { who, position, .. } if who == "KQCamera" && (position[0] - 1000.0).abs() < 1.0 && (position[1] + 3000.0).abs() < 1.0 && (position[2] - 1500.0).abs() < 1.0)), "{:?}", a.world.requests);
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::CameraFollow { connor: true, .. })));
        assert!(a.world.music.is_empty(), "KQMusic::pop waits 0.2 s");

        // +0.2 s in game time (3 updates at 15 Hz) -> MusicRequest::Pop("mtower.aud")
        // even though the skeleton is marked gone.
        for _ in 0..2 {
            a.update();
        }
        assert!(a.world.music.is_empty(), "not before 0.2 s");
        a.update();
        assert_eq!(a.world.music, [MusicRequest::Pop(crate::tower_skeleton::MUSIC.into())], "{:?}", a.world.music);
    }

    #[test]
    fn a_character_attacks_at_once_then_every_swing_plus_its_delay() {
        // fighting.md rules 6–10 and the Do instead of rule 11b (M5 5c-3).
        let mut a = fighter();
        a.world.connor_at = Some([0.0, -3500.0, 100.0]);
        watch(&mut a, &[], 200);
        let log = a.world.fight_log.join("
");
        let starts: Vec<u64> = a.world.fight_log.iter().filter(|l| l.contains(": attack (rule 7,")).map(|l| l["update ".len()..].split(':').next().unwrap().parse().unwrap()).collect();
        assert!(log.contains("attack (rule 7, moving)") && log.contains("attack time 0.00 -> never"), "the first comes at once, from Move: {log}");
        assert!(log.contains("attack (rule 7, standing)"), "then standing (no key held): {log}");
        assert!(log.contains("Do (Attack at phase 0.5"), "{log}");
        assert!(log.contains("'Attack' ended: next attack due at") && log.contains("now + attackDelay 1 s"), "{log}");
        assert!(starts.len() >= 3, "{log}");
        // Between two swings: its length (1 s) + the delay (1 s), give or
        // take the update it starts in.
        for w in starts.windows(2).skip(1) {
            assert!((29..=32).contains(&(w[1] - w[0])), "{starts:?}
{log}");
        }
        // Rule 11b's Do instead: no stop while the swing from Move plays.
        let first = a.world.character_log.iter().position(|l| l.contains("attack (rule 7, moving)")).unwrap();
        let ended = a.world.character_log.iter().position(|l| l.contains("'Attack' ended")).unwrap();
        assert!(!a.world.character_log[first..ended].iter().any(|l| l.contains("stops, facing him")), "{log}");
    }

    #[test]
    fn its_swings_hurt_connor_until_he_dies() {
        // fighting.md rules 13, 16, 18, 29 (M5 5c-4): a zombie's 15.
        let mut a = fighter();
        a.world.anims[0].character.as_mut().unwrap().fight.as_mut().unwrap().stats.0[1] = 15;
        a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 0, 0, 0]), level: 1 });
        a.world.connor_at = Some([0.0, -3500.0, 100.0]);
        watch(&mut a, &[], 600);
        let log = a.world.fight_log.join("
");
        assert!(log.contains("Do (Attack at phase 0.5333): hits Connor: distance") && log.contains("hand damage 15, Normal"), "{log}");
        assert!(log.contains("Connor: hit by gob, Normal: D 15, R "), "{log}");
        assert!(log.contains("first empty-handed hit by gob: help: built-in tip #140"), "{log}");
        assert_ne!(a.world.help.tip_bits & crate::help::TIP_EMPTY_HAND_HIT, 0);
        assert!(log.contains("is below 0: his dying state, kind Normal"), "{log}");
        assert!(a.world.connor_stats.unwrap().stats.0[0] < 0);
        assert!(a.world.connor_dying);
        // While dying, hits are ignored (the requests are taken by the
        // viewer, so here they pile up: one ConnorDies only).
        assert_eq!(a.world.requests.iter().filter(|r| matches!(r, Request::ConnorDies { .. })).count(), 1);
        assert!(log.contains("ignored, he is dying (rule 29)"), "{log}");
    }

    #[test]
    fn a_swing_misses_when_connor_is_behind_it() {
        // Rule 13: the front half. Connor stands right behind it, within
        // reach; it can't turn (noTurn), so its swings miss.
        let mut a = fighter();
        a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 0, 0, 0]), level: 1 });
        a.world.anims[0].character.as_mut().unwrap().no_turn = true;
        a.world.connor_at = Some([0.0, 1000.0, 100.0]);
        watch(&mut a, &[], 120);
        let log = a.world.fight_log.join("
");
        assert!(log.contains("gob missing Connor, too far away: miss, not in its front half: distance 1000, reach 1500"), "{log}");
        assert!(!log.contains("hits Connor"), "{log}");
        assert_eq!(a.world.connor_stats.unwrap().stats.0[0], 10);
    }

    #[test]
    fn connor_s_do_hits_his_target_misses_or_hits_dead_air() {
        // fighting.md rules 39-41, 16 (M5 5c-5).
        let mut a = fighter();
        a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 0, 0, 0]), level: 1 });
        a.world.connor_fight = Some(crate::fight::ConnorFight { ouch_sound: "conrow3.aud".into(), min_damage_factor: 0.75, max_damage_factor: 4.0, fp_list: None, short_lists: vec![], short_fp_lists: vec![], long_lists: vec![], long_fp_lists: vec![], shoot_offsets: vec![], start_projectile: None, start_offset: [0.0; 3] });
        // The goblin at (0, 0, 100); Connor 2,000 south of it, facing it
        // (heading pi faces +y).
        let from = [0.0, -2000.0, 100.0];
        a.world.connor_do(from, std::f32::consts::PI, 2350.0, Some("gob"), false, "attack");
        let log = a.world.fight_log.join("\n");
        assert!(log.contains("hits gob: distance 2000, reach 2350") && log.contains("hand damage 10 = 10, Normal"), "{log}");
        assert!(log.contains("gob: hit by Connor, Normal: D 10, R "), "{log}");
        let h = a.world.anims[0].character.as_ref().unwrap().fight.as_ref().unwrap().stats.0[0];
        assert!((3..=7).contains(&h), "15 - (8 to 12): {h}");
        // Facing away: a miss; no target: dead air.
        a.world.connor_do(from, 0.0, 2350.0, Some("gob"), false, "attack");
        a.world.connor_do(from, std::f32::consts::PI, 2350.0, None, false, "attack");
        let log = a.world.fight_log.join("\n");
        assert!(log.contains("Connor missing gob, too far away: miss, not in its front half"), "{log}");
        assert!(log.contains("no target: he hits dead air"), "{log}");
        // The big swing: x 0.75 to 4, cut.
        a.world.connor_do(from, std::f32::consts::PI, 2350.0, Some("gob"), true, "attack2");
        assert!(a.world.fight_log.join("\n").contains("(the big swing, 0.75 to 4, cut)"));
    }

    #[test]
    fn first_non_chicken_kill_in_daventry_queues_madness_remark_once() {
        let mut dc = fighter();
        dc.world.world_name = "DeadCity".into();
        dc.world.death_ended(0, 1.0);
        assert!(!dc.world.first_kill_remark);
        assert!(!dc.world.talk.is_talking(CONNOR));

        let mut ck = fighter();
        ck.world.world_name = "Daventry".into();
        ck.world.anims[0].character.as_mut().unwrap().fight.as_mut().unwrap().settings.type_name = "chicken".into();
        ck.world.death_ended(0, 1.0);
        assert!(!ck.world.first_kill_remark);
        assert!(!ck.world.talk.is_talking(CONNOR));

        let mut dv = fighter();
        dv.world.world_name = "Daventry".into();
        dv.world.death_ended(0, 1.0);
        assert!(dv.world.first_kill_remark);
        assert!(dv.world.talk.is_talking(CONNOR));
        assert!(dv.world.fight_log.join("\n").contains("first kill in Daventry") && dv.world.talk.log.join("\n").contains("1000 0 0 62 1"));

        let j = crate::journey::Journey::take(&dv.world, &dv.scripts.vars, "Daventry");
        assert!(j.first_kill_remark);
        let mut dv2 = fighter();
        dv2.world.world_name = "Daventry".into();
        j.give(&mut dv2.world, &mut dv2.scripts.vars);
        assert!(dv2.world.first_kill_remark);
        dv2.world.death_ended(0, 2.0);
        assert!(!dv2.world.talk.is_talking(CONNOR));
    }

    /// The goblin with a `react` (0.6 s, one-shot) added, health 500 so it
    /// never dies, Connor 1,400 south of it standing.
    fn hit_goblin() -> Active {
        let mut a = fighter();
        let o = &mut a.world.anims[0];
        let mut react = crate::named_anim::tests::movement("react", 0.0, 1.0, false, false, vec![]);
        react.play_time = 0.6;
        o.player.movements.push(react);
        o.character.as_mut().unwrap().fight.as_mut().unwrap().stats.0[0] = 500;
        a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 0, 0, 0]), level: 1 });
        a.world.connor_at = Some([0.0, -1400.0, 100.0]);
        a
    }

    #[test]
    fn a_hit_character_flinches_or_says_ouch_and_runs_after_connor() {
        // fighting.md rules 22-24, 26 (M5 5c-6).
        let mut a = hit_goblin();
        watch(&mut a, &[], 40);
        let from = [0.0, -1400.0, 100.0];
        let mut flinches = 0;
        let mut ouches = 0;
        for k in 0..40 {
            watch(&mut a, &[], 40 + k * 5);
            let last = a.world.fight_log.len();
            a.world.connor_do(from, std::f32::consts::PI, 2350.0, Some("gob"), false, "attack");
            let new = a.world.fight_log[last..].join("\n");
            flinches += new.matches("flinches: 'React'").count();
            ouches += new.matches("ouch sound sword.aud").count();
        }
        let log = a.world.fight_log.join("\n");
        assert!(flinches > 0 && ouches > 0, "{log}");
        assert!(log.contains("chase timer 5 s, hit count 1 (rule 22)"), "{log}");
        assert!(log.contains("the alarm with run (rule 26): gob (hit count 2, chase timer 10 s"), "{log}");
        assert!(log.contains("its last flinch ended") || log.contains("can't be cut short"), "a flinch refused at some point: {log}");
        assert!(log.contains("its flinch 'React' ended: no flinch for 2 s"), "{log}");
        // Never two flinches starting within 2 s of a flinch's end: with
        // hits every 5 updates (1/3 s) and a 0.6 s flinch, at most one in
        // about every 2.6 s.
        let starts: Vec<u64> = a.world.fight_log.iter().filter(|l| l.contains("flinches: 'React'")).map(|l| l["update ".len()..].split(':').next().unwrap().parse().unwrap()).collect();
        for w in starts.windows(2) {
            assert!(w[1] - w[0] >= 39, "{starts:?}");
        }
        assert!(a.world.anims[0].character.as_ref().unwrap().ai.as_ref().unwrap().hit_count >= 2, "the alarm with run: hit count 2 at least");
    }

    #[test]
    fn hit_unseen_with_no_team_it_runs_with_no_target() {
        // fighting.md rule 28 (M5 5c-6): it could not see him.
        let mut a = hit_goblin();
        a.world.connor_at = Some([0.0, -3000.0, 100.0]);
        {
            let ai = a.world.anims[0].character.as_mut().unwrap().ai.as_mut().unwrap();
            ai.settings.alarm_radius = 1500.0;
        }
        watch(&mut a, &[], 20);
        assert!(a.world.anims[0].character.as_ref().unwrap().ai.as_ref().unwrap().active, "active by its first sight test");
        a.world.anims[0].character.as_mut().unwrap().ai.as_mut().unwrap().sees = false;
        a.world.hit_character(0, "Connor", 10, crate::fight::HitKind::Normal);
        let log = a.world.fight_log.join("\n");
        assert!(log.contains("hit while not alarmed, no team: runs with no target, fighting.md rule 28"), "{log}");
        assert!(a.world.anims[0].character.as_ref().unwrap().ai.as_ref().unwrap().hunting);
        // It heads for the point 0.52 rad anticlockwise off the line to
        // him; within its alarm radius it is alarmed with no delay.
        watch(&mut a, &[], 120);
        let log = a.world.fight_log.join("\n");
        assert!(log.contains("alarmed while hunting: no reaction delay (fighting.md rule 28)"), "{}", a.world.character_log.join("
"));
    }

    #[test]
    fn a_character_dies_then_gives_experience_a_corpse_and_goes() {
        // fighting.md rules 30, 32, 33 (M5 5c-7).
        let mut a = fighter();
        let o = &mut a.world.anims[0];
        o.player.movements.push(crate::named_anim::tests::movement("die", 0.0, 1.0, false, false, vec![]));
        let f = o.character.as_mut().unwrap().fight.as_mut().unwrap();
        f.settings.dead_dts = Some("g2dead.kqs".into());
        a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 0, 0, 0]), level: 1 });
        a.world.connor_at = Some([0.0, -1400.0, 100.0]);
        watch(&mut a, &[], 40);
        a.world.hit_character(0, "Connor", 100, crate::fight::HitKind::Normal);
        let c = a.world.anims[0].character.as_ref().unwrap();
        assert_eq!((c.state, c.collision_type, c.collision_mask, c.gravity), (crate::character::State::Die, 0, 0, false));
        assert_eq!(c.fight.as_ref().unwrap().stats.0[0], 0);
        assert!(!a.world.active_list.iter().any(|n| n == "gob"));
        // It never changes state again; hits only take health.
        assert!(a.test_command("KQMonster::setState gob Wait", "t").is_some());
        assert_eq!(a.world.anims[0].character.as_ref().unwrap().state, crate::character::State::Die);
        a.world.hit_character(0, "Connor", 10, crate::fight::HitKind::Normal);
        assert!(a.world.fight_log.join("\n").contains("it is dying: nothing else (rule 21)"));
        assert_eq!(a.test_command("exist gob", "t").as_deref(), Some("0"), "dying: still there");
        // Experience only when the death movement ends (1 s).
        assert_eq!(a.world.connor_stats.unwrap().stats.0[4], 0);
        watch(&mut a, &[], 60);
        let log = a.world.fight_log.join("\n");
        assert!(log.contains("its death ended (rule 32): Connor gets its experience 3"), "{log}");
        assert_eq!(a.world.connor_stats.unwrap().stats.0[4], 3);
        assert_eq!(a.world.corpses.len(), 1);
        assert_eq!((a.world.corpses[0].shape.as_str(), a.world.corpses[0].position), ("g2dead.kqs", a.world.anims[0].player.base.position));
        assert!(a.world.anims[0].gone);
        assert!(log.contains("first kill (type goblin2)"), "{log}");
        assert!(log.contains("no script: Die Normal not called"), "{log}");
        // anim-scripts.md rule 38 (Q162): removed after its Die; the
        // corpse has no name of its own.
        assert_eq!(a.test_command("exist gob", "t").as_deref(), Some("1"));
    }

    /// fighting.md rules 31, 31a (C-2): a goblin dropping a crossbow
    /// (named like a part of its die movement) and coins; dies, runs to
    /// the death's end. Returns it and the part's place in the last frame.
    fn weapon_dropper() -> (Active, kq8_data::shape::Transform) {
        use kq8_data::shape::Transform;
        let mut a = fighter();
        let rows = [("INVITEM_SmCrossbow", "LongWeapon", "scbow.kqs"), ("INVITEM_SilverCoins", "Money", "coin.kqs")];
        let mut text = format!("[InventoryItemTypeList]\nnumItems={}\n", rows.len());
        for (n, (name, cat, shape)) in rows.iter().enumerate() {
            text.push_str(&format!("item{n}=\tKQInventoryItemType\t{name}\t{n}\t0\t0\t0\t0\t0\t0\t{cat}\tIDBMP_X\t1 0 0 1\tNoModeChange\t0\t1\tnone\tnone\tnone\t{shape}\tnone\t1\t256\n"));
        }
        a.world.items = crate::item::Items::new(kq8_data::items::ItemTypes::parse(text.as_bytes()).0, []);
        // `scbow.kqs`'s body (kq8 shape-parts): half a turn about z.
        a.world.items.set_bodies([("SCBOW.kqs".to_string(), Transform { flags: 0, m: [[-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]], p: [-2.0, 214.1, 0.0] })]);
        // The die movement: the crossbow part falls from the hand to the
        // ground, a quarter turn about z in the last frame.
        let start = Transform { flags: 0, m: crate::door::identity().m, p: [-565.0, -20.0, 478.0] };
        let last = Transform { flags: 0, m: [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]], p: [-550.0, -415.0, -48.0] };
        let mut die = crate::named_anim::tests::movement("die", 0.0, 1.0, false, false, vec![]);
        die.frame_parts = (0..16).map(|k| vec![("body".to_string(), start), ("SmCrossbow".to_string(), if k == 15 { last } else { start })]).collect();
        let o = &mut a.world.anims[0];
        o.player.movements.push(die);
        let f = o.character.as_mut().unwrap().fight.as_mut().unwrap();
        f.settings.drops = vec![kq8_data::characters::ItemEntry { name: "INVITEM_SmCrossbow".into(), quantity: 1 }, kq8_data::characters::ItemEntry { name: "INVITEM_SilverCoins".into(), quantity: 3 }];
        a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 0, 0, 0]), level: 1 });
        a.world.connor_at = Some([0.0, -1400.0, 100.0]);
        watch(&mut a, &[], 40);
        a.world.hit_character(0, "Connor", 100, crate::fight::HitKind::Normal);
        // Rule 31: the coins fly at once; the crossbow is not made yet.
        let log = a.world.item_log.join("\n");
        assert!(log.contains("INVITEM_SmCrossbow x1: names a part of 'Die' frame 0: kept for the die movement's end, not thrown (rule 31a)"), "{log}");
        assert_eq!(a.world.flights.len(), 1, "{log}");
        assert_eq!(a.world.items.objects.iter().map(|o| o.kind.as_str()).collect::<Vec<_>>(), ["INVITEM_SilverCoins"]);
        // A movement waiting starts when the death ends (as `Stop` does
        // in Dead City): the weapon still goes on the die movement's last
        // frame.
        a.world.anims[0].player.waiting = Some("attack".into());
        watch(&mut a, &[], 60);
        assert_eq!(a.world.anims[0].player.movement_name(), "attack");
        let base = a.world.anims[0].player.base;
        let owner = Transform { flags: 0, m: base.rotation, p: base.position };
        (a, crate::door::chain(&owner, &last))
    }

    #[test]
    fn a_dying_characters_weapon_is_laid_where_the_death_leaves_it() {
        let (mut a, part) = weapon_dropper();
        // Rule 31a.1: made at the end, its body on the part.
        let bow = a.world.items.objects.iter().find(|o| o.kind == "INVITEM_SmCrossbow").cloned().expect("made at the end");
        let at = bow.placement().unwrap();
        let body_at = at.to_world([-2.0, 214.1, 0.0]);
        assert!((0..3).all(|k| (body_at[k] - part.p[k]).abs() < 0.5), "{body_at:?} vs {:?}", part.p);
        // Its x axis: the body's (−x) turned by the part's quarter turn.
        let x = at.direction_to_world([-1.0, 0.0, 0.0]);
        let want = std::array::from_fn::<f32, 3, _>(|k| part.m[0][k]);
        assert!((0..3).all(|k| (x[k] - want[k]).abs() < 1e-4), "{x:?} vs {want:?}");
        assert_eq!(a.world.flights.iter().filter(|f| f.item == bow.name).count(), 0, "not thrown");
        assert_eq!(a.scripts.vars.get("NewInvItem"), Some(bow.name.as_str()));
        // Rule 31a.2, 31a.3: the line is free: it stays exactly there.
        assert_eq!(a.world.laid_checks.len(), 1);
        a.world.laid_checks_step(&FlatGround, &[], &[]);
        let log = a.world.item_log.join("\n");
        assert!(log.contains("it stays there, no throw, no fall (rule 31a.3)"), "{log}");
        assert_eq!(a.world.items.get(&bow.name).unwrap().placement(), Some(at));
        assert!(a.world.laid_checks.is_empty() && a.world.flights.iter().all(|f| f.item != bow.name));
    }

    #[test]
    fn a_laid_weapon_behind_a_wall_is_thrown_instead() {
        let (mut a, _) = weapon_dropper();
        let feet = a.world.anims[0].player.placement().position;
        let bow = a.world.items.objects.iter().find(|o| o.kind == "INVITEM_SmCrossbow").unwrap().name.clone();
        let lying = a.world.items.get(&bow).unwrap().placement().unwrap().position;
        // A wall halfway between the item and the feet, 1,000 up.
        let mid: [f32; 3] = std::array::from_fn(|k| (lying[k] + feet[k]) / 2.0);
        let mut kind = crate::collide::ColliderKind::default();
        kind.collision_type = 1;
        let wall = crate::collide::BoxCollider { name: "wall".into(), min: [-30.0, -30.0, 0.0], max: [30.0, 30.0, 3000.0], placement: Placement { rotation: crate::door::identity().m, position: [mid[0], mid[1], feet[2]] }, kind };
        a.world.laid_checks_step(&FlatGround, &[], &[wall]);
        let log = a.world.item_log.join("\n");
        assert!(log.contains("line test blocked by object wall: thrown instead (rule 31a.2)"), "{log}");
        assert_eq!(a.world.flights.iter().filter(|f| f.item == bow).map(|f| f.from).collect::<Vec<_>>(), [feet], "thrown from the feet");
    }

    #[test]
    fn inv_in_connors_special_list_lays_a_real_item_on_the_named_part() {
        // anim-scripts.md rule 16 (Q167; C-3): the roof kill's
        // `Inv,SmCrossBow`: no throw, no line test, no NewInvItem.
        use kq8_data::shape::Transform;
        let (mut a, _) = weapon_dropper();
        let (flights, checks) = (a.world.flights.len(), a.world.laid_checks.len());
        a.scripts.vars.set("NewInvItem", "before".into());
        let owner = Transform { flags: 0, m: kq8_data::objects::rotation([0.0, 0.0, -1.57]), p: [224700.0, 183000.0, 8160.0] };
        let part = Transform { flags: 0, m: [[-0.939, 0.270, -0.215], [-0.329, -0.888, 0.321], [-0.104, 0.372, 0.922]], p: [1990.1, 2108.3, 66.1] };
        let on = crate::door::chain(&owner, &part);
        let line = a.world.lay_inv_item("SmCrossBow", Some(on), &owner, "'hdthree' frame 54");
        assert!(line.contains("its body part on part 'SmCrossBow' of 'hdthree' frame 54"), "{line}");
        let bow = a.world.items.objects.last().unwrap().clone();
        assert_eq!((bow.kind.as_str(), bow.quantity), ("INVITEM_SmCrossbow", 1));
        let body_at = bow.placement().unwrap().to_world([-2.0, 214.1, 0.0]);
        assert!((0..3).all(|k| (body_at[k] - on.p[k]).abs() < 1.0), "{body_at:?} vs {:?}", on.p);
        assert_eq!((a.world.flights.len(), a.world.laid_checks.len()), (flights, checks), "no throw, no line test");
        a.update();
        assert_eq!(a.scripts.vars.get("NewInvItem"), Some("before"));
        // No such part: his place and turn, 750 up.
        let line = a.world.lay_inv_item("SmCrossBow", None, &owner, "'stop' frame 0");
        assert!(line.contains("no part 'SmCrossBow' in 'stop' frame 0"), "{line}");
        let p = a.world.items.objects.last().unwrap().placement().unwrap().position;
        assert_eq!(p, [224700.0, 183000.0, 8910.0]);
    }

    #[test]
    fn killed_before_its_first_update_it_reports_leaving_no_state_as_0() {
        // characters.md rule 16a (Q163, B-8): `bossprig.cs` registers for
        // itself in `Init` and waits for `$5 == 8`; killed before any
        // update, the message is 0 -> 8.
        let mut a = fighter();
        a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 0, 0, 0]), level: 1 });
        assert_eq!(a.world.anims[0].character.as_ref().unwrap().state, crate::character::State::None);
        a.world.state_change_notify(&["KQMonster::stateChangeNotify".into(), "gob".into(), "gob".into()], "t");
        assert!(a.world.console_kill("gob").is_ok());
        a.world.state_changes();
        let log = a.take_log().join("\n");
        assert!(log.contains("gob: state 0 -> 8: StateChange to gob"), "{log}");
    }

    #[test]
    fn the_console_kill_dies_as_from_a_hit_once() {
        // The viewer console's `kill` (ours): rule 30's death, no alarm.
        let mut a = fighter();
        a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 0, 0, 0]), level: 1 });
        assert_eq!(a.world.console_kill("GOB"), Ok("gob".to_string()));
        let c = a.world.anims[0].character.as_ref().unwrap();
        assert_eq!(c.state, crate::character::State::Die);
        assert_eq!(c.fight.as_ref().unwrap().last_kind, Some(crate::fight::HitKind::Normal));
        assert!(a.world.console_kill("gob").unwrap_err().contains("already dying"));
        assert!(a.world.console_kill("nobody").unwrap_err().contains("no character"));
    }

    #[test]
    fn die_now_skips_the_movement_and_fire_leaves_no_corpse() {
        // Rules 30, 32: `setState <name> Die now`; a Fire kill burns away.
        let mut a = fighter();
        a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 0, 0, 0]), level: 1 });
        a.world.anims[0].character.as_mut().unwrap().fight.as_mut().unwrap().last_kind = Some(crate::fight::HitKind::Fire);
        a.test_command("KQMonster::setState gob Die now", "t");
        let log = a.world.fight_log.join("\n");
        assert!(log.contains("Die now: no movement") && log.contains("no corpse (Fire: burnt away)"), "{log}");
        assert!(a.world.anims[0].gone && a.world.corpses.is_empty());
    }

    #[test]
    fn the_hand_weapon_slot_readies_and_puts_away() {
        // inventory.md rule 9, fighting.md rule 39 (M5 5c-5; putting it
        // away with a second click is our stand-in).
        let mut a = with_object("x\n", "x");
        assert_eq!(crate::connor_inventory::ready_hand_weapon(&mut a.world, "INVITEM_Fists").split(':').next(), Some("readies INVITEM_Fists"));
        assert_eq!(a.world.weapon_ready.as_deref(), Some("INVITEM_Fists"));
        assert!(crate::connor_inventory::ready_hand_weapon(&mut a.world, "INVITEM_Fists").starts_with("puts INVITEM_Fists away"));
        assert_eq!(a.world.weapon_ready, None);
    }

    #[test]
    fn weapon_requests_are_taken_standing_or_moving_and_scripts_ask_too() {
        // ranged-weapons.md rules 1-5, 9 (M5 5f-3).
        use crate::weapons::{Ask, Request, WeaponMode};
        let mut a = with_object("x\n", "x");
        let r = |ask: Ask| Request { ask, how: "t".into() };
        // Delete at the start: his fists (no hand weapon carried here).
        let ch = a.world.take_weapon_request(&r(Ask::Draw), Ok(()), false).unwrap();
        assert_eq!((ch.from, ch.to, ch.to_item.as_deref()), (WeaponMode::None, WeaponMode::Hand, Some("INVITEM_Fists")));
        assert_eq!((a.world.weapon_mode, a.world.weapon_ready.as_deref()), (WeaponMode::Hand, Some("INVITEM_Fists")));
        // Delete again: no real ranged weapon: nothing.
        assert!(a.world.take_weapon_request(&r(Ask::Draw), Ok(()), false).is_none());
        // Alt while jumping: dropped, not kept (rule 5).
        assert!(a.world.take_weapon_request(&r(Ask::Away), Err("mode Jump".into()), false).is_none());
        assert_eq!(a.world.weapon_mode, WeaponMode::Hand);
        assert!(a.world.fight_log.join("\n").contains("dropped, he is not standing or moving (mode Jump) (rule 5)"));
        // handsOff: ignored.
        assert!(a.world.take_weapon_request(&r(Ask::Away), Ok(()), true).is_none());
        // A script: setDoMode 4 asks, whatever his state.
        assert_eq!(a.test_command("KQConner::setDoMode 4", "t").as_deref(), Some("0"));
        let req = a.world.weapon_requests.remove(0);
        let ch = a.world.take_weapon_request(&req, Err("mode Special".into()), false).unwrap();
        assert!(ch.script && ch.to == WeaponMode::None && a.world.weapon_ready.is_none());
        assert_eq!(a.test_command("KQConner::getDoMode", "t").as_deref(), Some("4"));
    }

    #[test]
    fn the_tile_state_puts_the_weapon_away_itself() {
        // tile-puzzle.md rule 7 (G-1): no request; the mode and the item
        // become none at once; nothing ready: nothing.
        use crate::weapons::{Ask, Request, WeaponMode};
        let mut a = with_object("x\n", "x");
        assert!(a.world.put_weapon_away("t").is_none());
        a.world.take_weapon_request(&Request { ask: Ask::Draw, how: "t".into() }, Ok(()), false).unwrap();
        let ch = a.world.put_weapon_away("t").unwrap();
        assert_eq!((ch.from, ch.to, ch.from_item.as_deref(), ch.to_item), (WeaponMode::Hand, WeaponMode::None, Some("INVITEM_Fists"), None));
        assert_eq!((a.world.weapon_mode, a.world.weapon_ready.clone()), (WeaponMode::None, None));
        assert!(a.world.weapon_requests.is_empty() && !a.world.last_away_ranged);
        assert_eq!(a.test_command("KQConner::getDoMode", "t").as_deref(), Some("4"));
    }

    #[test]
    fn go_home_and_the_radius_commands() {
        // Rules 23, 27, 29.
        let mut a = wanderer(kq8_data::characters::Wander::None);
        assert_eq!(a.test_command("KQMonster::setAlarmRadius gob 4500", "t").as_deref(), Some("0"));
        assert_eq!(a.test_command("KQMonster::setChaseRadius gob 100", "t").as_deref(), Some("0"));
        assert_eq!(a.test_command("KQMonster::setHomeRadius gob 6000", "t").as_deref(), Some("0"));
        let s = a.world.anims[0].character.as_ref().unwrap().ai.as_ref().unwrap().settings.clone();
        assert_eq!((s.alarm_radius, s.chase_radius, s.home_radius), (4500.0, 100.0, 6000.0));
        // goHome: never alarmed until goHome 0.
        a.world.connor_at = Some([0.0, -2000.0, 100.0]);
        assert_eq!(a.test_command("KQMonster::goHome gob", "t").as_deref(), Some("0"));
        watch(&mut a, &[], 40);
        assert!(!a.world.character_log.join("\n").contains("alarmed:"));
        assert_eq!(a.test_command("KQMonster::goHome gob 0", "t").as_deref(), Some("0"));
        watch(&mut a, &[], 46);
        assert!(a.world.character_log.join("\n").contains("alarmed: sees Connor 2000 away"), "{}", a.world.character_log.join("\n"));
    }

    #[test]
    fn patrol_and_random_points() {
        use kq8_data::characters::Wander;
        let kq = kq8_data::kq_text::parse(b"[Gob]\nclassType=KQMonster\nanimFile=g.anm\n");
        let mut s = kq8_data::characters::AiSettings::from_keys(&kq8_data::characters::CharacterKeys::from_section(&kq[0]).unwrap());
        s.wander = Wander::Patrol(vec![[1.0, 0.0, 0.0], [2.0, 0.0, 0.0], [3.0, 0.0, 0.0], [4.0, 0.0, 0.0]]);
        let mut ai = crate::character_ai::Ai::new(s, [0.0; 3], 1300.0, false);
        let (r, _) = ai.make_route([0.0; 3], &mut || 0.5);
        assert_eq!(r.iter().map(|p| p[0]).collect::<Vec<_>>(), [1.0, 2.0, 3.0, 4.0, 3.0, 2.0, 1.0]);
        ai.settings.wander = Wander::Random;
        ai.settings.alarm_radius = 1000.0;
        let mut k = 0.0;
        let (r, _) = ai.make_route([100.0, 200.0, 0.0], &mut || {
            k += 0.25;
            k % 1.0
        });
        assert_eq!(r.len(), 4);
        assert_eq!(r[0], [100.0, 200.0]);
        for p in &r[1..] {
            let d = ((p[0] - 100.0).powi(2) + (p[1] - 200.0).powi(2)).sqrt();
            assert!((2000.0..=3000.0).contains(&d), "{d}");
        }
        ai.has_birth = true;
        assert_eq!(ai.make_route([5.0, 6.0, 0.0], &mut || 0.5).0, [[5.0, 6.0]]);
    }

    #[test]
    fn get_loc_while_playing_feeds_set_home() {
        // objects.md "Script variables, getLoc and move" rule 1: zomtrap.cs
        // runs `getloc zograv3` then `KQMonster::setHome zograv3
        // $KQObject::locOnly`.
        let mut a = wanderer(kq8_data::characters::Wander::None);
        a.world.anims[0].player.base.rotation = kq8_data::objects::rotation([0.1, -0.2, 1.3]);
        assert_eq!(a.test_command("KQObject::getLoc gob", "t").as_deref(), Some("0"));
        let vars = std::mem::take(&mut a.world.vars_out);
        assert_eq!(vars[1], ("KQObject::locOnly".to_string(), "0 0 100".to_string()));
        let loc: Vec<f32> = vars[0].1.split(' ').map(|w| w.parse().unwrap()).collect();
        for (got, want) in loc[3..].iter().zip([0.1, -0.2, 1.3]) {
            assert!((got - want).abs() < 1e-5, "{loc:?}");
        }
        // Connor's turn is his heading (sprgnbow.cs lays the body by it;
        // it was always 0, so the body lay a quarter turn off).
        (a.world.connor_at, a.world.connor_heading) = (Some([224700.0, 183000.0, 8160.0]), -1.57);
        a.test_command("KQObject::getLoc Connor", "t");
        let vars = std::mem::take(&mut a.world.vars_out);
        let loc: Vec<f32> = vars[0].1.split(' ').map(|w| w.parse().unwrap()).collect();
        assert!((loc[5] + 1.57).abs() < 1e-5 && loc[3].abs() < 1e-5 && loc[4].abs() < 1e-5, "{loc:?}");
        assert_eq!(a.test_command("getLoc nobody", "t").as_deref(), Some("1"));
    }

    #[test]
    fn check_distance_is_straight_3d_and_inclusive() {
        // anim-scripts.md rule 31; gob stands at (0, 0, 100).
        let mut a = wanderer(kq8_data::characters::Wander::None);
        a.world.connor_at = Some([300.0, 0.0, 500.0]);
        // 3D distance 500 (300 sideways, 400 up): equal counts as within.
        assert_eq!(a.test_command("checkDistance gob Connor 500", "t").as_deref(), Some("1"));
        assert_eq!(a.test_command("checkDistance Connor gob 499", "t").as_deref(), Some("0"));
        assert_eq!(a.test_command("checkDistance gob 0 0 5100 5000", "t").as_deref(), Some("1"));
        assert_eq!(a.test_command("checkDistance 0 0 0 0 0 5001 5000", "t").as_deref(), Some("0"));
        // Errors leave 0.
        assert_eq!(a.test_command("checkDistance nobody Connor 99999", "t").as_deref(), Some("0"));
        assert_eq!(a.test_command("checkDistance gob 99999", "t").as_deref(), Some("0"));
    }

    #[test]
    fn set_home_never_moves_the_character() {
        let mut a = wanderer(kq8_data::characters::Wander::None);
        assert_eq!(a.test_command("KQMonster::setHome gob 10 20 -1", "t").as_deref(), Some("0"));
        let c = a.world.anims[0].character.as_ref().unwrap();
        assert_eq!(c.ai.as_ref().unwrap().home, [10.0, 20.0, -1.0]);
        assert_eq!(a.world.anims[0].player.base.position, [0.0, 0.0, 100.0]);
    }

    #[test]
    fn characters_are_solid_for_connor_only_with_their_collider_on() {
        let mut a = with_object("x
", "x");
        let mut add = |name: &str, kind: u32, bounds: bool| {
            let mut player = crate::named_anim::tests::still_then_open(name);
            player.movements[0].name = "stop".into();
            let mut c = crate::character::Character::new(false, 0x20, 0.0, false, false, false, 1);
            c.collision_type = kind;
            c.bounds = bounds.then_some(([-350.0, -800.0, 0.0], [350.0, 800.0, 1300.0]));
            a.add_anims([AnimObject { player, script: None, gone: false, character: Some(Box::new(c)), translucency: None, boulder: None, lava_tile: None, push_tile: None }]);
        };
        add("gob", 0x42, true);
        add("wiz", 0xC021, true);
        add("ghost", 0x10, true);
        add("nobox", 0x42, true);
        a.world.anims[3].character.as_mut().unwrap().bounds = None;
        for n in ["gob", "wiz", "ghost", "nobox"] {
            a.world.characters_solid.insert(n.into());
        }
        a.world.characters_in_range.insert("gob".into());
        assert_eq!(a.test_command("move gob 0 5000 0 0 0 0 0", "t").as_deref(), Some("0"));
        a.update();
        a.world.update_character_colliders();
        let names: Vec<&str> = a.world.character_colliders.iter().map(|c| c.name.as_str()).collect();
        // Only 0x10 (traps, which he ignores); no box: never solid.
        assert_eq!(names, ["gob", "wiz"]);
        let gob = &a.world.character_colliders[0];
        assert_eq!((gob.position, gob.radius, gob.height), ([5000.0, 0.0, 0.0], 800.0, 1600.0));
        // Far (collider off) or deleted: no longer solid, logged.
        a.world.characters_solid.remove("gob");
        a.world.anims[1].gone = true;
        a.world.update_character_colliders();
        assert!(a.world.character_colliders.is_empty());
        let log = a.world.character_log.join("
");
        assert!(log.contains("gob: solid for Connor: cylinder radius 800") && log.contains("gob: not solid for Connor: its collider is off"), "{log}");
        assert!(log.contains("wiz: not solid for Connor: deleted") && log.contains("not a creature"), "{log}");
    }

    #[test]
    fn make_translucent_sets_the_value_on_an_animated_object() {
        let mut a = with_object("makeTranslucent water 150\nmakeTranslucent nobody 150\nmakeTranslucent Connor 180\n", "x");
        a.add_anims([AnimObject { player: crate::named_anim::tests::still_then_open("water"), script: None, gone: false, character: None, translucency: None, boulder: None, lava_tile: None, push_tile: None }]);
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        assert_eq!(a.world.anims[0].translucency, Some(150.0));
        let log = a.take_log().join("\n");
        assert!(log.contains("opacity 0.588, at once") && log.contains("makeTranslucent nobody 150: not an animated object"), "{log}");
        // Connor (Dead City's Shadow fight): kept for the viewer.
        assert_eq!(a.world.connor_translucency, Some(180.0));
        assert!(log.contains("makeTranslucent Connor 180: opacity 0.706"), "{log}");
    }

    #[test]
    fn stats_events_add_and_an_object_below_0_gets_die() {
        let script = "if test $2 == ConnorAction\n sendEvent 0 Connor KQStatsChangeRequestEvent 2 0 0 0 50\n sendEvent 0 $1 KQStatsChangeRequestEvent -3 0 0 0 0\nendif\nif test $2 == Die\n set D::died $1 $3\nendif\n";
        let mut a = with_object(script, "x");
        a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 0, 0, 0]), level: 1 });
        a.set_stats("basket1", Stats([2, 0, 0, 0, 0]));
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        a.update();
        let log = a.take_log().join("\n");
        assert_eq!(a.world.connor_stats.map(|c| (c.stats.0, c.level)), Some(([20, 15, 2, 1, 40], 2)), "{log}");
        // interface.md rule 26 (Q149): the level-up sound is the meters'
        // (the viewer's), not played here.
        assert_eq!(a.world.sounds.iter().filter(|s| s.name == crate::stats::LEVEL_UP_SOUND).count(), 0, "{log}");
        assert_eq!(a.world.connor_stats_events, 1);
        assert_eq!(a.world.stats.get("basket1"), Some(&Stats([-1, 0, 0, 0, 0])));
        assert_eq!(a.scripts.vars.get("D::died"), Some("basket1 Normal"), "{log}");
    }

    #[test]
    fn connor_stats_events_are_counted_and_panel_commands_handed_over() {
        let mut a = with_items("setLowerGui 0
setUpperGui 1
setMapGui
set R $Console::Return
getGuiStatus
");
        use crate::panels::Group;
        assert_eq!(
            a.world.gui_orders,
            vec![
                GuiOrder::Set { group: Group::Bottom, on: false, at: "s.cs line 1".into() },
                GuiOrder::Set { group: Group::Top, on: true, at: "s.cs line 2".into() },
                GuiOrder::Status { at: "s.cs line 5".into() },
            ]
        );
        assert_eq!(a.scripts.vars.get("R"), Some("1"), "setMapGui without 0|1: refused");
        // interface.md rule 24: every stats event on Connor counts, even
        // all zeros.
        a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 0, 0, 0]), level: 1 });
        let e = |d: &[&str]| Pending { due: 0.0, seq: 0, target: "Connor".into(), kind: "KQStatsChangeRequestEvent".into(), data: d.iter().map(|s| s.to_string()).collect(), from: "test".into() };
        a.stats_change(&e(&["0", "0", "0", "0", "0"]), "");
        a.stats_change(&e(&["-2", "0", "0", "0", "0"]), "");
        assert_eq!((a.world.connor_stats_events, a.world.connor_stats.map(|c| c.stats.0[0])), (2, Some(8)));
    }

    #[test]
    fn set_state_connor_special_is_handed_over_and_his_ends_are_relayed() {
        let script = "if test $2 == ConnorAction\n getEndLoop Connor $1 1\n KQMonster::setState Connor special 'AnimList=bricks.anm,AnimListOn,push'\n KQMonster::setState ogre attack\nendif\nif test $2 == Cue\n set C::heard $5\nendif\n";
        let mut a = with_object(script, "x");
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        assert_eq!(a.world.requests.iter().filter(|r| matches!(r, Request::ConnorSpecial { items, .. } if items == "AnimList=bricks.anm,AnimListOn,push")).count(), 1);
        assert!(a.take_log().join("\n").contains("stub (later milestone, nothing done): KQMonster::setState ogre attack"));
        a.connor_movement_ended("push");
        a.update();
        assert_eq!(a.scripts.vars.get("C::heard"), Some("push"));
    }

    #[test]
    fn a_paddle_runs_its_own_push_by_connors_side() {
        // pushing.md rules 11a-11g with Dead City's numbers.
        let run = |connor: [f32; 3], turn: f32, used: &str| {
            let sources = [("padpush.cs".to_string(), b"set P::a $1\n".to_vec()), ("padpush2.cs".to_string(), b"set P::b $1\n".to_vec())];
            let mut v = Vars::default();
            v.set("DeadCity::Paddle::Used", used.into());
            let mut a = Active::new(v, vec![], vec![], ["Connor".to_string()], sources);
            let at = Placement { rotation: kq8_data::objects::rotation([0.0, 0.0, turn]), position: [175006.0, 58451.0, 1177.0] };
            let mut c = Clickable::plain("paddle2", PADDLE_CLASS, [-50.0, -940.0, 0.0], [20.0, 0.0, 900.0], at, 0x10121);
            c.script = Some("paddle2.cs".into());
            a.world.clickables.push(c);
            a.world.known.insert("paddle2".into());
            a.world.connor_at = Some(connor);
            assert!(a.push_call("paddle2"));
            let moved = a.world.requests.iter().find_map(|r| match r {
                Request::Move { who, position, turn, .. } if who == "Connor" => Some((*position, turn[2])),
                _ => None,
            });
            let special = a.world.requests.iter().find_map(|r| match r {
                Request::ConnorSpecial { items, .. } => Some(items.clone()),
                _ => None,
            });
            let ran = [("padpush.cs", "P::a"), ("padpush2.cs", "P::b")].iter().find_map(|(s, v)| a.scripts.vars.get(v).map(|n| format!("{s} {n}")));
            (moved.unwrap(), special.unwrap(), ran, a.world.collision_type_of("paddle2"))
        };
        // Side A (x smaller on a turn-0, west pedestal): pushccw, padpush.cs.
        let ((p, t), items, ran, ty) = run([174952.0, 57370.0, 1152.0], 0.0, "0");
        assert_eq!((p, t), ([174406.0, 57881.0, 1177.0], PADDLE_QUARTER));
        assert_eq!((items.as_str(), ran.as_deref(), ty), ("AnimList=padpush.anm,AnimListOn,pushccw", Some("padpush.cs paddle2"), Some(0x21)));
        // Side B, the last pedestal: pushoff2, padpush2.cs.
        let ((p, t), items, ran, _) = run([175206.0, 57649.0, 1152.0], 0.0, "3");
        assert_eq!((p, t), ([175576.0, 57941.0, 1177.0], -PADDLE_QUARTER));
        assert_eq!((items.as_str(), ran.as_deref()), ("AnimList=padpush.anm,AnimListOn,pushoff2", Some("padpush2.cs paddle2")));
    }

    #[test]
    fn a_scripted_pushable_gets_push_and_takes_control_or_becomes_a_wall() {
        // Made-up script in the style of the push scripts: removes its
        // push and click bits once.
        let mut a = with_object("if test $2 == Push\n set P::n 1\n KQObject::collisionType $1 -288\nendif\n", "x");
        a.world.objects[0].collision_type = 0x10121;
        assert!(a.push_call("basket1"));
        assert_eq!((a.scripts.vars.get("P::n"), a.world.objects[0].collision_type), (Some("1"), 0x10001));
        // A script that does nothing: still pushable, so a wall from now on.
        let mut b = with_object("echo nothing\n", "x");
        b.world.objects[0].collision_type = 0x10121;
        assert!(!b.push_call("basket1"));
    }

    #[test]
    fn move_sets_or_adds_along_the_world_axes() {
        let p = Placement { rotation: kq8_data::objects::rotation([0.0, 0.0, 1.57]), position: [100.0, 200.0, 300.0] };
        // Flags 3: both relative; a turn of 0 keeps the turn.
        let (q, note) = moved_placement(p, 3, [0.0, -200.0, -300.0], [0.0; 3]);
        assert_eq!((q.position, q.rotation, note), ([100.0, 0.0, 0.0], p.rotation, None));
        // Flags 0: both absolute.
        let (q, _) = moved_placement(p, 0, [1.0, 2.0, 3.0], [0.0, 0.0, 0.5]);
        assert_eq!((q.position, q.rotation), ([1.0, 2.0, 3.0], kq8_data::objects::rotation([0.0, 0.0, 0.5])));
        // Flags 2: relative turn about Z adds.
        let (q, _) = moved_placement(p, 2, [1.0, 2.0, 3.0], [0.0, 0.0, 0.43]);
        let want = kq8_data::objects::rotation([0.0, 0.0, 2.0]);
        assert!((0..3).all(|i| (0..3).all(|j| (q.rotation[i][j] - want[i][j]).abs() < 1e-5)));
        // In a script: a scripted object moves at once, Connor by request.
        let mut a = with_object("move $1 3 0 -200 -300\nmove Connor 0 1 2 3 0 0 1.57\nmove nobody 0 1 2 3\n", "x");
        let before = a.world.objects[0].player.base.position;
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        assert_eq!(a.world.objects[0].player.base.position, [before[0], before[1] - 200.0, before[2] - 300.0]);
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::Move { who, flags: 0, .. } if who == "Connor")));
        assert!(a.take_log().join("\n").contains("move: unknown object 'nobody'"));
    }

    #[test]
    fn walk_to_point_and_cue_and_walk_exit_become_requests() {
        use crate::connor_auto::{AutoKind, Cue};
        let mut a = with_object(
            "KQConner::walkTo 190800 230100 $1 2 0\nKQConner::runTo 1 2\npointAndCue 188000 230000 9000 $1 3\nwalkExit\nKQConner::walkTo 5\nKQConner::walkTo 1 2 $1 4\n",
            "x",
        );
        // The helper's start ran the script once already (Init).
        a.world.requests.clear();
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        let autos: Vec<_> = a
            .world
            .requests
            .iter()
            .filter_map(|r| if let Request::ConnorAuto { auto, .. } = r { Some(auto.clone()) } else { None })
            .collect();
        assert_eq!(autos.len(), 4);
        // An object without both cue numbers: a console line, no cue.
        assert_eq!(autos[3].cue, None);
        assert_eq!((autos[0].kind, autos[0].target), (AutoKind::Walk { run: false }, [190800.0, 230100.0]));
        assert_eq!(autos[0].cue, Some(Cue { who: "basket1".into(), c: "2".into(), d: "0".into() }));
        // No object named: no cue.
        assert_eq!((autos[1].kind, autos[1].cue.clone()), (AutoKind::Walk { run: true }, None));
        // pointAndCue: z ignored; a missing data word is 0.
        assert_eq!((autos[2].kind, autos[2].target), (AutoKind::Point, [188000.0, 230000.0]));
        assert_eq!(autos[2].cue.as_ref().map(|c| c.d.as_str()), Some("0"));
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::WalkExit { .. })));
        let log = a.take_log().join("\n");
        assert!(log.contains("usage: KQConner::walkTo x y") && log.contains("must have objName"), "{log}");
    }

    #[test]
    fn set_third_person_flips_the_key_lock_and_hands_off_logs_its_frames() {
        let mut a = with_object("setThirdPerson\nhandsOff 1 2\nsetThirdPerson\nhandsOff 0\n", "x");
        a.take_log();
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        let log = a.take_log().join("\n");
        let locked = log.find("first-person key is now locked").expect(&log);
        let allowed = log.find("first-person key is now allowed").expect(&log);
        assert!(locked < allowed, "{log}");
        assert!(log.contains("at most (2 + 1) / 15 s"), "{log}");
        assert!(log.contains("held movement keys sent again"), "{log}");
    }

    #[test]
    fn set_third_person_from_fp_and_set_first_person_and_can_change_fp() {
        let mut a = active("", &[]);
        a.world.world_name = "Daventry".into();
        assert!(a.world.can_change_fp());
        assert!(!a.world.first_person);

        // setThirdPerson while in FP switches to 3P, locks F2, sets WasFirstPerson=1, emits request.
        a.world.set_first_person_state(true);
        a.test_command("setThirdPerson", "cs1");
        assert!(!a.world.first_person);
        assert!(a.world.is_first_person_locked());
        assert!(!a.world.can_change_fp());
        assert!(a.world.vars_out.contains(&("Daventry::SetThirdPerson::WasFirstPerson".into(), "1".into())));
        assert!(matches!(a.world.requests.last(), Some(Request::SetFirstPersonMode { on: false, .. })));

        // Paired setThirdPerson restores FP, unlocks F2, sets WasFirstPerson=0.
        a.world.vars_out.clear();
        a.world.requests.clear();
        a.test_command("setThirdPerson", "cs2");
        assert!(a.world.first_person);
        assert!(!a.world.is_first_person_locked());
        assert!(a.world.can_change_fp());
        assert!(a.world.vars_out.contains(&("Daventry::SetThirdPerson::WasFirstPerson".into(), "0".into())));
        assert!(matches!(a.world.requests.last(), Some(Request::SetFirstPersonMode { on: true, .. })));

        // setFirstPerson when already manually in FP (not forced) flips the lock instead.
        a.world.requests.clear();
        a.test_command("setFirstPerson", "manual");
        assert!(a.world.first_person && a.world.is_first_person_locked());
        assert!(a.world.requests.is_empty());
        a.test_command("setFirstPerson", "manual2");
        assert!(a.world.first_person && !a.world.is_first_person_locked());

        // force_third_person_push / pop save and restore FP.
        let saved = a.world.force_third_person_push("talk");
        assert!(saved && !a.world.first_person && !a.world.can_change_fp());
        assert!(matches!(a.world.requests.last(), Some(Request::SetFirstPersonMode { on: false, .. })));
        a.world.force_third_person_pop(saved, "talk_end");
        assert!(a.world.first_person && a.world.can_change_fp());
        assert!(matches!(a.world.requests.last(), Some(Request::SetFirstPersonMode { on: true, .. })));

        // handsOff and rope_first_person_lock both block can_change_fp.
        a.world.connor_hands_off = true;
        assert!(!a.world.can_change_fp());
        a.world.connor_hands_off = false;
        assert!(a.world.can_change_fp());
        a.world.rope_first_person_lock = true;
        assert!(!a.world.can_change_fp());
    }

    #[test]
    fn batch3_set_first_person_set_rel_damage_pre_special_and_add_immunity() {
        let mut a = with_object(
            "KQConner::setRelDamage 0.5\nKQMonster::preSpecial Connor\nsetFirstPerson\nsetFirstPerson\nKQConner::addImmunity 256\n",
            "x",
        );
        a.world.connor_stats = Some(crate::stats::ConnorStats { stats: Stats([20, 10, 5, 0, 0]), level: 2 });
        a.scripts.vars.set("KQWorld::SwampTime", "0".into());
        a.scripts.vars.set("KQWorld::PoisonTime", "0".into());
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        // setRelDamage 0.5 at level 2 -> CurRelDamage = -10, CurRelHealth = 10.
        assert_eq!(a.scripts.vars.get("CurRelDamage"), Some("-10"));
        assert_eq!(a.scripts.vars.get("CurRelHealth"), Some("10"));
        // preSpecial Connor emitted Request::ConnorPreSpecial.
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::ConnorPreSpecial { .. })));
        // Paired setFirstPerson ended back in third person with SetFirstPerson::WasThirdPerson = "0".
        assert_eq!(a.scripts.vars.get("SetFirstPerson::WasThirdPerson"), Some("0"));
        assert!(!a.world.forced_first_person && !a.world.first_person_locked);
        // Unpaired single setFirstPerson queues SetFirstPerson::WasThirdPerson = "1".
        a.world.vars_out.clear();
        a.test_command("setFirstPerson", "single");
        assert!(a.world.vars_out.contains(&("SetFirstPerson::WasThirdPerson".into(), "1".into())));
        assert!(a.world.forced_first_person && a.world.first_person_locked);
        // addImmunity 256 protects against SWAMP (0x100) while keeping POISON (0x40) lethal.
        assert_eq!(a.world.connor_immunities, 256);
        let swamp = crate::water::LiquidSample { flags: kq8_data::envinfo::SWAMP, surface: 500.0, feet: 0.0, moved: true };
        a.connor_liquid(swamp);
        assert_eq!(a.world.connor_stats.unwrap().stats.0[0], 20, "swamp immunity blocks swamp damage");
        let poison = crate::water::LiquidSample { flags: kq8_data::envinfo::POISON, surface: 500.0, feet: 0.0, moved: true };
        a.connor_liquid(poison);
        assert!(a.world.connor_stats.unwrap().stats.0[0] < 0, "poison still hurts despite swamp immunity");
        // preSpecial on a named character flips cut_short and waiting = Some("Stop").
        a.world.anims.push(AnimObject {
            player: crate::named_anim::NamedAnimPlayer::new("hench", vec![], 0, crate::collide::Placement::at([0.0; 3])),
            script: None,
            gone: false,
            character: Some(Box::new(crate::character::Character::new(false, 0, 0.0, false, false, false, 1))),
            translucency: None,
            boulder: None,
            lava_tile: None,
            push_tile: None,
        });
        a.world.anims[0].player.cut_short = false;
        assert_eq!(a.test_command("KQMonster::preSpecial hench", "t").as_deref(), Some("0"));
        assert!(a.world.anims[0].player.cut_short);
        assert_eq!(a.world.anims[0].player.waiting.as_deref(), Some("Stop"));
    }

    #[test]
    fn get_do_mode_answers_empty_hands() {
        // miltrap1.cs: the "no weapon out" branch, not the bow's.
        let script = "if test $2 == ConnorAction
 KQConner::getDoMode
 set M::mode $Console::Return
endif
";
        let mut a = with_object(script, "x");
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        assert_eq!(a.scripts.vars.get("M::mode"), Some("4"));
    }

    #[test]
    fn jump_dir_and_end_jump_answer_from_connors_jump() {
        // miltrap1.cs's two calls (anim-scripts.md rules 28-29).
        let script = "if test $2 == ConnorAction
 KQConner::JumpDir
 set M::dir $Console::Return
 KQConner::endJump
 set M::end $Console::Return
endif
";
        let run = |jump: Option<&'static str>| {
            let mut a = with_object(script, "x");
            a.world.connor_jump = jump;
            a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
            let ends = a.world.requests.iter().filter(|r| matches!(r, Request::EndJump { .. })).count();
            (a.scripts.vars.get("M::dir").map(str::to_string), a.scripts.vars.get("M::end").map(str::to_string), ends, a.take_log().join("\n"))
        };
        let (dir, end, ends, _) = run(Some("backJump"));
        assert_eq!((dir.as_deref(), end.as_deref(), ends), (Some("1"), Some("1"), 1));
        for jump in ["jump", "runJump"] {
            let (dir, end, ends, _) = run(Some(jump));
            assert_eq!((dir.as_deref(), end.as_deref(), ends), (Some("0"), Some("1"), 1), "{jump}");
        }
        // Outside a jump: 0, a console line each, no request.
        let (dir, end, ends, log) = run(None);
        assert_eq!((dir.as_deref(), end.as_deref(), ends), (Some("0"), Some("0"), 0));
        assert!(log.contains("returns 0 if forward, 1 if backward") && log.contains("use when Connor is in the jump state"), "{log}");
    }

    #[test]
    fn cam_loc_fly_and_cut_become_requests() {
        // wtrmwalk.cs and wheeltp1.cs lines, and the end roll rule
        // (written `-.6` as in azrieltp.cs, F-5).
        let mut a = with_object(
            "KQCamera::addCamLoc 190000 230000 10600 1\nKQCamera::flyToCamLoc 186960 228000 10000 2\nKQCamera::flyToCamLoc 1 2 3 4 -.6\nKQCamera::flyToCamLoc 1 2 3\nKQCamera::cutToCamLoc 1 2 3 0.25\nKQCamera::addCamLoc 5 6\n",
            "x",
        );
        a.world.requests.clear();
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        let r = &a.world.requests;
        // The click's own turn comes after the script's requests
        // (clicking.md rule 27).
        assert_eq!(r.len(), 6, "{r:?}");
        assert!(matches!(&r[5], Request::ClickTurn { name, .. } if name == "basket1"));
        assert!(matches!(&r[0], Request::CamSpot { spot, newlist: true, .. } if *spot == [190000.0, 230000.0, 10600.0]));
        assert!(matches!(&r[1], Request::CamFly { seconds: Some(s), end_roll: None, .. } if *s == 2.0));
        assert!(matches!(&r[2], Request::CamFly { end_roll: Some(e), .. } if (*e + 0.6).abs() < 1e-6));
        assert!(matches!(&r[3], Request::CamFly { seconds: None, end_roll: None, .. }));
        assert!(matches!(&r[4], Request::CamCut { roll, .. } if *roll == 0.25));
        assert!(a.take_log().join("\n").contains("usage: KQCamera::addCamLoc x y z"));
    }

    #[test]
    fn change_bmp_keeps_the_last_pair_and_normal_drops_it() {
        // characters.md rule 4a; tileshow.cs's lines (batch 2 D-6).
        let mut a = with_object("KQObject::changeBmp tile21 tilea.bmp tileacl.bmp\nKQObject::changeBmp nosuch a.bmp b.bmp\nKQObject::changeBmp tile21\n", "x");
        a.world.known.insert("tile21".into());
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        assert_eq!(a.world.bmp_swaps.get("tile21"), Some(&vec![("tilea.bmp".to_string(), "tileacl.bmp".to_string())]));
        let log = a.take_log().join("\n");
        assert!(log.contains("cannot find 'nosuch'") && log.contains("usage: KQObject::changeBmp"), "{log}");
        let mut b = with_object("KQObject::changeBmp tile21 tilea.bmp tileacl.bmp\nKQObject::changeBmp tile21 tilea.bmp tilea.bmp\nKQObject::changeBmp Tile21 Normal\n", "x");
        b.world.known.insert("tile21".into());
        b.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        assert!(b.world.bmp_swaps.is_empty());
    }

    #[test]
    fn swamp_tile_reveal_gas_puffs_and_touch_damage_follow_rules_37_to_40() {
        use crate::swamp_tile::{SwampTile, DEFAULT_DAM_FACTOR};
        let mut a = Active::new(
            Vars::default(),
            vec![],
            vec![],
            ["Connor".into(), "tile02".into(), "tile00".into(), "tile13".into()],
            [("fiensafe.cs".into(), b"# safe tile\n".to_vec())],
        );
        a.world.connor_stats = Some(crate::stats::ConnorStats { stats: Stats([16, 10, 5, 0, 0]), level: 2 });
        a.scripts.vars.set("Swamp::Tile::PowerOn", "true".into());
        a.scripts.vars.set("Swamp::Tile::SwitchOn", "true".into());

        // Safe gas trap tile (heightNum=1 -> +750) with fiensafe.cs; unsafe gastrap2 (heightNum=1 -> +750) & stump2 (heightNum=13 -> +1250) without script.
        for (name, h, script, x) in [
            ("tile02", 1, Some("fiensafe.cs"), 50000.0),
            ("tile00", 1, None, 50000.0),
            ("tile13", 13, None, 52000.0),
        ] {
            a.world.swamp_tiles.insert(name.into(), SwampTile::new(name, h, DEFAULT_DAM_FACTOR));
            let mut c = Clickable::plain(
                name,
                crate::swamp_tile::CLASS,
                [-500.0, -500.0, 0.0],
                [500.0, 500.0, 100.0],
                Placement::at([x, 90000.0, 1000.0]),
                0x4021,
            );
            c.script = script.map(str::to_string);
            c.accepts_inventory = Some("INVITEM_Rock".into());
            a.world.clickables.push(c);
        }
        a.world.reveal_objects = vec!["tile02".into(), "tile00".into(), "tile13".into()];

        // Reveal True highlights only safe tile02 (2 pairs); unsafe tile00 & tile13 stay untouched.
        a.world.reveal_calls = vec![("tile02".into(), true), ("tile00".into(), true), ("tile13".into(), true)];
        a.update();
        assert!(a.world.swamp_tiles["tile02"].revealed);
        assert!(!a.world.swamp_tiles["tile00"].revealed);
        assert_eq!(a.world.bmp_swaps.get("tile02").map(Vec::len), Some(2));
        assert!(!a.world.bmp_swaps.contains_key("tile00"));
        a.world.reveal_calls = vec![("tile02".into(), false)];
        a.update();
        assert!(!a.world.swamp_tiles["tile02"].revealed);
        assert!(!a.world.bmp_swaps.contains_key("tile02"));

        // 0-damage rock hits while armed: safe tile02 puffs nothing, unsafe tile00 & tile13 spawn auto-deleted swmpgas.kqs at +750 / +1250.
        a.world.swamp_tile_hits = vec![
            ("tile02".into(), "Connor".into()),
            ("tile00".into(), "Connor".into()),
            ("tile13".into(), "Connor".into()),
        ];
        a.update();
        assert_eq!(a.world.anims.len(), 2);
        assert_eq!(a.world.anims[0].player.base.position[2], 1750.0);
        assert!(a.world.anims[0].player.delete_when_done && a.world.anims[0].player.once);
        assert_eq!(a.world.anims[1].player.base.position[2], 2250.0);

        // Unarmed (PowerOn false) produces no gas puff.
        a.scripts.vars.set("Swamp::Tile::PowerOn", "false".into());
        a.world.swamp_tile_hits = vec![("tile00".into(), "Connor".into())];
        a.update();
        assert_eq!(a.world.anims.len(), 2);

        // Armed Connor touch: spawns gas, subtracts 9 directly + 1 Fire hit (16 -> 6 or 7), then >2.0 s cooldown resets on continuous touch!
        a.scripts.vars.set("Swamp::Tile::PowerOn", "true".into());
        a.connor_touch("tile00", [0.0, 0.0, 1.0], 5);
        assert_eq!(a.world.anims.len(), 3);
        let hp_after_first = a.world.connor_stats.unwrap().stats.0[0];
        assert!(!a.world.connor_dying && (6..=7).contains(&hp_after_first), "expected direct -9 + 1 Fire roll in 6..=7: got {hp_after_first}");
        // Touching again after 1.5 s: resets last_touch, no blast.
        for _ in 0..22 {
            a.update();
        }
        a.connor_touch("tile00", [0.0, 0.0, 1.0], 5);
        assert_eq!(a.world.connor_stats.unwrap().stats.0[0], hp_after_first);
        // Wait 2.1 s (32 updates) without touching -> next touch blasts again and kills Connor (Fire).
        for _ in 0..32 {
            a.update();
        }
        a.world.requests.clear();
        a.connor_touch("tile00", [0.0, 0.0, 1.0], 5);
        assert!(a.world.connor_dying);
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::ConnorDies { kind: crate::fight::HitKind::Fire, .. })));
    }

    #[test]
    fn set_state_connor_tile2_emits_request() {
        let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".into()], []);
        a.test_command("KQMonster::setState Connor Tile2", "test");
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::ConnorTile2 { .. })));
    }

    #[test]
    fn mandragores_link_snap_repel_laugh_sink_rebirth_and_tree_death() {
        use crate::fight::{Fight, HitKind};
        use crate::mandragore::{MandragorRoot, MandragorTree, RootPhase};
        use crate::named_anim::tests::{movement, still_then_open};
        use kq8_data::characters::{AiSettings, CharacterKeys, MANDRAGORE_TYPE};

        let mut a = with_object("x\n", "x");
        a.set_connor_stats(crate::stats::ConnorStats { stats: crate::stats::Stats([150, 10, 0, 0, 0]), level: 1 });
        let make_keys = |text: &[u8]| CharacterKeys::from_section(&kq8_data::kq_text::parse(text)[0]).unwrap();
        let tree_k = make_keys(b"[M]\nclassType=KQMandragorTree\nanimFile=mandrg.anm\nalarmRadius=15000\ndeadDts=mt_dead.kqs\n");
        let root_k = make_keys(b"[R]\nclassType=KQMandragorRoot\nanimFile=mandroot.anm\nalarmRadius=15000\ntooClose=700\nrepelDist=800\n");

        let mut tp = still_then_open("mand3t");
        tp.movements = vec![
            movement("stop", 0.0, 1.0, true, false, vec![]),
            movement("laugh", 0.0, 3.0, false, false, vec![]),
            movement("die", 0.0, 3.0, false, false, vec![]),
            movement("firedie", 0.0, 3.0, false, false, vec![]),
        ];
        let tpos = [10_000.0, 10_000.0, 500.0];
        tp.base.position = tpos;
        let mut tc = crate::character::Character::new(false, 0x20, 0.0, false, false, true, 1);
        tc.collision_type = MANDRAGORE_TYPE;
        tc.mandragore_tree = Some(MandragorTree::new(0, 2));
        let mut ts = crate::fight::tests::settings([300, 25, 0, 15, 20_000], 1.0);
        ts.dead_dts = Some("mt_dead.kqs".into());
        tc.fight = Some(Fight::new(ts));
        let mut tai = AiSettings::from_keys(&tree_k);
        tai.team = Some("mand3".into());
        tai.alarm_radius = 15_000.0;
        tc.ai = Some(crate::character_ai::Ai::new(tai, tpos, 1960.0, false));

        let mk_root = |name: &str, offset: [f32; 3], seed: u64| {
            let mut rp = still_then_open(name);
            rp.movements = vec![
                movement("stop", 0.0, 1.0, true, false, vec![]),
                movement("birth", 0.0, 3.0, false, false, vec![]),
                movement("die", 0.0, 3.0, false, false, vec![]),
            ];
            let mut rc = crate::character::Character::new(false, 0x20, 0.0, false, false, true, seed);
            rc.collision_type = MANDRAGORE_TYPE;
            rc.mandragore_root = Some(MandragorRoot::new(offset, 0.25, 700.0, 800.0));
            rc.fight = Some(Fight::new(crate::fight::tests::settings([250, 15, 0, 30, 0], 1.0)));
            let mut rai = AiSettings::from_keys(&root_k);
            rai.team = Some("mand3".into());
            rai.alarm_radius = 15_000.0;
            rc.ai = Some(crate::character_ai::Ai::new(rai, tpos, 2140.0, false));
            AnimObject { player: rp, script: None, gone: false, character: Some(Box::new(rc)), translucency: None, boulder: None, lava_tile: None, push_tile: None }
        };
        a.add_anims([
            AnimObject { player: tp, script: None, gone: false, character: Some(Box::new(tc)), translucency: None, boulder: None, lava_tile: None, push_tile: None },
            mk_root("mand3l", [-600.0, -1000.0, 0.0], 2),
            mk_root("mand3r", [600.0, -1000.0, 0.0], 3),
        ]);
        for n in ["mand3t", "mand3l", "mand3r"] {
            a.world.characters_in_range.insert(n.into());
            a.world.characters_solid.insert(n.into());
        }
        a.world.init_mandragores();

        assert_eq!(a.world.anims[1].player.base.position, [9400.0, 9000.0, 500.0]);
        assert_eq!(a.world.anims[2].player.base.position, [10_600.0, 9000.0, 500.0]);
        assert!(!a.world.anims[0].character.as_ref().unwrap().gravity);
        assert!(!a.world.anims[1].character.as_ref().unwrap().gravity);

        // 0-damage hit on root sends parent tree to Special laugh without hitting tree itself.
        a.world.hit_character(1, "Connor", 0, HitKind::Projectile);
        assert_eq!(a.world.anims[0].character.as_ref().unwrap().state, crate::character::State::Special);
        assert_eq!(a.world.anims[0].player.movement_name(), "laugh");

        // Root repels Connor when within tooClose (700), keeping Z, skipping while Special.
        a.update();
        a.world.connor_at = Some([9400.0, 8800.0, 555.0]);
        a.world.requests.clear();
        a.world.check_mandragore_repel(1, "test");
        let repel = a.world.requests.iter().find_map(|r| match r {
            Request::ConnorRepel { position, .. } => Some(*position),
            _ => None,
        });
        assert_eq!(repel.map(|p| p[2]), Some(555.0));
        a.world.requests.clear();
        a.world.connor_state = Some(crate::character::state_number::SPECIAL);
        a.world.check_mandragore_repel(1, "in special");
        assert!(a.world.requests.is_empty());
        a.world.connor_state = None;

        // Killing one root sinks it, sets tree rootDownCount=1 & noTurn=true, then rebirths & restores.
        a.world.character_dies(1, HitKind::Normal, false);
        assert_eq!(a.world.anims[1].character.as_ref().unwrap().mandragore_root.as_ref().unwrap().phase, RootPhase::Sinking);
        assert_eq!(a.world.anims[1].character.as_ref().unwrap().collision_type, 0);
        assert_eq!(a.world.anims[0].character.as_ref().unwrap().mandragore_tree.as_ref().unwrap().root_down_count, 1);
        assert!(a.world.anims[0].character.as_ref().unwrap().no_turn);

        for _ in 0..25 {
            a.update();
            a.world.characters_ai(&FlatGround, &[], &[]);
        }
        let r1 = a.world.anims[1].character.as_ref().unwrap();
        assert_eq!(r1.mandragore_root.as_ref().unwrap().phase, RootPhase::Alive);
        assert_eq!((r1.collision_type, r1.collision_mask), (0x4042, 0x201f));
        assert_eq!(a.world.anims[0].character.as_ref().unwrap().mandragore_tree.as_ref().unwrap().root_down_count, 0);
        assert!(!a.world.anims[0].character.as_ref().unwrap().no_turn);

        // Tree death on Fire still awards 20,000 XP, leaves solid mt_dead.kqs corpse, and kills roots permanently (0 XP).
        a.world.character_dies(0, HitKind::Fire, false);
        for _ in 0..15 {
            a.update();
        }
        assert!(a.world.anims[0].gone && a.world.anims[1].gone && a.world.anims[2].gone);
        let cs = a.world.connor_stats.unwrap();
        assert_eq!((cs.level, cs.stats.0[4]), (4, 19_930));
        assert!(a.world.fight_log.iter().any(|l| l.contains("Connor gets its experience 20000")));
        assert_eq!(a.world.corpses.len(), 1);
        assert_eq!((a.world.corpses[0].shape.as_str(), a.world.corpses[0].solid), ("mt_dead.kqs", true));
    }

    #[test]
    fn set_hidden_on_a_plain_placed_object_overrides_its_file() {
        let mut a = with_object("KQObject::setHidden Table 1\nKQObject::setHidden nosuch 1\n", "x");
        a.world.known.insert("table".into());
        assert!(!a.world.hidden_now("Table", false));
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        assert!(a.world.hidden_now("Table", false));
        assert!(a.take_log().join("\n").contains("setHidden: unknown object 'nosuch'"));
        let mut b = with_object("KQObject::setHidden Table 0\n", "x");
        b.world.known.insert("table".into());
        b.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        assert!(!b.world.hidden_now("Table", true), "a script's 0 wins over hidden=1");
    }

    #[test]
    fn load_kq_while_playing_brings_a_prepared_copy_in_once() {
        let mut a = with_object("loadKQ waterfa2.kq\nloadKQ waterfa2.kq\nloadKQ other.kq\nloadKQ x.kq name 1 2 3\n", "x");
        a.set_dormant([("WATERFA2.KQ".to_string(), "waterfall2".to_string(), None)]);
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        let loads: Vec<&Request> = a.world.requests.iter().filter(|r| matches!(r, Request::Load { .. })).collect();
        assert_eq!(loads.len(), 1);
        assert!(a.world.known.contains("waterfall2"));
        assert_eq!(a.world.came_in_files(), vec!["waterfa2.kq".to_string()]);
        let log = a.take_log().join("\n");
        assert!(log.contains("loadKQ waterfa2.kq: no copy prepared") && log.contains("loadKQ other.kq: no copy prepared") && log.contains("a name or position while playing"), "{log}");
    }

    #[test]
    fn only_objects_whose_movement_place_or_collision_changed_are_kept() {
        // K-1 (world-change.md rule 12), as `bricks.cs`: a move and a
        // collision type change; then a new movement.
        let mut a = with_object("if test $2 == ConnorAction
 move $1 3 0 -200 -300
 KQObject::collisionType $1 -32
endif
", "x");
        assert!(a.world.kept_states().is_empty(), "nothing changed yet");
        let start = a.world.objects[0].player.base.position;
        let movement = a.world.objects[0].player.movement_name().to_string();
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        let kept = a.world.kept_states();
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert_eq!(kept[0].name, "basket1");
        assert_eq!(kept[0].placement.position, [start[0], start[1] - 200.0, start[2] - 300.0]);
        assert_eq!(kept[0].collision_type, Some(1));
        assert_eq!(kept[0].movement, movement, "same movement: kept for its place");
        a.world.objects[0].player.start("open");
        a.world.objects[0].player.phase = 0.5;
        let kept = a.world.kept_states();
        assert_eq!((kept[0].movement.as_str(), kept[0].phase), ("open", 0.5));
        // Deleted: not kept.
        a.world.objects[0].gone = true;
        assert!(a.world.kept_states().is_empty());
    }

    #[test]
    fn a_move_event_to_an_object_moves_it_with_the_move_flags() {
        // objects.md "Loops that move the whole object" rule 3 (D-1): flags
        // 1 add the position, the 8th number is ignored; 0 places it.
        let mut a = with_object("if test $2 == ConnorAction
 sendEvent 0 $1 KQMoveEvent 3 0 0 -2.5 0 0 0 9
 sendEvent 0 $1 KQMoveEvent 1 10 0 0 0 0 0 0
endif
", "x");
        let start = a.world.objects[0].player.base.position;
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        a.update();
        let moved = a.world.objects[0].player.base.position;
        assert_eq!(moved, [start[0] + 10.0, start[1], start[2] - 2.5], "{:?}", a.take_log());
        // From its own cue, a relative move is not applied (Q176 stand-in).
        a.world.queue.send(a.world.now(), 0.0, "basket1", "KQMoveEvent", &["3".into(), "0".into(), "0".into(), "5".into()], "a cue of basket1");
        a.update();
        assert_eq!(a.world.objects[0].player.base.position[2], start[2] - 2.5);
        assert!(a.take_log().join("\n").contains("not applied, our loops leave no leftover"));
    }

    #[test]
    fn batch_2_small_commands() {
        // D-7: fighting.md rule 23 (the tower's lines), camera.md
        // setCamRelConner, object-lighting.md rule 37.
        let mut a = with_object("", "x");
        a.test_command("KQMonster::setReactPercent Connor 0.21", "t");
        a.test_command("KQMonster::setSpecialReact Connor reactback 0.48", "t");
        assert_eq!(a.world.connor_react, (Some(0.21), Some(("reactback".to_string(), 0.48))));
        a.test_command("KQMonster::setReactPercent Connor -1", "t");
        a.test_command("KQMonster::setSpecialReact Connor none -1", "t");
        assert_eq!(a.world.connor_react, (None, None), "back to his own 0.5");
        assert_eq!(a.test_command("KQMonster::setSpecialReact Connor reactback", "t").as_deref(), Some("1"), "a short line is refused");
        a.world.connor_at = Some([1000.0, 2000.0, 300.0]);
        a.world.connor_heading = 0.0;
        a.test_command("KQCamera::setCamRelConner 1500 0", "t");
        let vars = std::mem::take(&mut a.world.vars_out);
        assert_eq!(vars, vec![("KQCamera::newLoc".to_string(), "1000 500 300".to_string()), ("KQCamera::pointAt".to_string(), "1000 2000 300".to_string())]);
        a.test_command("KQObject::lightOnFire basket1 1", "t");
        assert!(a.world.on_fire.contains("basket1"));
        a.test_command("KQObject::lightOnFire basket1 0", "t");
        assert!(a.world.on_fire.is_empty());
    }

    #[test]
    fn a_copy_brought_in_then_deleted_is_not_kept_with_the_world() {
        // world-change.md rule 12: deleted objects are not in the kept world.
        let mut a = with_object("loadKQ waterfa2.kq
loadKQ watrfsn2.kq
deleteObject waterfall2
", "x");
        a.set_dormant([
            ("waterfa2.kq".to_string(), "waterfall2".to_string(), None),
            ("watrfsn2.kq".to_string(), "Waterfall2Sound".to_string(), None),
        ]);
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        assert_eq!(a.world.came_in_files(), vec!["watrfsn2.kq".to_string()]);
    }

    #[test]
    fn an_event_to_an_object_still_coming_in_waits_for_it() {
        // objects.md "Where a world's objects come from" rule 6: the object
        // is in the world at once; ours is handed over after the update, so
        // `sendEvent 0` on the next line (the Wizard's `Map1`) is held.
        let mut a = with_object("loadKQ magicmap.kq\nsendEvent 0 magicmap KQAnimPlayEvent open\n", "x");
        a.set_dormant([("MAGICMAP.KQ".to_string(), "magicmap".to_string(), None)]);
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        a.update();
        let log = a.take_log().join("\n");
        assert!(log.contains("KQAnimPlayEvent open to magicmap") && log.contains("held until then"), "{log}");
        a.add_anims([AnimObject { player: crate::named_anim::tests::still_then_open("magicmap"), script: None, gone: false, character: None, translucency: None, boulder: None, lava_tile: None, push_tile: None }]);
        a.loaded("magicmap");
        let log = a.take_log().join("\n");
        assert!(log.contains("handed over now") && log.contains("KQAnimPlayEvent open to object magicmap"), "{log}");
        a.loaded("magicmap");
        assert!(!a.take_log().join("\n").contains("handed over now"), "once");
    }

    #[test]
    fn a_character_loaded_while_playing_gets_init_then_and_can_be_clicked() {
        // Daventry's raven `Ravens` (`stngrl.cs`: loadKQ ravensrh.kq): its
        // click box is made at the start, off: no Init at the start, no
        // click; the load switches it on.
        let mut a = with_object("if test $2 == ConnorAction\n loadKQ rav.kq\nendif\n", "x");
        a.world.sources.insert("rav.cs".into(), b"if test $2 == Init\n set R::init $1\nelse if test $2 == ConnorAction\n set R::clicked $1\nendif\nendif\n".to_vec());
        let mut rav = Clickable::plain("Ravens", "KQMonster", [-100.0; 3], [100.0; 3], Placement::at([0.0, 500.0, 0.0]), 0xC022);
        rav.script = Some("rav.cs".into());
        rav.gone = true;
        a.world.clickables.push(rav);
        a.set_dormant([("rav.kq".to_string(), "Ravens".to_string(), Some("rav.cs".to_string()))]);
        a.start();
        assert_eq!(a.scripts.vars.get("R::init"), None, "no Init before the load");
        a.click("Ravens", [0.0, 0.0, 0.0], 2350.0, None);
        assert_eq!(a.scripts.vars.get("R::clicked"), None, "not clickable before the load");
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        a.update();
        assert_eq!(a.scripts.vars.get("R::init"), Some("Ravens"));
        a.click("Ravens", [0.0, 0.0, 0.0], 2350.0, None);
        assert_eq!(a.scripts.vars.get("R::clicked"), Some("Ravens"));
    }

    #[test]
    fn load_kq_while_playing_calls_init_at_once_and_refuses_a_name_in_use() {
        // objects.md "Where a world's objects come from" rule 6 (Q90 b, d).
        let mut a = with_object("loadKQ new.kq\nset T::after $W::init\nloadKQ dup.kq\n", "x");
        a.world.sources.insert("new.cs".into(), b"if test $2 == Init\n set W::init $1\nendif\n".to_vec());
        a.world.sources.insert("again.cs".into(), b"loadKQ dup.kq\n".to_vec());
        a.set_dormant([
            ("new.kq".to_string(), "newthing".to_string(), Some("new.cs".to_string())),
            ("dup.kq".to_string(), "basket1".to_string(), None),
        ]);
        a.world.known.insert("basket1".into());
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        // Init ran during the loadKQ line, before the next line.
        assert_eq!(a.scripts.vars.get("T::after"), Some("newthing"));
        let log = a.take_log().join("\n");
        assert!(log.contains("ERROR loadKQ dup.kq: a live object already has that name (basket1)"), "{log}");
        assert!(!a.world.requests.iter().any(|r| matches!(r, Request::Load { name, .. } if name == "basket1")));
        // Deleted in the same event: still refused; free in the next one.
        let mut b = with_object("if test $2 == ConnorAction\n deleteObject basket1\n loadKQ dup.kq\nendif\n", "x");
        b.world.sources.insert("again.cs".into(), b"loadKQ dup.kq\n".to_vec());
        b.set_dormant([("dup.kq".to_string(), "basket1".to_string(), None)]);
        b.world.known.insert("basket1".into());
        b.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        assert!(b.take_log().join("\n").contains("deleted in this same event"));
        b.scripts.call("again.cs", &[], &mut b.world);
        assert!(b.world.requests.iter().any(|r| matches!(r, Request::Load { name, .. } if name == "basket1")));
    }

    /// A made-up script in the style of `fishies.cs` (not a copy).
    const FISH: &str = "if test $2 == Init\n set F::init $1\nendif\nif test $2 == ConnorAction\n if test $F::full == true\n  set F::full false\n  sendEvent 1.0 $1 KQCueEvent 1 0\n  deleteObject $1\n  KQSound::play eat.aud\n  sendEvent 0 Connor KQStatsChangeRequestEvent 2 0 0 0 0\n endif\nendif\n";

    fn with_clickables(script: Option<&str>) -> Active {
        let mut fish = Clickable::plain("fishies.01", "KQAnimObject", [-200.0, -200.0, 0.0], [200.0, 200.0, 300.0], Placement::at([0.0; 3]), 33);
        fish.script = script.map(|_| "fish.cs".to_string());
        let sources = [("fish.cs".to_string(), FISH.as_bytes().to_vec())];
        let mut v = Vars::default();
        v.set("F::full", "true".into());
        let mut a = Active::new(v, vec![], vec![fish], ["Connor".to_string()], sources);
        a.start();
        a
    }

    /// `prscbolt.kq` with `scbolt.kqs`'s `BOUNDS.KQ` box (data).
    fn scbolt() -> kq8_data::characters::ProjectileKeys {
        let mut p = kq8_data::characters::ProjectileKeys::from_section(&kq8_data::kq_text::parse(b"[Arrow]\nclassType=KQProjectile\nshapeName=scbolt.kqs\nvelocity=8000\nmaxDistance=18000\nmeshName=arrow\n")[0]).unwrap();
        p.bounds = Some(([-50.0, 0.0, 0.0], [50.0, 470.0, 50.0]));
        p
    }

    /// One bolt update, with the flat ground at 100.
    fn fly(a: &mut Active) {
        a.world.bolts_step(&FlatGround, &[], &[]);
    }

    /// Daventry's `prhammer.kq` with `hammer.kqs`'s `BOUNDS.KQ` box (data).
    fn prhammer() -> kq8_data::characters::ProjectileKeys {
        let mut p = kq8_data::characters::ProjectileKeys::from_section(&kq8_data::kq_text::parse(b"[Hammer]\nclassType=KQHammer\nshapeName=hammer.kqs\nvelocity=24000\nmaxDistance=15000\nmeshName=hammer\nmodifier=30\nminDamage=0\nmaxDamage=300\n")[0]).unwrap();
        p.bounds = Some(([-90.0, 370.0, 0.0], [80.0, 470.0, 70.0]));
        p
    }

    #[test]
    fn the_hammer_s_damage_is_capped_then_raised() {
        // azriel-hammer.md rule 8 and "Do not reproduce" (the order kept).
        assert_eq!(crate::fight::hammer_damage(30, 10, 0, 300), 40);
        assert_eq!(crate::fight::hammer_damage(30, 400, 0, 300), 300);
        assert_eq!(crate::fight::hammer_damage(0, 10, 0, 0), 0, "a world without the keys: 0");
        assert_eq!(crate::fight::hammer_damage(30, 10, 50, 20), 50, "a minimum above the maximum wins");
    }

    #[test]
    fn the_hammer_hits_one_character_flies_back_and_is_caught() {
        // azriel-hammer.md rules 7-9 (M6 6b-2): Connor 5,000 south of gob,
        // a second character behind gob on the same line.
        let mut a = fighter();
        a.world.anims[0].character.as_mut().unwrap().collision_type = 0x42;
        a.world.characters_solid.insert("gob".into());
        let mut second = a.world.anims[0].clone();
        second.player.name = "gob2".into();
        second.player.base.position = [0.0, 3000.0, 100.0];
        a.world.anims.push(second);
        a.world.characters_solid.insert("gob2".into());
        a.world.connor_at = Some([0.0, -5000.0, 100.0]);
        a.world.launch_bolt("Connor", "prhammer.kq", &prhammer(), [0.0, -4400.0, 1300.0], [0.0, 5000.0, 1300.0], 10, "test");
        assert_eq!(a.world.bolts[0].name, "hammer1");
        for _ in 0..12 {
            fly(&mut a);
        }
        assert!(a.world.bolts.is_empty(), "back in his hands");
        let log = a.world.fight_log.join("\n");
        assert!(log.contains("touches gob at") && log.contains("a hit of 40 (modifier 30 + ranged damage 10 = 40, capped at 300, at least 0: 40), Projectile"), "{log}");
        assert!(!log.contains("touches gob2"), "one thing only: {log}");
        // Out: 1,600 per update; the touch in update 3 (cylinder at y −1,035
        // minus the ball): put back at its place after update 2.
        assert!(log.contains("hammer1: turns back (its touch) at (") && log.contains(", -1200, 1300), its place at the start of the update; 3200 flown out, range back 3200 (its count 4800 - one step 1600: back to its start point)"), "{log}");
        // Back to its start point, where Connor stands: he catches it.
        assert!(log.contains("hammer1 update 6 (back): touches Connor at") && log.contains("hammer1: the way back ends (touching Connor)"), "{log}");
        assert_eq!(a.world.hammers_back.len(), 1);
        assert_eq!(a.world.hammers_back[0].0, "Connor");
        assert_eq!(a.world.anims[1].character.as_ref().unwrap().fight.as_ref().unwrap().stats.0[0], 15, "gob2 untouched");
    }

    #[test]
    fn the_hammer_turns_back_at_its_range_and_at_the_ground() {
        // Rules 7, 9: nothing in the way: out past 15,000, then back to its
        // start point.
        let mut a = fighter();
        a.world.connor_at = Some([0.0, 1_000_000.0, 100.0]);
        a.world.launch_bolt("Connor", "prhammer.kq", &prhammer(), [0.0, 0.0, 1300.0], [0.0, -5000.0, 1300.0], 10, "test");
        let mut updates = 0;
        while !a.world.bolts.is_empty() && updates < 40 {
            fly(&mut a);
            updates += 1;
        }
        let log = a.world.fight_log.join("\n");
        // azriel-hammer.md rule 9's worked example (Q148 a): turns at
        // 14,400, range back 14,400, caught after 20 updates (1.33 s).
        assert!(log.contains("hammer1: turns back (more than its range 15000) at (0, -14400, 1300), its place at the start of the update; 14400 flown out, range back 14400"), "{log}");
        assert!(log.contains("hammer1: the way back ends (more than its range 14400): removed; Connor is told it came back, 20 updates after the throw"), "{log}");
        // 14,400 back is reached at update 19; it ends on passing it.
        assert_eq!(updates, 20, "never reaches him: caught anyway");
        // At the ground near him: back at once.
        a.world.hammers_back.clear();
        a.world.launch_bolt("Connor", "prhammer.kq", &prhammer(), [0.0, 0.0, 600.0], [0.0, -700.0, 0.0], 10, "test");
        fly(&mut a);
        fly(&mut a);
        let log = a.world.fight_log.join("\n");
        assert!(log.contains("hammer2: turns back (at or below the floor grid (100)) at (0, 0, 600)"), "{log}");
        assert_eq!(a.world.hammers_back.len(), 1, "{log}");
        // Connor on its line: ignored on the way out, he stops it on the way back.
        a.world.hammers_back.clear();
        a.world.connor_at = Some([0.0, -8000.0, 100.0]);
        a.world.launch_bolt("Connor", "prhammer.kq", &prhammer(), [0.0, 0.0, 1300.0], [0.0, -5000.0, 1300.0], 10, "test");
        for _ in 0..20 {
            fly(&mut a);
        }
        let log = a.world.fight_log.join("\n");
        assert!(log.contains("hammer3 update 5 (out): at (") && !log.contains("hammer3 update 5 (out): touches"), "{log}");
        assert!(log.contains("(back): touches Connor at") && log.contains("hammer3: the way back ends (touching Connor)"), "{log}");
        assert_eq!(a.world.hammers_back.len(), 1);
    }

    #[test]
    fn the_hammer_on_the_lever_runs_its_script_and_spares_immune_ones() {
        // Rule 8: `tmblrcyl` (type 0x461) runs lever1's script; an object
        // with bit 0x4000 takes 0 and gets no ProjImmune.
        let mut a = fighter();
        a.world.connor_at = None;
        let obj = |name: &str, t: u32| crate::collide::BoxCollider {
            name: name.into(),
            min: [-300.0, -300.0, 0.0],
            max: [300.0, 300.0, 2000.0],
            placement: Placement::at([0.0, -4000.0, 100.0]),
            kind: crate::collide::ColliderKind { collision_type: t, ..Default::default() },
        };
        a.world.launch_bolt("Connor", "prhammer.kq", &prhammer(), [0.0, 0.0, 1300.0], [0.0, -5000.0, 1300.0], 10, "test");
        for _ in 0..3 {
            a.world.bolts_step(&FlatGround, &[], &[obj("tmblrcyl", 0x461)]);
        }
        assert_eq!(a.world.hammer_calls, vec!["lever1".to_string()]);
        assert!(a.world.fight_log.join("\n").contains("object tmblrcyl at") && a.world.fight_log.join("\n").contains("no damage; lever1's script runs with lever1 ConnorAction"));
        a.world.hammer_calls.clear();
        a.world.bolts.clear();
        a.world.launch_bolt("Connor", "prhammer.kq", &prhammer(), [0.0, 0.0, 1300.0], [0.0, -5000.0, 1300.0], 10, "test");
        for _ in 0..3 {
            a.world.bolts_step(&FlatGround, &[], &[obj("statue", 0x4001)]);
        }
        let log = a.world.fight_log.join("\n");
        assert!(log.contains("object statue at") && log.contains("a hit of 0, no ProjImmune"), "{log}");
        assert!(a.world.immune_calls.is_empty() && a.world.hammer_calls.is_empty());
    }

    /// `PRweeper.kq` (`KQWeepBolt`, U-11) with `weepbolt.kqs`'s `BOUNDS.KQ` box (data).
    fn prweeper() -> kq8_data::characters::ProjectileKeys {
        let mut p = kq8_data::characters::ProjectileKeys::from_section(
            &kq8_data::kq_text::parse(
                b"[WeeperBolt]\nclassType=KQWeepBolt\ncolliderMask=13\nshapeName=weepbolt.kqs\nvelocity=8000\nmaxDistance=10000\nduration=3\nsuckFile=lifesuck.kq\nsuckEnd=lifesuk2.kq\nsuckSound=lifesuck.wav\nmeshName=flsh\nmustReact=1\nfireAnim=suck\nhurtAnim=magicReact\ndoneAnim=suckstop\nshootOffset=1400\nhitOffset=1000\n",
            )[0],
        )
        .unwrap();
        p.bounds = Some(([-40.0, 0.0, 0.0], [40.0, 240.0, 50.0]));
        p
    }

    fn setup_weeper_world(connor_health: i64, connor_protection: i64) -> Active {
        let mut a = fighter();
        let o = &mut a.world.anims[0];
        o.player.movements.push(crate::named_anim::tests::movement("suck", 0.0, 1.0, false, true, vec![]));
        o.player.movements.push(crate::named_anim::tests::movement("suckstop", 0.0, 1.0, false, false, vec![]));
        o.player.start("attack");
        o.player.phase = 0.6;
        let c = o.character.as_mut().unwrap();
        c.ai.as_mut().unwrap().alarmed = true;
        let f = c.fight.as_mut().unwrap();
        f.settings.ranged_weapon = Some("INVITEM_WeeperEyes".into());
        f.settings.projectile = Some("prweeper.kq".into());
        f.settings.shoot_offsets = vec![("INVITEM_All".into(), [0.0, 0.0, 1500.0])];
        a.world.projectiles.insert("prweeper.kq".into(), prweeper());
        let suck1 = crate::named_anim::tests::still_then_open("lifesuck");
        let suck2 = crate::named_anim::tests::still_then_open("lifesuc2");
        a.world.set_templates([
            ("lifesuck.kq".to_string(), Template { name: "lifesuck".into(), script: None, placement: Placement::at([0.0; 3]), kind: TemplateKind::Anim(Box::new(suck1)), dithered: 0, class: "KQAnimObject".into() }),
            ("lifesuk2.kq".to_string(), Template { name: "lifesuc2".into(), script: None, placement: Placement::at([0.0; 3]), kind: TemplateKind::Anim(Box::new(suck2)), dithered: 0, class: "KQAnimObject".into() }),
        ]);
        a.world.connor_at = Some([0.0, -2500.0, 100.0]);
        a.set_connor_stats(ConnorStats { stats: Stats([connor_health, 10, 5, connor_protection, 0]), level: 3 });
        a
    }

    #[test]
    fn weep_bolt_drains_connor_bypasses_protection_and_ends_cleanly() {
        // ranged-weapons.md 9 (U-11, Q194): invisible collider, shootOffsets fallback,
        // Special check, chain pieces, loop sound, 11 plain damage over 3s, release to Wait.
        let mut a = setup_weeper_world(20, 100);
        a.world.character_do(0);
        assert_eq!(a.world.bolts.len(), 1);
        assert!(a.world.bolts[0].shape.is_none(), "KQWeepBolt is never drawn");
        assert_eq!(a.world.bolts[0].position, [0.0, 0.0, 1600.0], "used INVITEM_All shootOffsets (0, 0, 1500)");

        // Fly until the bolt hits Connor (~4 updates over ~2500 units at 8000/15 per update).
        while !a.world.bolts.is_empty() {
            a.world.updates += 1;
            a.world.bolts_step(&FlatGround, &[], &[]);
        }
        assert_eq!(a.world.weep_drains.len(), 1);
        let pieces = a.world.weep_drains[0].pieces.clone();
        assert_eq!(pieces.len(), crate::fight::weep_chain_count((2500f32 * 2500.0 + 400.0 * 400.0).sqrt()));
        assert_eq!(pieces.len(), 8);
        assert!(matches!(a.world.loop_sounds.as_slice(), [crate::sound::LoopOrder::Start { start, .. }] if start.name == "lifesuck.wav" && start.looping));
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::ConnorSpecial { items, hold: true, .. } if items == "magicReact")));
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::Spawn { file, name, .. } if file == "lifesuck.kq" && name == &pieces[0])));
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::Spawn { file, name, .. } if file == "lifesuk2.kq" && name == pieces.last().unwrap())));
        let shooter_char = a.world.anims[0].character.as_deref().unwrap();
        assert_eq!(shooter_char.state, crate::character::State::Special);
        assert!(shooter_char.special_hold);
        assert_eq!(a.world.anims[0].player.movement_name(), "suck");

        // Second bolt while Connor is already in Special / being drained vanishes cleanly.
        a.world.requests.clear();
        a.world.loop_sounds.clear();
        a.world.connor_state = Some(crate::character::state_number::SPECIAL);
        a.world.launch_bolt("gob", "prweeper.kq", &prweeper(), [0.0, 0.0, 1600.0], [0.0, -2500.0, 1075.0], 0, "second");
        for _ in 0..8 {
            if a.world.bolts.is_empty() {
                break;
            }
            a.world.updates += 1;
            a.world.bolts_step(&FlatGround, &[], &[]);
        }
        assert!(a.world.bolts.is_empty());
        assert_eq!(a.world.weep_drains.len(), 1, "no second drain while target is in Special");
        assert!(a.world.loop_sounds.is_empty());

        // Advance the rest of the 3.0s duration (~45 total drain updates).
        let mut safety = 0;
        while !a.world.weep_drains.is_empty() && safety < 60 {
            a.world.updates += 1;
            a.world.bolts_step(&FlatGround, &[], &[]);
            safety += 1;
        }
        assert!(a.world.weep_drains.is_empty());
        // 11 ticks (updates 4, 8, ..., 44): protection=100 bypassed, no flinch/ouch requests.
        assert_eq!(a.world.connor_stats.unwrap().stats.0[0], 9);
        assert!(!a.world.requests.iter().any(|r| matches!(r, Request::ConnorHurt { .. })));
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::ConnorWait { .. })));
        assert!(matches!(a.world.loop_sounds.as_slice(), [crate::sound::LoopOrder::Stop { .. }]));
        for p in &pieces {
            assert!(a.world.deleted.contains(&p.to_ascii_lowercase()), "chain piece {p} should be deleted");
        }
        let shooter_char = a.world.anims[0].character.as_deref().unwrap();
        assert_eq!((shooter_char.state, shooter_char.special_hold), (crate::character::State::Special, false));
        assert_eq!(a.world.anims[0].player.movement_name(), "suckstop");
        let expected_next = a.world.now() + f64::from(shooter_char.fight.as_ref().unwrap().settings.attack_delay);
        assert!((shooter_char.fight.as_ref().unwrap().attack_time - expected_next).abs() < 1e-6);
    }

    #[test]
    fn weep_drain_ends_when_shooter_dies_and_kills_connor_below_zero() {
        // Subcase A: shooter dies mid-drain -> chain, loop sound, ConnorWait end cleanly.
        let mut a = setup_weeper_world(20, 0);
        a.world.character_do(0);
        while !a.world.bolts.is_empty() {
            a.world.updates += 1;
            a.world.bolts_step(&FlatGround, &[], &[]);
        }
        assert_eq!(a.world.weep_drains.len(), 1);
        let pieces = a.world.weep_drains[0].pieces.clone();
        a.world.requests.clear();
        a.world.loop_sounds.clear();
        a.world.character_dies(0, crate::fight::HitKind::Normal, false);
        a.world.updates += 1;
        a.world.bolts_step(&FlatGround, &[], &[]);
        assert!(a.world.weep_drains.is_empty());
        assert!(matches!(a.world.loop_sounds.as_slice(), [crate::sound::LoopOrder::Stop { .. }]));
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::ConnorWait { .. })));
        for p in &pieces {
            assert!(a.world.deleted.contains(&p.to_ascii_lowercase()));
        }

        // Subcase B: drain taking Connor below 0 emits ConnorDies and not ConnorWait.
        let mut b = setup_weeper_world(2, 0);
        b.world.character_do(0);
        while !b.world.bolts.is_empty() {
            b.world.updates += 1;
            b.world.bolts_step(&FlatGround, &[], &[]);
        }
        b.world.requests.clear();
        b.world.loop_sounds.clear();
        for _ in 0..20 {
            if b.world.weep_drains.is_empty() {
                break;
            }
            b.world.updates += 1;
            b.world.bolts_step(&FlatGround, &[], &[]);
        }
        assert!(b.world.weep_drains.is_empty());
        assert!(b.world.connor_dying);
        assert_eq!(b.world.connor_stats.unwrap().stats.0[0], -1);
        assert!(b.world.requests.iter().any(|r| matches!(r, Request::ConnorDies { .. })));
        assert!(!b.world.requests.iter().any(|r| matches!(r, Request::ConnorWait { .. })), "dead Connor must not return to Wait");
        assert!(matches!(b.world.loop_sounds.as_slice(), [crate::sound::LoopOrder::Stop { .. }]));
        assert_eq!(b.world.anims[0].player.movement_name(), "suckstop");
    }

    #[test]
    fn a_bolt_flies_straight_and_hits_the_first_character() {
        // ranged-weapons.md rules 26-30 (M5 5f-1).
        let mut a = fighter();
        a.world.anims[0].character.as_mut().unwrap().collision_type = 0x42;
        a.world.characters_solid.insert("gob".into());
        a.world.connor_at = Some([0.0, 50_000.0, 100.0]);
        // From 5,000 south of gob (at 0, 0, 100) at 1,000 up, aimed level at it.
        a.world.launch_bolt("shooter", "prscbolt.kq", &scbolt(), [0.0, -5000.0, 1000.0], [0.0, 0.0, 1000.0], 5, "test");
        let b = a.world.bolts[0].clone();
        assert!((b.heading - std::f32::consts::PI).abs() < 1e-4 && b.pitch.abs() < 1e-6, "{b:?}");
        let balls = b.balls.clone().unwrap();
        assert_eq!((balls.radius, balls.heights.clone()), (235.0, vec![235.0]), "one ball of 235 (Q140 a)");
        fly(&mut a);
        let y = a.world.bolts[0].position[1];
        assert!((y + 5000.0 - 8000.0 / 15.0).abs() < 0.1, "533 per update: {y}");
        for _ in 0..10 {
            fly(&mut a);
        }
        assert!(a.world.bolts.is_empty());
        let log = a.world.fight_log.join("\n");
        // Gob's cylinder: radius 800 (+235), so the ball touches it at y −1,035.
        assert!(log.contains("bolt1 update 8: touches gob at (") && log.contains(", -1035, 1000), 3965 travelled") && log.contains("a hit of 5, Projectile"), "{log}");
        assert!(log.contains("gob: hit by shooter, Projectile"), "{log}");
        // Pitched: aimed 1,000 down over 5,000, asin(1000 / 5099).
        a.world.launch_bolt("shooter", "prscbolt.kq", &scbolt(), [0.0, -5000.0, 2000.0], [0.0, 0.0, 1000.0], 5, "test");
        let p = a.world.bolts[0].pitch.to_degrees();
        assert!((p + 11.31).abs() < 0.01, "{p}");
    }

    #[test]
    fn a_bolt_ends_at_the_floor_grid_or_its_range_and_spares_its_shooter() {
        let mut a = fighter();
        a.world.anims[0].character.as_mut().unwrap().collision_type = 0x42;
        a.world.characters_solid.insert("gob".into());
        a.world.connor_at = None;
        // Shot by gob itself from inside its own cylinder: not hit (rule 29);
        // level at 1,000 up, away from anything: gone after 34 updates (18,133 > 18,000).
        a.world.launch_bolt("gob", "prscbolt.kq", &scbolt(), [0.0, 0.0, 1000.0], [0.0, -5000.0, 1000.0], 5, "test");
        for _ in 0..33 {
            fly(&mut a);
        }
        assert_eq!(a.world.bolts.len(), 1);
        fly(&mut a);
        assert!(a.world.bolts.is_empty());
        let log = a.world.fight_log.join("\n");
        assert!(log.contains("bolt1 update 34: at (0, -18133, 1000), 18133 travelled; more than its range 18000: removed"), "{log}");
        // Aimed down at the ground: removed below the floor grid (100).
        a.world.launch_bolt("shooter", "prscbolt.kq", &scbolt(), [0.0, -20_000.0, 600.0], [0.0, -19_000.0, 0.0], 5, "test");
        fly(&mut a);
        fly(&mut a);
        assert!(a.world.bolts.is_empty());
        assert!(a.world.fight_log.join("\n").contains("at or below the floor grid (100): removed, no damage"));
    }

    #[test]
    fn a_character_s_bolt_starts_at_its_arrow_part_found_once() {
        // ranged-weapons.md rule 24 (M5 5f-2): spbattck's `arrow` at its
        // `do` frame, about (−55, −1,367, 954); gob faces −y (heading 0).
        let mut a = fighter();
        {
            let o = &mut a.world.anims[0];
            let attack = o.player.movements.iter_mut().find(|m| m.name == "attack").unwrap();
            attack.frame_parts = (0..16).map(|k| if k == 9 { vec![("arrow".to_string(), kq8_data::shape::Transform { flags: 0, m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], p: [-55.0, -1367.0, 954.0] })] } else { vec![] }).collect();
            o.player.start("attack");
            // The update that passed its `do` cue (0.5, frame 8) ends at
            // 0.6: frame 9, shown now, counts (Q140 c).
            o.player.phase = 0.6;
            let c = o.character.as_mut().unwrap();
            let f = c.fight.as_mut().unwrap();
            f.settings.ranged_weapon = Some("INVITEM_SmCrossbow".into());
            f.settings.projectile = Some("Prscbolt.kq".into());
            c.ai.as_mut().unwrap().alarmed = true;
        }
        a.world.projectiles.insert("prscbolt.kq".into(), scbolt());
        a.world.connor_at = Some([0.0, -8000.0, 100.0]);
        a.world.character_do(0);
        let b = a.world.bolts[0].clone();
        assert_eq!(b.position.map(f32::round), [-55.0, -1367.0, 1054.0], "gob at (0, 0, 100) + the part");
        let log = a.world.fight_log.join("\n");
        assert!(log.contains("start offset (-55, -1367, 954): its part 'arrow' in frame 9 of 'attack' (kept from now on)"), "{log}");
        // Kept: a later shot from another frame starts at the same offset.
        a.world.anims[0].player.phase = 0.0;
        a.world.character_do(0);
        assert!(a.world.fight_log.join("\n").contains("start offset (-55, -1367, 954): kept from an earlier shot"));
    }

    #[test]
    fn connor_s_bolt_starts_at_the_crossbow_part_and_flies_to_the_aim_point() {
        // ranged-weapons.md rules 17, 21-25 (M5 5f-4, 5f-5).
        let mut a = fighter();
        a.world.anims[0].character.as_mut().unwrap().collision_type = 0x42;
        a.world.characters_solid.insert("gob".into());
        a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 5, 0, 0]), level: 1 });
        a.world.projectiles.insert("prscbolt.kq".into(), scbolt());
        a.world.connor_projectile = Some("Prscbolt.kq".into());
        a.world.connor_shoot_offset = [-315.0, -327.0, 1027.0];
        // Connor 5,000 south of gob, facing it (heading pi: +y).
        let r = kq8_data::objects::rotation([0.0, 0.0, std::f32::consts::PI]);
        a.world.connor_shoot([0.0, -5000.0, 100.0], r, Some(([-231.0, -832.0, 1067.0], "test part".into())), [0.0, 0.0, 1167.0], "attack");
        let b = a.world.bolts[0].clone();
        assert_eq!(b.position.map(f32::round), [231.0, -4168.0, 1167.0], "832 ahead, 231 to his right, 1,067 up");
        assert_eq!((b.damage, b.shooter.as_str()), (5, "Connor"));
        assert_eq!(a.world.connor_shoot_offset, [-231.0, -832.0, 1067.0], "kept as his shoot offset");
        for _ in 0..10 {
            fly(&mut a);
        }
        assert!(a.world.fight_log.join("\n").contains("gob: hit by Connor, Projectile"));
        // No part in the frame: his shoot offset; NoRanged: no bolt.
        a.world.connor_shoot([0.0, -5000.0, 100.0], r, None, [0.0, 0.0, 1167.0], "attack");
        assert!(a.world.fight_log.join("\n").contains("start offset (-231, -832, 1067): no such part in the frame: his shoot offset"));
        a.world.connor_projectile = None;
        a.world.connor_shoot([0.0, -5000.0, 100.0], r, None, [0.0, 0.0, 1167.0], "attack");
        assert!(a.world.fight_log.join("\n").contains("he has no bolt file (NoRanged): no shot"));
    }

    #[test]
    fn a_bolt_on_an_immune_character_does_no_damage_and_tells_its_script() {
        // Rule 30: type bit 0x4000 (the Wizard and the Knight, 0xC021).
        let mut a = fighter();
        a.world.anims[0].character.as_mut().unwrap().collision_type = 0xC021;
        a.world.characters_solid.insert("gob".into());
        a.world.connor_at = None;
        a.world.launch_bolt("shooter", "prscbolt.kq", &scbolt(), [0.0, -3000.0, 1000.0], [0.0, 0.0, 1000.0], 5, "test");
        for _ in 0..6 {
            fly(&mut a);
        }
        let log = a.world.fight_log.join("\n");
        assert!(log.contains("has the immune bit 0x4000: a hit of 0, its script gets ProjImmune"), "{log}");
        assert_eq!(a.world.anims[0].character.as_ref().unwrap().fight.as_ref().unwrap().stats.0[0], 15);
        assert_eq!(a.world.immune_calls, vec!["gob".to_string()]);
    }

    #[test]
    fn connor_s_hit_on_a_scripted_object_kills_it_below_0() {
        // M5 5c fix 5: doors.md rules 19-20, anim-scripts.md rule 19 (all 0
        // without a stats= line); a barrel's type 0x141 (not clickable).
        let script = "if test $2 == Die\n set B::died $1 $3\nendif\n";
        let mut barrel = Clickable::plain("barrel.07", "KQObject", [-300.0, -310.0, 0.0], [300.0, 310.0, 680.0], Placement::at([0.0, 0.0, 100.0]), 0x141);
        barrel.script = Some("barelup.cs".into());
        let mut a = Active::new(Vars::default(), vec![], vec![barrel], ["Connor".to_string()], [("barelup.cs".to_string(), script.as_bytes().to_vec())]);
        a.start();
        a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 0, 0, 0]), level: 1 });
        assert_eq!(a.pick_attack([0.0, -5000.0, 400.0], [0.0, 1.0, 0.0]).map(|(n, _)| n).as_deref(), Some("barrel.07"));
        assert!(a.pick([0.0, -5000.0, 400.0], [0.0, 1.0, 0.0]).is_none(), "the plain click doesn't pick it");
        a.world.connor_do([0.0, -1500.0, 100.0], std::f32::consts::PI, 2350.0, Some("barrel.07"), false, "attack");
        let log = a.world.fight_log.join("\n");
        assert!(log.contains("hits object barrel.07") && log.contains("health 0 -> -") && log.contains("Die Normal"), "{log}");
        a.update();
        assert_eq!(a.scripts.vars.get("B::died"), Some("barrel.07 Normal"));
    }

    #[test]
    fn connor_s_hit_on_a_door_runs_die_below_0() {
        // doors.md rules 18-20 (Daventry's Tombdor2, stats=1 0 0 0 0): the
        // swing's target is the door (ranged-weapons.md rule 32); a door
        // without a stats= line keeps its 10,000.
        let script = "if test $2 == Die\n set D::died $1 $3\nendif\n";
        let mut a = super::tests::active(script, &[]);
        a.start();
        a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 0, 0, 0]), level: 1 });
        a.set_stats("Condoor", Stats([crate::stats::DOOR_HEALTH, 0, 0, 0, 0]));
        a.world.connor_do([0.0, -1500.0, 0.0], std::f32::consts::PI, 2350.0, Some("Condoor"), false, "attack");
        a.update();
        let log = a.world.fight_log.join("\n");
        assert!(log.contains("hits object Condoor") && !log.contains("Die Normal"), "{log}");
        assert_eq!(a.scripts.vars.get("D::died"), None, "10,000 health: still above 0");
        a.set_stats("Condoor", Stats([1, 0, 0, 0, 0]));
        a.world.connor_do([0.0, -1500.0, 0.0], std::f32::consts::PI, 2350.0, Some("Condoor"), false, "attack");
        a.update();
        assert_eq!(a.scripts.vars.get("D::died"), Some("Condoor Normal"));
    }

    #[test]
    fn a_scripted_clickable_eats_itself_once() {
        let mut a = with_clickables(Some("fish.cs"));
        assert_eq!(a.scripts.vars.get("F::init"), Some("fishies.01"), "Init (Q64 c stand-in)");
        let near = [0.0, -1000.0, 0.0];
        let r = a.click("fishies.01", near, 2350.0, None);
        assert_eq!(r, ClickResult::Script(["fishies.01", "ConnorAction", "do", "do"].map(String::from).to_vec()));
        assert!(a.world.clickables[0].gone);
        // It still turns Connor: the removal waits for the end of the
        // event (clicking.md rule 22; our reading, Q105).
        assert!(matches!(&a.world.requests[..], [Request::Delete { name, .. }, Request::ClickTurn { name: t, .. }] if name == "fishies.01" && t == "fishies.01"));
        let log = a.take_log().join("\n");
        assert!(log.contains("KQSound::play eat.aud: plain sound started"), "{log}");
        assert!(matches!(&a.world.sounds[..], [s] if s.name == "eat.aud" && s.placed.is_none() && !s.looping && s.group == 0));
        assert!(log.contains("deleteObject fishies.01: clickable object deleted"), "{log}");
        // Gone: not picked, a click does nothing, its cue (1 s later) is dropped.
        assert_eq!(a.pick([0.0, -5000.0, 100.0], [0.0, 1.0, 0.0]), None);
        assert_eq!(a.click("fishies.01", near, 2350.0, None), ClickResult::Nothing);
        for _ in 0..20 {
            a.update();
        }
        let log = a.take_log().join("\n");
        assert!(log.contains("KQStatsChangeRequestEvent 2 0 0 0 0 to Connor") && log.contains("Connor's stats unknown"), "{log}");
        assert!(log.contains("event KQCueEvent 1 0 to fishies.01 (sent by fish.cs line 7): deleted; dropped"), "{log}");
    }

    #[test]
    fn a_click_call_asks_for_a_turn_to_the_object_after_the_script() {
        // clicking.md rules 25-29: after the ConnorAction call, a turn to
        // the object's placement point; not with doNotPointAt; not for a
        // stock remark.
        let mut a = with_object("set Clicked $3
", "x");
        a.world.requests.clear();
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        assert!(matches!(&a.world.requests[..], [Request::ClickTurn { name, target, at }] if name == "basket1" && *target == [0.0, 0.0] && at.contains("(do)")));
        let log = a.take_log().join("
");
        assert!(log.contains("click basket1: call do: turn to basket1 at (0, 0) asked for"), "{log}");
        a.world.requests.clear();
        a.world.objects[0].do_not_point_at = true;
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        assert!(a.world.requests.is_empty());
        assert!(a.take_log().join("
").contains("call do: doNotPointAt: no turn (rule 29)"));
        // Out of reach, tooFarAwayAction 0: the stock remark, no call.
        a.world.objects[0].do_not_point_at = false;
        assert_eq!(a.click("basket1", [0.0, -90000.0, 0.0], 2350.0, None), ClickResult::TooFar);
        assert!(a.world.requests.is_empty());
        assert!(a.take_log().join("
").contains("no call: no turn (clicking.md rule 26)"));
        // tooFarAwayAction 1: the TooFar call turns him from any distance.
        a.world.objects[0].too_far_away_action = 1;
        a.click("basket1", [0.0, -90000.0, 0.0], 2350.0, None);
        assert!(matches!(&a.world.requests[..], [Request::ClickTurn { at, .. }] if at.contains("(TooFar)")));
    }

    #[test]
    fn a_picked_up_item_does_not_turn_him_by_default() {
        // clicking.md rule 29: items default to doNotPointAt 1.
        let mut a = with_items(MAKE);
        a.world.requests.clear();
        a.click("NoName0", [1000.0, -3000.0, 500.0], 2350.0, None);
        assert!(!a.world.requests.iter().any(|r| matches!(r, Request::ClickTurn { .. })));
        assert!(a.take_log().join("
").contains("click NoName0: call do: doNotPointAt: no turn (rule 29)"));
    }

    #[test]
    fn a_clickable_without_a_script_is_only_logged() {
        let mut a = with_clickables(None);
        assert_eq!(a.click("fishies.01", [0.0, -1000.0, 0.0], 2350.0, None), ClickResult::NotADoor);
        assert!(a.world.requests.is_empty());
    }

    #[test]
    fn delete_object_on_a_scripted_object_and_on_other_objects() {
        let script = "if test $2 == ConnorAction\n deleteObject $1\n deleteObject keepwall\n set R1 $Console::Return\n deleteObject nothere\n set R2 $Console::Return\nendif\n";
        let mut a = with_object(script, "x");
        a.world.known.insert("keepwall".into());
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        assert!(a.world.objects[0].gone && a.world.objects[0].hidden);
        assert_eq!(a.pick([0.0, -5000.0, 200.0], [0.0, 1.0, 0.0]), None);
        // Any placed object (here `keepwall`) is deleted too: the viewer hides it.
        assert_eq!(a.world.requests.len(), 3, "{}", a.world.log.join("
"));
        assert_eq!((a.scripts.vars.get("R1"), a.scripts.vars.get("R2")), (Some("0"), Some("1")));
        let log = a.take_log().join("\n");
        assert!(log.contains("deleteObject keepwall: placed object deleted") && log.contains("deleteObject: Object \"nothere\" doesn't exist"), "{log}");
    }

    #[test]
    fn delete_object_on_doors_and_chests_and_several_names() {
        let mut a = with_chest(Some("Crystal"));
        let door = active(PLAIN, &[]).world.doors.remove(0);
        a.world.known.insert(door.door.name.to_ascii_lowercase());
        a.world.doors.push(door);
        a.world.sources.insert("d.cs".into(), b"deleteObject Condoor smlchst3\n".to_vec());
        a.scripts.call("d.cs", &[], &mut a.world);
        assert!(a.world.doors[0].gone && a.world.doors[0].collider().is_none());
        assert!(a.world.chests[0].gone && a.world.chests[0].collider().is_none());
        assert_eq!(a.pick([0.0, -5000.0, 400.0], [0.0, 1.0, 0.0]), None);
        assert_eq!(a.click("Condoor", NEAR, 2350.0, None), ClickResult::Nothing);
        assert_eq!(a.world.requests.len(), 2);
        // Deleting again: no such object any more.
        a.scripts.call("d.cs", &[], &mut a.world);
        assert_eq!(a.scripts.vars.get(crate::script::RETURN), Some("1"));
    }

    #[test]
    fn what_an_end_loop_script_sends_with_delay_0_happens_before_drawing() {
        // anim-scripts.md rule 8 (Q119): the Uglybeast's `pivot` → `stand`.
        let script = "if test $2 == ConnorAction\n sendEvent 0 $1 KQAnimPlayEvent open\nelse if test $2 == EndLoop\n sendEvent 0 $1 KQAnimPlayEvent stop\nendif\nendif\n";
        let mut a = with_object(script, "x");
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        let mut n = 0;
        while a.world.objects[0].player.movement_name() != "open" && n < 5 {
            a.update();
            n += 1;
        }
        // Until `open` has played: then, in the update it ends, `stop` is
        // already the movement (never a frame of `open`'s end left over).
        while a.world.objects[0].player.movement_name() == "open" && n < 40 {
            a.update();
            n += 1;
        }
        assert_eq!(a.world.objects[0].player.movement_name(), "stop");
        let log = a.take_log().join("\n");
        assert!(log.contains("handled before drawing"), "{log}");
        let ended = log.lines().find(|l| l.contains("movement 'open' finished")).map(|l| l.split(':').next().unwrap().to_string());
        let stopped = log.lines().find(|l| l.contains("KQAnimPlayEvent stop to")).map(|l| l.split(':').next().unwrap().to_string());
        assert_eq!(ended, stopped, "the same update: {log}");
    }

    #[test]
    fn a_basket_gives_once_and_opens() {
        let mut a = with_object(BASKET, "B::full");
        assert_eq!(a.scripts.vars.get("B::init"), Some("basket1"), "Init at the start (Q64 stand-in)");
        let near = [0.0, -1000.0, 0.0];
        let r = a.click("basket1", near, 2350.0, None);
        assert_eq!(r, ClickResult::Script(["basket1", "ConnorAction", "do", "do"].map(String::from).to_vec()));
        assert_eq!(a.world.items.count("Connor", "INVITEM_Crystal"), 5);
        // The event is handled in the next update, which starts `open`.
        a.update();
        assert_eq!(a.world.objects[0].player.movement_name(), "open");
        for _ in 0..14 {
            a.update();
        }
        assert_eq!(a.scripts.vars.get("B::ended"), None, "open still playing");
        a.update();
        assert_eq!(a.scripts.vars.get("B::ended"), Some("open"), "EndLoop open (clicking.md rule 21)");
        // Second click: empty now, nothing more given.
        a.click("basket1", near, 2350.0, None);
        assert_eq!(a.world.items.count("Connor", "INVITEM_Crystal"), 5);
        // Too far; an item in hand that it doesn't accept.
        assert_eq!(a.click("basket1", [0.0, -6000.0, 0.0], 2350.0, None), ClickResult::TooFar);
        let bread = Item { object: "bread.1".into(), kind: "INVITEM_Bread".into() };
        assert_eq!(a.click("basket1", near, 2350.0, Some(&bread)), ClickResult::Refused);
        // The pick ray finds it.
        assert_eq!(a.pick([0.0, -5000.0, 200.0], [0.0, 1.0, 0.0]).map(|(n, _)| n), Some("basket1".to_string()));
    }

    #[test]
    fn a_small_chest_puts_coins_beside_itself_then_says_empty() {
        let mut a = with_object(SMALL_CHEST, "S::full");
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        let coins = a.world.items.get("NoName0").unwrap().clone();
        assert_eq!((coins.quantity, coins.place, coins.script.as_deref()), (35, Place::World { position: [300.0, 0.0, 0.0], angles: [0.0, 0.0, 1.57] }, Some("coin.cs")));
        a.update();
        assert_eq!(a.world.objects[0].player.movement_name(), "open");
        a.take_log();
        a.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        let log = a.take_log().join("\n");
        assert!(log.contains("KQMonster::speak Connor to Connor: 0 109 14 33 1…1: to itself, no turn; ConnorTalk: queued"), "{log}");
        // A movement it doesn't have: movement 0 under that name
        // (anim-scripts.md rule 5), logged.
        let mut b = with_object("sendEvent 0 $1 KQAnimPlayEvent fly\n", "x");
        b.click("basket1", [0.0, -1000.0, 0.0], 2350.0, None);
        b.update();
        let log = b.take_log().join("\n");
        assert!(log.contains("starts at once: 'fly' (unknown name: movement 0 'stop' plays)"), "{log}");
        assert_eq!((b.world.objects[0].player.current, b.world.objects[0].player.movement_name()), (0, "fly"));
    }

    #[test]
    fn walk_and_run_zones_ask_for_the_run_switch_and_the_camera_range() {
        let mut a = with_trap("if test $2 == On\n KQConner::setRun 0\n KQCamera::setRange 1000 2500\n KQMusic::push minside.aud\nelse if test $2 == Off\n KQCamera::setRange 3000 3000\nendif\nendif\n");
        connor_at(&mut a, 0.0);
        let r = std::mem::take(&mut a.world.requests);
        assert!(matches!(&r[..], [Request::SetRun { run: false, .. }, Request::SetRange { min, max, .. }] if *min == 1000.0 && *max == 2500.0), "{r:?}");
        assert!(a.take_trap_log().join("\n").contains("KQMusic::push minside.aud: due at"));
        // Refused: min not below max; nothing asked.
        connor_at(&mut a, 5000.0);
        assert!(a.world.requests.is_empty());
        assert_eq!(a.scripts.vars.get(crate::script::RETURN), Some("1"));
    }

    #[test]
    fn music_push_and_pop_act_02_s_later_in_order_play_at_once() {
        // sound.md rule 57f, the church trap's pattern (not a copy).
        let mut a = with_trap("if test $2 == On\n KQMusic::push mchurch.aud\n KQMusic::pop mbattle.aud\n KQMusic::play mwizard.aud\nelse if test $2 == Off\n KQMusic::push\n KQMusic::create x\nendif\nendif\n");
        connor_at(&mut a, 0.0);
        assert_eq!(a.world.music, [MusicRequest::Play("mwizard.aud".into())], "play: at once");
        a.world.music.clear();
        // Sent at game time 0; each update handles what is due at its
        // start (0, 1/15, 2/15, 3/15 s).
        for _ in 0..3 {
            a.update();
        }
        assert!(a.world.music.is_empty(), "not before 0.2 s");
        a.update();
        assert_eq!(a.world.music, [MusicRequest::Push("mchurch.aud".into()), MusicRequest::Pop("mbattle.aud".into())], "at 0.2 s, in order");
        connor_at(&mut a, 5000.0);
        let log = a.take_trap_log().join("\n");
        assert!(log.contains("Usage: KQMusic::push music_file"), "{log}");
        assert!(log.contains("KQMusic::create is obsolete, use music.kq instead"), "{log}");
    }
}

#[cfg(test)]
mod talk_tests {
    use super::tests::active;
    use super::*;
    use crate::talk::Voice;
    use kq8_data::msg::{Line, MessageFile, Talkers};

    /// Made-up lines (never the game's): 63/1 and 55/1-2 Connor's.
    fn with_book(a: &mut Active) {
        let line = |noun, seq, raw: &str| Line { tuple: Tuple::new(1000, noun, 0, 0, seq), talker: 4, raw: raw.into() };
        let file = MessageFile { kind: 0x0F, version: 5010, last_id: 0, lines: vec![line(63, 1, "Rip."), line(55, 1, "([#]) A."), line(55, 2, "B.")] };
        a.world.talk.book.add("data/Daventry/English", file, 1000);
        a.world.talk.book.talkers = Talkers::parse(b"(define CONNOR 4)\n");
        a.world.talk.voices = Some(Box::new(|folder, t| Some(Voice { path: format!("{folder}/{}", t.voice_name()), seconds: 0.4, mouths: vec![] })));
        a.scripts.vars.set("Options::Captions", "true".into());
    }

    /// The pattern of a book that waits for Connor's line (not a copy).
    const LISTENER: &str = "if test $2 == Init\n KQMonster::stateChangeNotify $1 Connor\n KQMonster::stateChangeNotify Connor Connor\nelse if test $2 == ConnorAction\n KQMonster::speak Connor Connor 1000 63 0 0 1 1\nelse if test $2 == TalkComplete\n if eval KQMonster::testMessage $3 $4 $5 $6 $7 1000 63 0 0 1\n  set L::heard $3 $4 $5 $6 $7\n endif\nendif\nendif\nendif\n";

    #[test]
    fn talk_complete_reaches_the_notify_group_a_moment_later() {
        let mut a = active(LISTENER, &[]);
        with_book(&mut a);
        a.start();
        let door = a.world.doors[0].door.name.clone();
        a.scripts.call("door.cs", &[door.clone(), "ConnorAction".into()], &mut a.world);
        // 0.4 s = 6 updates: the line ends in update 6; the group hears it
        // through the queue, in that same update (Q119: delay 0 doesn't wait).
        for _ in 0..6 {
            a.update();
        }
        assert_eq!(a.scripts.vars.get("L::heard"), None);
        a.update();
        assert_eq!(a.scripts.vars.get("L::heard"), Some("1000 63 0 0 1"));
        let talk = a.world.take_talk_log().join("\n");
        assert!(talk.contains("Connor has no script (rule 13); notify group: ") && talk.contains("Connor: skipped (the issuer itself"), "{talk}");
        assert!(talk.contains(&format!("TalkComplete 1000 63 0 0 1 to {door} (sent by line #0 of Connor): its script ran")), "{talk}");
        // A different line: testMessage says 1, nothing set.
        a.scripts.vars.set("L::heard", "none".into());
        a.scripts.call("door.cs", &[door.clone(), "TalkComplete".into(), "1000".into(), "55".into(), "0".into(), "0".into(), "1".into()], &mut a.world);
        assert_eq!(a.scripts.vars.get("L::heard"), Some("none"));
        // Cleared: no longer hears.
        a.scripts.call("door.cs", &[], &mut a.world);
        let mut w = &mut a.world;
        w.state_change_notify(&["KQMonster::clearStateChangeNotify".into(), door.clone(), "Connor".into()], "t");
        w = &mut a.world;
        assert!(w.notify["connor"].iter().all(|r| !r.eq_ignore_ascii_case(&door)));
    }

    #[test]
    fn connor_turns_to_the_listener_only_in_wait_or_move() {
        let mut a = active("", &[]);
        with_book(&mut a);
        let door = a.world.doors[0].door.name.clone();
        a.world.connor_at = Some([0.0, -3000.0, 0.0]);
        let speak = |to: &str| -> Vec<String> { ["KQMonster::speak", "Connor", to, "1000", "55", "0", "0", "1", "0"].iter().map(|s| s.to_string()).collect() };
        // Not in Wait or Move: queued at once, no turn.
        a.world.speak(&speak(&door), "t");
        assert!(a.world.requests.is_empty());
        a.update();
        assert!(a.world.talk.is_talking("Connor"));
        a.world.talk.clear("Connor", a.world.now());
        // In Wait or Move: the turn, the lines 0.5 s later; <last> 0 = 2.
        a.world.connor_can_turn = true;
        a.world.speak(&speak(&door), "t");
        assert!(matches!(&a.world.requests[..], [Request::ConnorAuto { auto, .. }] if auto.target == [0.0, 0.0] && auto.cue.is_none()));
        let log = a.world.take_talk_log().join("\n");
        assert!(log.contains("1000 55 0 0 1…2 waits 0.5 s"), "{log}");
        // Not a KQMonster: nothing.
        assert_eq!(a.world.speak(&["KQMonster::speak".into(), door.clone(), "Connor".into(), "0".into(), "0".into(), "0".into(), "1".into(), "1".into(), "1".into()], "t"), "1");
    }

    #[test]
    fn options_captions_accepts_true_case_insensitively_and_one() {
        let mut a = active("", &[]);
        with_book(&mut a);
        let speak: Vec<String> = ["KQMonster::speak", "Connor", "Connor", "1000", "63", "0", "0", "1", "0"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        for (val, want) in [
            ("TRUE", true),
            ("true", true),
            ("1", true),
            ("FALSE", false),
            ("false", false),
            ("0", false),
        ] {
            a.scripts.vars.set("Options::Captions", val.into());
            assert_eq!(a.captions_enabled(), want, "val={val}");
            a.world.talk.clear("Connor", a.world.now());
            a.world.talk.events.clear();
            a.world.speak(&speak, "t");
            a.update();
            let shown = a.world.talk.events.iter().any(|e| {
                matches!(e, crate::talk::TalkEvent::Start { caption: Some(_), .. })
            });
            assert_eq!(shown, want, "caption event mismatch for val={val}");
        }
    }

    #[test]
    fn test_message_takes_9_or_11_words() {
        let mut a = active("", &[]);
        let w = |s: &str| -> Vec<String> { s.split_whitespace().map(str::to_string).collect() };
        assert_eq!(a.world.test_message(&w("KQMonster::testMessage 1000 63 0 0 1 1000 63 0 0 1"), "t"), "0");
        assert_eq!(a.world.test_message(&w("KQMonster::testMessage 1000 63 0 0 1000 63 0 0"), "t"), "0");
        assert_eq!(a.world.test_message(&w("KQMonster::testMessage 1000 63 0 0 1 1000 63 0 0 2"), "t"), "1");
        // The file as 16 bits, the others as bytes.
        assert_eq!(a.world.test_message(&w("KQMonster::testMessage 66536 319 0 0 1000 63 0 0"), "t"), "0");
        assert_eq!(a.world.test_message(&w("KQMonster::testMessage 1 2 3"), "t"), "1");
    }

    #[test]
    fn river_control_handles_empty_wrong_far_and_full_dip_on_both_sides() {
        let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], []);
        let itl = concat!(
            "[InventoryItemTypeList]\nnumItems=5\n",
            "item0=\tKQInventoryItemType\tINVITEM_BrokenShield\t4090\t0\t0\t0\t0\t0\t0\tQuestItem\tID\t0 0 0 1\tNoModeChange\t0\t0\tnone\ta\tb\ts.kqs\tc\t250\t256\n",
            "item1=\tKQInventoryItemType\tINVITEM_RustedBrokenShield\t4100\t0\t0\t0\t0\t0\t0\tQuestItem\tID\t0 0 0 1\tNoModeChange\t0\t0\tnone\ta\tb\ts.kqs\tc\t250\t256\n",
            "item2=\tKQInventoryItemType\tINVITEM_IronLock\t4150\t0\t0\t0\t0\t0\t0\tQuestItem\tID\t0 0 0 1\tNoModeChange\t0\t0\tnone\ta\tb\ts.kqs\tc\t250\t256\n",
            "item3=\tKQInventoryItemType\tINVITEM_RustedLock\t4490\t0\t0\t0\t0\t0\t0\tQuestItem\tID\t0 0 0 1\tNoModeChange\t0\t0\tnone\ta\tb\ts.kqs\tc\t250\t256\n",
            "item4=\tKQInventoryItemType\tINVITEM_SilverCoins\t4010\t0\t0\t0\t0\t0\t1\tMoney\tID\t0 0 0 1\tNoModeChange\t0\t0\tnone\ta\tb\ts.kqs\tc\t250\t256\n",
        );
        a.world.items = crate::item::Items::new(kq8_data::items::ItemTypes::parse(itl.as_bytes()).0, []);
        a.world.talk.book.add(
            "data/DeadCity/English",
            MessageFile {
                kind: 0x0F,
                version: 5010,
                last_id: 0,
                lines: vec![
                    Line { tuple: Tuple::new(2000, 13, 14, 0, 1), talker: 4, raw: "River".into() },
                    Line { tuple: Tuple::new(2000, 8, 7, 16, 1), talker: 4, raw: "([#]PONDERING) I wonder...".into() },
                    Line { tuple: Tuple::new(2000, 8, 7, 16, 2), talker: 4, raw: "([#]TRIUMPHANT) Aha! It rusted!".into() },
                ],
            },
            2000,
        );
        a.world.talk.book.add(
            "GAME/ENGLISH",
            MessageFile {
                kind: 0x0F,
                version: 5010,
                last_id: 0,
                lines: vec![Line { tuple: Tuple::new(0, 0, 0, 14, 1), talker: 4, raw: "Not close enough.".into() }],
            },
            0,
        );
        a.world.talk.book.talkers = Talkers::parse(b"(define CONNOR 4)\n");
        a.world.talk.voices = Some(Box::new(|folder, t| Some(Voice { path: format!("{folder}/{}", t.voice_name()), seconds: 0.4, mouths: vec![] })));
        a.add_river_controls([
            RiverControl {
                name: "rivercn2".into(),
                placement: Placement::at([123125.0, 195000.0, 889.0]),
                min: [0.0, 0.0, -200.0],
                max: [75925.0, 8100.0, 10.0],
                stretch_dist: RIVER_REACH,
                accepts_inventory: Some("INVITEM_BrokenShield,INVITEM_IronLock".into()),
                rusted_one: false,
                gone: false,
            },
            RiverControl {
                name: "rivercn3".into(),
                placement: Placement::at([208975.0, 195000.0, 889.0]),
                min: [0.0, 0.0, -200.0],
                max: [75925.0, 7200.0, 10.0],
                stretch_dist: RIVER_REACH,
                accepts_inventory: Some("INVITEM_BrokenShield,INVITEM_IronLock".into()),
                rusted_one: false,
                gone: false,
            },
        ]);
        a.set_connor_stats(ConnorStats { stats: Stats([10, 10, 0, 0, 0]), level: 1 });
        let shield_name = a.world.items.make("INVITEM_BrokenShield", 1, Place::Carried("Connor".into())).unwrap().name.clone();
        let lock_name = a.world.items.make("INVITEM_IronLock", 1, Place::Carried("Connor".into())).unwrap().name.clone();
        let coins_name = a.world.items.make("INVITEM_SilverCoins", 5, Place::Carried("Connor".into())).unwrap().name.clone();
        let shield = Item { object: shield_name.clone(), kind: "INVITEM_BrokenShield".into() };
        let lock = Item { object: lock_name.clone(), kind: "INVITEM_IronLock".into() };
        let coins = Item { object: coins_name, kind: "INVITEM_SilverCoins".into() };

        // Pickable box hit check (weapons.rs).
        let hits = a.world.box_hits([160000.0, 194000.0, 800.0], [0.0, 1.0, 0.0], CLICKABLE);
        assert!(hits.iter().any(|(n, ..)| n == "rivercn2"), "{hits:?}");

        // Wrong item: refused silently.
        assert_eq!(a.click("rivercn2", [160000.0, 194200.0, 889.0], 2350.0, Some(&coins)), ClickResult::Refused);
        assert!(!a.world.talk.is_talking("Connor"));

        // Distance exact 1,300 -> too far (0/0/14/1).
        assert_eq!(a.click("rivercn2", [160000.0, 193700.0, 889.0], 2350.0, Some(&shield)), ClickResult::TooFar);
        a.update();
        assert!(a.world.take_talk_log().join("\n").contains("0 0 0 14 1"));
        a.world.talk.clear("Connor", a.world.now());

        // Empty-handed -> 2000/13/14/0/1.
        assert_eq!(a.click("rivercn2", [160000.0, 194200.0, 889.0], 2350.0, None), ClickResult::Swallowed);
        a.update();
        let talk = a.world.take_talk_log().join("\n");
        assert!(talk.contains("2000 13 14 0 1"), "{talk}");
        a.world.talk.clear("Connor", a.world.now());

        // Accepted item within reach (< 1300) south of box (cy=194200 < locY=195000 -> face +1300).
        a.world.connor_at = Some([160000.0, 194200.0, 889.0]);
        assert_eq!(a.click("rivercn2", [160000.0, 194200.0, 889.0], 2350.0, Some(&shield)), ClickResult::RiverDip);
        // Update until part 1 ends (0.4 s = 7 updates).
        for _ in 0..8 {
            a.update();
        }
        let reqs = std::mem::take(&mut a.world.requests);
        assert!(reqs.iter().any(|r| matches!(r, Request::HandsOff { on: true, .. })), "{reqs:?}");
        assert!(reqs.iter().any(|r| matches!(r, Request::ConnorAuto { auto, .. } if auto.target == [160000.0, 194200.0 + 1300.0])), "{reqs:?}");
        assert!(reqs.iter().any(|r| matches!(r, Request::Move { who, position, turn, .. } if who == "KQCamera" && *position == [160200.0, 197900.0, 2289.0] && *turn == [-0.2, 0.0, 3.0])), "{reqs:?}");

        // 0.5 s later (8 updates) -> Special dipShield.
        for _ in 0..8 {
            a.update();
        }
        let reqs = std::mem::take(&mut a.world.requests);
        assert!(reqs.iter().any(|r| matches!(r, Request::ConnorSpecial { items, .. } if items == "AnimList=river.anm,away,AnimListOn,dipShield,AnimListOff,out")), "{reqs:?}");

        // 3.5 s after part 1 (53 total since part 1 end; 45 more) -> part 2, item swap, +2000 XP once (level 1 -> 2 with 1990 left).
        for _ in 0..45 {
            a.update();
        }
        assert_eq!(a.world.items.get(&shield_name).unwrap().place, Place::Gone);
        assert!(a.world.items.find("Connor", "INVITEM_RustedBrokenShield").is_some());
        let st = a.world.connor_stats.unwrap();
        assert_eq!((st.level, st.stats.0[4]), (2, 1990));
        assert!(a.world.river_controls[0].rusted_one);
        a.connor_movement_ended("out");
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::HandsOff { on: false, .. })));
        a.world.requests.clear();
        a.world.talk.clear("Connor", a.world.now());

        // Second dip in the same box with IronLock gives RustedLock and 0 extra XP.
        a.world.connor_at = Some([160000.0, 203500.0, 889.0]);
        assert_eq!(a.click("rivercn2", [160000.0, 203500.0, 889.0], 2350.0, Some(&lock)), ClickResult::RiverDip);
        for _ in 0..70 {
            a.update();
        }
        // North side of locY=195000 (cy=203500 >= 195000) faces -1300.
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::ConnorAuto { auto, .. } if auto.target == [160000.0, 203500.0 - 1300.0])));
        assert_eq!(a.world.items.get(&lock_name).unwrap().place, Place::Gone);
        assert!(a.world.items.find("Connor", "INVITEM_RustedLock").is_some());
        let st2 = a.world.connor_stats.unwrap();
        assert_eq!((st2.level, st2.stats.0[4]), (2, 1990), "second dip on same box gives 0 extra XP");
        a.connor_movement_ended("out");
        assert_eq!(a.world.rusted_rivers(), vec!["rivercn2".to_string()]);
    }

    #[test]
    fn get_connor_flag_mouse_action_select_screen_and_loading_hints() {
        let mut a = active("", &[]);
        let w = &mut a.world;
        let words = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();

        // All seven Connor flags round-trip case-insensitively.
        for flag in WorldState::CONNOR_FLAGS {
            let lower = flag.to_ascii_lowercase();
            assert_eq!(w.world_command(&words(&format!("getConnorFlag {lower}")), "t"), Some("0".into()));
            assert_eq!(w.world_command(&words(&format!("setConnorFlag {lower} 1")), "t"), Some("0".into()));
            assert_eq!(w.world_command(&words(&format!("getConnorFlag {flag}")), "t"), Some("1".into()));
        }
        assert!(w.connor_in_temple4);
        assert_eq!(w.world_command(&words("getConnorFlag UnknownFlag"), "t"), Some("0".into()));
        assert_eq!(w.world_command(&words("getConnorFlag"), "t"), Some("0".into()));
        assert_eq!(w.world_command(&words("getConnorFlag MetGirlInDC extra"), "t"), Some("0".into()));

        // mouseAction ignores OS warp, hides Top panel only when y > 60, and tolerates bad arg counts.
        assert_eq!(w.world_command(&words("mouseAction 0 100 60 0"), "t"), Some("0".into()));
        assert!(w.gui_orders.is_empty());
        assert_eq!(w.world_command(&words("mouseAction 0 0 480 0"), "t"), Some("0".into()));
        assert!(matches!(
            w.gui_orders.as_slice(),
            [GuiOrder::Set { group: crate::panels::Group::Top, on: false, .. }]
        ));
        assert_eq!(w.world_command(&words("mouseAction 0 0"), "t"), Some("0".into()));

        // selectScreen accepts 0..=8 and ignores out-of-range / non-numeric inputs safely.
        for id in 0..=8 {
            assert_eq!(w.world_command(&words(&format!("KQGame::selectScreen {id}")), "t"), Some("0".into()));
        }
        assert_eq!(w.world_command(&words("KQGame::selectScreen 9"), "t"), Some("0".into()));
        assert_eq!(w.world_command(&words("KQGame::selectScreen bad"), "t"), Some("0".into()));

        // All 14 loading/cache/world-start commands return Some("0").
        for cmd in [
            "preloadShape hero.dts",
            "preloadResource foo",
            "KQObject::preloadResources obj",
            "purgeResource foo",
            "purgeResources",
            "lockShape hero.dts",
            "lockInterior 1",
            "KQGame::letCatchUp 100",
            "activatePersistMgr 1",
            "setLoadProgress 50",
            "blackOut 1",
            "loadPalette game.ppl",
            "newSky sky.bmp",
            "resetHazeColor",
        ] {
            assert_eq!(w.world_command(&words(cmd), "t"), Some("0".into()), "{cmd}");
        }
    }

    #[test]
    fn allow_shadows_toggles_state_and_queues_request() {
        let mut a = active("", &[]);
        let w = &mut a.world;
        let words = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
        assert!(w.allow_shadows);

        assert_eq!(w.world_command(&words("allowShadows 0"), "t"), Some("0".into()));
        assert!(!w.allow_shadows);
        assert!(matches!(w.requests.pop(), Some(Request::AllowShadows { allow: false, .. })));

        assert_eq!(w.world_command(&words("allowShadows 1"), "t"), Some("0".into()));
        assert!(w.allow_shadows);
        assert!(matches!(w.requests.pop(), Some(Request::AllowShadows { allow: true, .. })));

        // Usage without number leaves setting untouched and emits no request.
        assert_eq!(w.world_command(&words("allowShadows"), "t"), Some("0".into()));
        assert!(w.allow_shadows);
        assert!(w.requests.is_empty());
    }

    #[test]
    fn play_movie_queues_unskippable_request() {
        let mut a = active("", &[]);
        let w = &mut a.world;
        let words = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
        assert_eq!(w.world_command(&words("playMovie W32mdl_1.dll"), "t"), Some("1".into()));
        assert_eq!(w.movie_requests, vec![("W32mdl_1.dll".to_string(), false)]);
    }

    #[test]
    fn load_anim_spawns_kq_anim_once_for_shape_and_anm_forms() {
        let script = "if test $2 == Trigger\n loadAnim @ swmpgas.kqs 0.0 1.0 0 0 100 200 -1\n setDeleteWhenDone $ObjectName 1\n move $ObjectName 3 0 0 1000\nendif\n";
        let mut a = Active::new(
            Vars::default(),
            vec![],
            vec![],
            ["Connor".to_string()],
            [("trigger.cs".to_string(), script.as_bytes().to_vec())],
        );
        a.world.heights = Some(Box::new(|x, y, floor| Some(if floor { x + y + 50.0 } else { 999.0 })));

        assert!(a.run_script("trigger.cs", &["obj".into(), "Trigger".into()]));
        let obj_name = a.scripts.vars.get("ObjectName").unwrap().to_string();
        assert_eq!(obj_name, "NoName0");
        let idx = a.world.anims.iter().position(|o| o.player.name == "NoName0").expect("KQAnimOnce in anims");
        assert!(a.world.anims[idx].player.once);
        assert!(a.world.anims[idx].player.delete_when_done);
        // z = -1 snapped to floor (100 + 200 + 50 = 350), then moved +1000 -> 1350.
        assert_eq!(a.world.anims[idx].player.base.position, [100.0, 200.0, 1350.0]);
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::Spawn { file, name, .. } if file == "swmpgas.kqs" && name == "NoName0")));

        // Runs to completion and auto-deletes when movement finishes.
        for _ in 0..25 {
            a.update();
        }
        assert!(a.world.anims[idx].gone && a.world.is_deleted("NoName0"));

        // .anm form & bad argument count checks.
        let words = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
        let template_player = crate::named_anim::tests::still_then_open("tpl");
        a.world.set_templates([("demo.anm".to_string(), Template {
            name: "tpl".into(),
            script: None,
            placement: Placement::at([0.0; 3]),
            kind: TemplateKind::Anim(Box::new(template_player)),
            dithered: 0,
            class: "KQAnimOnce".into(),
        })]);
        assert_eq!(a.world.world_command(&words("loadAnim anm1 demo.anm open 10 20 30"), "t"), Some("0".into()));
        let anm_idx = a.world.anims.iter().position(|o| o.player.name == "anm1").unwrap();
        assert_eq!(a.world.anims[anm_idx].player.current_name, "open");
        assert_eq!(a.world.anims[anm_idx].player.base.position, [10.0, 20.0, 30.0]);
        assert_eq!(a.world.world_command(&words("loadAnim bad swmpgas.kqs 0 1"), "t"), Some("1".into()));
        assert_eq!(a.world.world_command(&words("loadAnim bad bad.txt a b"), "t"), Some("1".into()));
    }

    #[test]
    fn load_anim_shape_reports_filename_on_cue_300_and_moving_character_triggers_trap() {
        use crate::trap::TrapSettings;
        let vortrap_cs = "if test $2 == On\n set V::on $3\n if test $3 == Connor\n  loadAnim csuck1 c_suck1.kqs 0 1 0 0 0 0 0\n  setDeleteWhenDone csuck1 1\n  getEndLoop csuck1 $1 1\n endif\nelse if test $2 == Cue\n if test $3 == 300\n  set V::ended $5\n endif\nendif\nendif\n";
        let mut a = Active::new(
            Vars::default(),
            vec![],
            vec![],
            ["Connor".to_string()],
            [("vortrap.cs".to_string(), vortrap_cs.as_bytes().to_vec())],
        );
        let trap_s = TrapSettings {
            name: "vortexTrap".into(),
            position: [0.0, 0.0, 0.0],
            min: [-500.0, -500.0, -500.0],
            max: [500.0, 500.0, 500.0],
            script: Some("vortrap.cs".into()),
            mask: 6,
            trap_type: 0,
            inner_percent: None,
            lookup_call: false,
            spirit_damage: None,
        };
        a.add_traps([Trap::new(trap_s)]);

        // 1. Connor enters vortexTrap -> spawns csuck1 (c_suck1.kqs) -> Cue 300 receives "c_suck1.kqs" and deletes csuck1.
        let balls = crate::collide::BallStack::from_box([-200.0, -200.0, 0.0], [200.0, 200.0, 1300.0]);
        let v = Visitor { name: "Connor", collision_type: CONNOR_TYPE, from: [0.0; 3], position: [0.0; 3], min: [-200.0, -200.0, 0.0], max: [200.0, 200.0, 1300.0], balls: &balls };
        let calls = a.connor_moved(&v);
        assert!(calls.iter().any(|c| c == "vortexTrap On Connor"), "{calls:?}");
        assert_eq!(a.scripts.vars.get("V::on"), Some("Connor"));
        let cidx = a.world.anims.iter().position(|o| o.player.name == "csuck1").expect("csuck1 spawned");
        assert_eq!(a.world.anims[cidx].player.current_name, "c_suck1.kqs");
        for _ in 0..25 {
            a.update();
        }
        assert_eq!(a.scripts.vars.get("V::ended"), Some("c_suck1.kqs"));
        assert!(a.world.anims[cidx].gone && a.world.is_deleted("csuck1"));

        // 2. Moving character (LucEnd, type 0x4042) sweeping into a mask-6 trap fires On LucEnd.
        let mut b = Active::new(
            Vars::default(),
            vec![],
            vec![],
            ["Connor".to_string()],
            [("vortrap.cs".to_string(), vortrap_cs.as_bytes().to_vec())],
        );
        b.add_traps([Trap::new(TrapSettings {
            name: "vortexTrap".into(),
            position: [0.0, 0.0, 0.0],
            min: [-500.0, -500.0, -500.0],
            max: [500.0, 500.0, 500.0],
            script: Some("vortrap.cs".into()),
            mask: 6,
            trap_type: 0,
            inner_percent: None,
            lookup_call: false,
            spirit_damage: None,
        })]);
        let mut ch = crate::character::Character::new(false, 0x20, 0.0, false, false, true, 0);
        ch.collision_type = 0x4042;
        ch.collision_mask = 0x281f;
        ch.bounds = Some(([-330.0, -380.0, 0.0], [430.0, 310.0, 1570.0]));
        ch.mover = Some(Box::new(crate::connor_mover::Mover::character([0.0, 1000.0, 0.0], true, [-330.0, -380.0, 0.0], [430.0, 310.0, 1570.0], (0x4042, 0x281f), (325.0, 325.0), -1)));
        ch.in_range = true;
        ch.state = crate::character::State::Wait;
        ch.walk.step = [0.0, -800.0, 0.0];
        let p = NamedAnimPlayer::new(
            "LucEnd",
            vec![crate::door::DoorMovement {
                name: "stop".into(),
                start: 0.0,
                speed: 1.0,
                repeat: true,
                cut_short: true,
                play_time: 1.0,
                frame_steps: vec![crate::door::identity(); 15],
                first_in_file: true,
                frame_parts: Vec::new(),
                cues: Vec::new(),
                transitions: Vec::new(),
            }],
            0,
            Placement::at([0.0, 1000.0, 0.0]),
        );
        b.world.known.insert("lucend".into());
        b.world.characters_solid.insert("lucend".into());
        b.world.anims.push(AnimObject { player: p, script: None, gone: false, character: Some(Box::new(ch)), translucency: None, boulder: None, lava_tile: None, push_tile: None });
        struct Flat;
        impl crate::connor_mover::GroundLookup for Flat {
            fn ground(&self, _x: f32, _y: f32) -> Option<(f32, [f32; 3])> {
                Some((0.0, [0.0, 0.0, 1.0]))
            }
        }
        b.world.characters_gravity(&Flat, &[], &[]);
        b.characters_after_gravity();
        assert_eq!(b.scripts.vars.get("V::on"), Some("LucEnd"));
    }

    #[test]
    fn camera_shake_parses_six_words_and_checks_usage() {
        let mut a = active("", &[]);
        let w = &mut a.world;
        let words = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
        assert_eq!(w.world_command(&words("KQCamera::shake 2 .02 2 .03 5"), "t"), Some("0".into()));
        assert!(matches!(
            w.requests.as_slice(),
            [Request::CamShake { seconds, x_max, x_period, z_max, z_period, .. }]
                if (*seconds - 2.0).abs() < 1e-6 && (*x_max - 0.02).abs() < 1e-6 && (*x_period - 2.0).abs() < 1e-6 && (*z_max - 0.03).abs() < 1e-6 && (*z_period - 5.0).abs() < 1e-6
        ));
        w.requests.clear();
        assert_eq!(w.world_command(&words("KQCamera::shake 2 .02"), "t"), Some("0".into()));
        assert!(w.requests.is_empty());
        assert!(w.log.iter().any(|l| l.contains("usage: KQCamera::shake")));
    }

    #[test]
    fn hazer_zone_ramps_haze_on_move_and_restores_on_exit_and_delete() {
        let mut a = active("", &[]);
        a.world.current_haze_distance = 9_000.0;
        a.add_hazers([crate::hazer::Hazer::new("litehaze", [96_069.0, 168_737.0, 13_890.0], 15_000.0, 3_000.0, 2.0, 4)]);
        assert!(a.world.place_of("litehaze").is_some());

        let balls = crate::collide::BallStack::from_box([-200.0, -200.0, 0.0], [200.0, 200.0, 1300.0]);
        let visit = |pos: [f32; 3]| Visitor {
            name: "Connor",
            collision_type: CONNOR_TYPE,
            from: pos,
            position: pos,
            min: [-200.0, -200.0, 0.0],
            max: [200.0, 200.0, 1300.0],
            balls: &balls,
        };

        // Enter inner zone -> 18,000 (not quiet).
        a.connor_moved(&visit([96_069.0, 168_737.0, 13_890.0]));
        assert!((a.world.current_haze_distance - 18_000.0).abs() < 1e-3);
        assert!(matches!(a.world.requests.pop(), Some(Request::SetHaze { haze, quiet: false, .. }) if (haze - 18_000.0).abs() < 1e-3));

        // Midpoint d = 9,000 -> 13,500 (quiet ramp update).
        a.connor_moved(&visit([96_069.0, 177_737.0, 13_890.0]));
        assert!((a.world.current_haze_distance - 13_500.0).abs() < 1e-3);
        assert!(matches!(a.world.requests.pop(), Some(Request::SetHaze { haze, quiet: true, .. }) if (haze - 13_500.0).abs() < 1e-3));

        // Exit cube -> restores 9,000 (not quiet).
        a.connor_placed(&visit([96_069.0, 190_000.0, 13_890.0]));
        assert!((a.world.current_haze_distance - 9_000.0).abs() < 1e-3);
        assert!(matches!(a.world.requests.pop(), Some(Request::SetHaze { haze, quiet: false, .. }) if (haze - 9_000.0).abs() < 1e-3));

        // Re-enter then deleteObject restores origHazeEdge = 9,000 (not quiet).
        a.connor_moved(&visit([96_069.0, 168_737.0, 13_890.0]));
        a.world.requests.clear();
        let words = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
        assert_eq!(a.world.world_command(&words("deleteObject litehaze"), "t"), Some("0".into()));
        assert!((a.world.current_haze_distance - 9_000.0).abs() < 1e-3);
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::SetHaze { haze, quiet: false, .. } if (*haze - 9_000.0).abs() < 1e-3)));
    }

    #[test]
    fn do_popup_not_starting_help_and_stop_help() {
        let mut a = active("", &[]);
        let words = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
        assert_eq!(a.world.world_command(&words("notStartingHelp 1"), "t"), Some("0".into()));
        assert_eq!(a.world.help.not_starting_help, 1);
        assert_eq!(a.world.world_command(&words("doPopup 133"), "t"), Some("0".into()));
        for _ in 0..40 {
            if a.world.now() >= 1.55 {
                break;
            }
            a.update();
        }
        assert!(a.world.now() >= 1.5);
        a.tick_help(false, true);
        assert!(!a.world.help_open());

        assert_eq!(a.world.world_command(&words("notStartingHelp 0"), "t"), Some("0".into()));
        assert_eq!(a.world.world_command(&words("doPopup 133"), "t"), Some("0".into()));
        let due = a.world.now() + 1.55;
        for _ in 0..40 {
            if a.world.now() >= due {
                break;
            }
            a.update();
        }
        a.tick_help(false, true);
        assert_eq!(a.world.help.open, Some(crate::help::HelpPopup::Normal { text_number: 133, show_checkbox: true }));

        assert_eq!(a.world.world_command(&words("stopHelp"), "t"), Some("0".into()));
        assert_eq!(a.world.help.tip_bits, crate::help::STOP_HELP_MASK);
    }

    #[test]
    fn cue_500_launches_object_projectile_falls_through_to_script_and_runs_die_script() {
        struct FlatFloor;
        impl crate::connor_mover::GroundLookup for FlatFloor {
            fn ground(&self, _x: f32, _y: f32) -> Option<(f32, [f32; 3])> {
                Some((0.0, [0.0, 0.0, 1.0]))
            }
        }
        let mut a = active("", &[]);
        let proj = kq8_data::characters::ProjectileKeys::from_section(
            &kq8_data::kq_text::parse(b"[Fire]\nclassType=KQProjectile\nshapeName=swmpfrbl.kqs\nvelocity=9000\nmaxDistance=3000\nweaponType=2\nmustReact=1\nscript=swmpfrbl.cs\n")[0],
        )
        .unwrap();
        a.world.projectiles.insert("prfire2.kq".into(), proj);
        a.world.sources.insert(
            "totem.cs".into(),
            b"if test $2 == Cue\n set T::Cue $3 $4\n if test $3 == 500\n  sendEvent 1 $1 KQCueEvent 500 0\n endif\nendif\n".to_vec(),
        );
        a.world.sources.insert(
            "swmpfrbl.cs".into(),
            b"if test $2 == Die\n KQObject::getLoc $1\n set B::Died $1 $3 $KQObject::loc\nendif\n".to_vec(),
        );
        let rot = kq8_data::objects::rotation([0.0, 0.0, std::f32::consts::FRAC_PI_2]);
        let placement = Placement { position: [1000.0, 2000.0, 500.0], rotation: rot };
        let mut c = Clickable::plain("totem.01", "KQObject", [-100.0; 3], [100.0; 3], placement, 0x1);
        c.script = Some("totem.cs".into());
        a.world.clickables.push(c);
        a.world.known.insert("totem.01".into());
        a.world.object_launchers.insert(
            "totem.01".into(),
            crate::fight::ObjectLauncher {
                name: "totem.01".into(),
                projectile_file: "PRfire2.kq".into(),
                base: placement,
                // shootOffset rotates with dirZ = +pi/2: local (0, -100, 1075) -> (+100, 0, 1075).
                shoot_offset: [0.0, -100.0, 1075.0],
                // relAimPoint stays unrotated in world axes (+X).
                rel_aim_point: [1000.0, 0.0, 0.0],
                damage: crate::fight::DEFAULT_OBJ_PROJ_DAMAGE,
            },
        );
        a.world.connor_stats = Some(crate::stats::ConnorStats { stats: Stats([100, 10, 5, 0, 0]), level: 5 });
        a.world.connor_at = Some([1900.0, 2000.0, 1000.0]);

        // Cue 500 0: launches projectile (default objProjDamage = 20, Fire, mustReact = true) THEN falls through to totem.cs Cue 500 0.
        a.test_command("sendEvent 0 totem.01 KQCueEvent 500 0", "test");
        a.update();
        assert_eq!(a.scripts.vars.get("T::Cue"), Some("500 0"), "Cue 500 must fall through to script (Q200 a)");
        assert_eq!(a.world.bolts.len(), 1);
        let b = &a.world.bolts[0];
        assert!((b.position[0] - 1100.0).abs() < 1e-2 && (b.position[1] - 2000.0).abs() < 1e-2 && (b.position[2] - 1575.0).abs() < 1e-2, "{:?}", b.position);
        assert!((b.direction[0] - 1.0).abs() < 1e-4 && b.direction[1].abs() < 1e-4 && b.direction[2].abs() < 1e-4, "{:?}", b.direction);
        assert_eq!((b.damage, b.kind, b.must_react), (20, crate::fight::HitKind::Fire, true));

        // Step bolt into Connor -> hits Connor with forced reaction and triggers swmpfrbl.cs Die Normal with bolt1 pos at contact.
        a.world.requests.clear();
        a.world.bolts_step(&FlatFloor, &[], &[]);
        a.world.bolts_step(&FlatFloor, &[], &[]);
        assert!(a.world.connor_stats.unwrap().stats.0[0] < 100);
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::ConnorHurt { roll_over: true, .. })), "mustReact=1 forces Connor flinch");
        a.drain_bolt_die_calls();
        let died = a.scripts.vars.get("B::Died").expect("swmpfrbl.cs Die Normal must run").to_string();
        assert!(died.starts_with("bolt1 Normal 1700 2000 1575 ") && died.split_whitespace().count() == 8, "{died}");

        // Explicit n2 in 1..=99_999 overrides objProjDamage; 1 s repeat from totem.cs uses default 20.
        a.test_command("sendEvent 0 totem.01 KQCueEvent 500 75", "test");
        a.update();
        assert_eq!(a.world.bolts[0].damage, 75);
        a.world.bolts.clear();
        a.world.connor_at = None;
        for _ in 0..14 {
            a.update();
        }
        assert_eq!(a.world.bolts.len(), 1, "totem.cs rescheduled KQCueEvent 500 after 1 s");
        assert_eq!(a.world.bolts[0].damage, 20);
        // Step past maxDistance (3000) -> Die Normal still runs with final bolt pos.
        a.scripts.vars.set("B::Died", String::new());
        for _ in 0..8 {
            a.world.bolts_step(&FlatFloor, &[], &[]);
        }
        a.drain_bolt_die_calls();
        assert!(a.scripts.vars.get("B::Died").is_some_and(|s| s.contains(" Normal ")), "{:?}", a.scripts.vars.get("B::Died"));
    }

    #[test]
    fn projectile_hit_on_building_plays_default_sword_with_cooldown_and_floor_stays_silent() {
        use kq8_data::building::{BspChild, BspNode};
        struct FlatFloor;
        impl crate::connor_mover::GroundLookup for FlatFloor {
            fn ground(&self, _x: f32, _y: f32) -> Option<(f32, [f32; 3])> {
                Some((0.0, [0.0, 0.0, 1.0]))
            }
        }
        let mut a = active("", &[]);
        let proj = kq8_data::characters::ProjectileKeys::from_section(
            &kq8_data::kq_text::parse(b"[Fire]\nclassType=KQProjectile\nvelocity=9000\nmaxDistance=21000\nweaponType=2\n")[0],
        )
        .unwrap();
        let origin = [65_536.0, 98_304.0, 16_000.0];
        let placement = Placement::at(origin);
        let collider = crate::collide::BuildingCollider::from_parts(
            "fiengate1",
            vec![
                BspNode { plane: 0, front: BspChild::Leaf(0), back: BspChild::Node(1) },
                BspNode { plane: 1, front: BspChild::Leaf(1), back: BspChild::Leaf(2) },
            ],
            vec![false, false, true],
            vec![([0.0, 1.0, 0.0], 0.0), ([0.0, -1.0, 0.0], -100.0)],
            ([-5000.0, -100.0, 0.0], [5000.0, 0.0, 3000.0]),
            placement,
        );
        a.add_buildings([ActiveBuilding {
            name: "fiengate1".into(),
            collision_type: 0x28,
            script: None,
            accepts_inventory: None,
            accept_all_items: false,
            too_far_away_action: 1,
            do_not_point_at: false,
            bounds: collider.bounds,
            placement,
        }]);

        // Hit #1 at clock = 0.0: plays default sword.aud as placed one-shot (5,000 / 25,000, group 0) at origin.
        a.world.launch_bolt("totem.01", "PRfire2.kq", &proj, [65_536.0, 98_500.0, 16_500.0], [65_536.0, 98_000.0, 16_500.0], 20, "test");
        a.world.bolts_step(&FlatFloor, &[collider.clone()], &[]);
        assert_eq!(a.world.sounds.len(), 1, "{:?}", a.world.sounds);
        assert_eq!(a.world.sounds[0].name, crate::fight::DEFAULT_OUCH);
        assert_eq!(a.world.sounds[0].group, crate::sound::GROUP_EFFECTS);
        assert!(!a.world.sounds[0].looping);
        assert_eq!(
            a.world.sounds[0].placed,
            Some(crate::sound::Placed { position: origin, min: crate::sound::ONE_SHOT_MIN, max: crate::sound::ONE_SHOT_MAX })
        );

        // Hit #2 within 1.0 s cooldown -> suppressed.
        a.world.sounds.clear();
        a.update();
        a.world.launch_bolt("totem.02", "PRfire2.kq", &proj, [65_536.0, 98_500.0, 16_500.0], [65_536.0, 98_000.0, 16_500.0], 20, "test");
        a.world.bolts_step(&FlatFloor, &[collider.clone()], &[]);
        assert!(a.world.sounds.is_empty(), "cooldown must suppress within 1.0 s: {:?}", a.world.sounds);

        // Advance past 1.0 s -> Hit #3 plays sword.aud again.
        for _ in 0..15 {
            a.update();
        }
        a.world.sounds.clear();
        a.world.launch_bolt("totem.03", "PRfire2.kq", &proj, [65_536.0, 98_500.0, 16_500.0], [65_536.0, 98_000.0, 16_500.0], 20, "test");
        a.world.bolts_step(&FlatFloor, &[collider], &[]);
        assert_eq!(a.world.sounds.len(), 1);
        assert_eq!(a.world.sounds[0].name, crate::fight::DEFAULT_OUCH);

        // Floor-grid hit for weaponType != 4 stays silent (Q201).
        a.world.sounds.clear();
        a.world.launch_bolt("totem.04", "PRfire2.kq", &proj, [1000.0, 1000.0, 100.0], [1000.0, 0.0, -500.0], 20, "test");
        a.world.bolts_step(&FlatFloor, &[], &[]);
        assert!(a.world.sounds.is_empty(), "floor hit on Fire bolt must stay silent: {:?}", a.world.sounds);
    }

    #[test]
    fn projectile_hit_on_object_plays_ouch_sound_and_skips_scripted_immune() {
        struct FlatFloor;
        impl crate::connor_mover::GroundLookup for FlatFloor {
            fn ground(&self, _x: f32, _y: f32) -> Option<(f32, [f32; 3])> {
                Some((0.0, [0.0, 0.0, 1.0]))
            }
        }
        let mut a = active("", &[]);
        let proj = kq8_data::characters::ProjectileKeys::from_section(
            &kq8_data::kq_text::parse(b"[Arrow]\nclassType=KQProjectile\nvelocity=9000\nmaxDistance=10000\n")[0],
        )
        .unwrap();

        let tree_pos = [2000.0, 1000.0, 0.0];
        let tree_col = crate::collide::BoxCollider {
            name: "milltree".into(),
            min: [-200.0, -200.0, 0.0],
            max: [200.0, 200.0, 1500.0],
            placement: Placement::at(tree_pos),
            kind: crate::collide::ColliderKind { collision_type: 0x1, ..Default::default() },
        };
        a.world.clickables.push(Clickable::plain("milltree", "KQObject", tree_col.min, tree_col.max, tree_col.placement, 0x1));
        a.world.object_ouch_sounds.insert("milltree".into(), "woodchop.aud".into());

        let statue_pos = [4000.0, 1000.0, 0.0];
        let statue_col = crate::collide::BoxCollider {
            name: "statue".into(),
            min: [-200.0, -200.0, 0.0],
            max: [200.0, 200.0, 1500.0],
            placement: Placement::at(statue_pos),
            kind: crate::collide::ColliderKind { collision_type: crate::fight::IMMUNE_TO_PROJECTILES | 0x1, ..Default::default() },
        };
        let mut statue_click = Clickable::plain("statue", "KQObject", statue_col.min, statue_col.max, statue_col.placement, 0x4001);
        statue_click.script = Some("statue.cs".into());
        a.world.clickables.push(statue_click);

        a.world.launch_bolt("shooter", "Prarrow.kq", &proj, [2000.0, 1400.0, 500.0], [2000.0, 800.0, 500.0], 10, "test");
        a.world.bolts_step(&FlatFloor, &[], std::slice::from_ref(&tree_col));
        assert_eq!(a.world.sounds.len(), 1);
        assert_eq!(a.world.sounds[0].name, "woodchop.aud");
        assert_eq!(a.world.sounds[0].placed.unwrap().position, tree_pos);

        a.world.sounds.clear();
        a.world.launch_bolt("shooter", "Prarrow.kq", &proj, [4000.0, 1400.0, 500.0], [4000.0, 800.0, 500.0], 10, "test");
        a.world.bolts_step(&FlatFloor, &[], &[statue_col]);
        assert!(a.world.sounds.is_empty(), "scripted 0x4000 ProjImmune object must skip ouchSound: {:?}", a.world.sounds);
        assert_eq!(a.world.immune_calls, vec!["statue".to_string()]);
    }

    #[test]
    fn thrown_rock_plays_own_ouch_sound_on_landing_and_skips_target_ouch() {
        struct FlatFloor;
        impl crate::connor_mover::GroundLookup for FlatFloor {
            fn ground(&self, _x: f32, _y: f32) -> Option<(f32, [f32; 3])> {
                Some((0.0, [0.0, 0.0, 1.0]))
            }
        }
        let mut a = active("", &[]);
        let rock_keys = kq8_data::characters::ProjectileKeys::from_section(
            &kq8_data::kq_text::parse(b"[Rock]\nclassType=KQProjectile\nvelocity=9000\nupVelocity=9000\nmaxDistance=2500\nparabola=1\npeakHeightOffset=500\nouchSound=rock.aud\n")[0],
        )
        .unwrap();
        let tile_pos = [0.0, 1500.0, 0.0];
        let tile_col = crate::collide::BoxCollider {
            name: "tile00".into(),
            min: [-400.0, -400.0, -50.0],
            max: [400.0, 400.0, 1400.0],
            placement: Placement::at(tile_pos),
            kind: crate::collide::ColliderKind { collision_type: 0x1, ..Default::default() },
        };
        a.world.clickables.push(Clickable::plain("tile00", "KQObject", tile_col.min, tile_col.max, tile_col.placement, 0x1));
        a.world.object_ouch_sounds.insert("tile00".into(), "tileouch.aud".into());

        a.world.launch_rock("Prrock.kq", &rock_keys, [0.0, 0.0, 0.0], std::f32::consts::PI, [0.0, 1500.0, 1400.0]);
        for _ in 0..10 {
            if a.world.bolts.is_empty() {
                break;
            }
            a.world.bolts_step(&FlatFloor, &[], std::slice::from_ref(&tile_col));
        }
        assert!(a.world.bolts.is_empty());
        assert_eq!(a.world.sounds.len(), 1, "{:?}", a.world.sounds);
        assert_eq!(a.world.sounds[0].name, "rock.aud");
        assert_eq!(a.world.sounds[0].group, crate::sound::GROUP_EFFECTS);
    }

    #[test]
    fn cls_and_con_click_item_follow_script_commands_rules_12c_and_12d() {
        let mut a = active("", &[]);
        let itl = b"[InventoryItemTypeList]\nnumItems=1\nitem0=\tKQInventoryItemType\tINVITEM_BronzePlate\t1\t0\t0\t0\t2\t0\t0\tArmor\tIDBMP_X\t1 0 0 1\tNoModeChange\t0\t1\tnone\tnone\tnone\tx.kqs\tnone\t1\t256\n";
        a.world.items = crate::item::Items::new(kq8_data::items::ItemTypes::parse(itl).0, []);
        a.world.sources.insert(
            "caller.cs".into(),
            b"cls\nset clsRet $Console::Return\nconClickItem\nset badArgsRet $Console::Return\nconClickItem missing\nset missingRet $Console::Return\nconClickItem NoName0\nset okRet $Console::Return\n"
                .to_vec(),
        );
        a.world.sources.insert(
            "armpit.cs".into(),
            b"set pickedArgs $1 $2 $3 $4\nset nestedCmdRan 1\n"
                .to_vec(),
        );
        let armor = a
            .world
            .items
            .make("INVITEM_BronzePlate", 1, Place::World { position: [50_000.0, 50_000.0, 0.0], angles: [0.0; 3] })
            .unwrap()
            .name
            .clone();
        assert_eq!(armor, "NoName0");
        a.world.known.insert(armor.to_ascii_lowercase());
        a.world.items.objects.last_mut().unwrap().script = Some("armpit.cs".into());
        a.world.connor_hands_off = true;
        a.world.connor_at = Some([0.0, 0.0, 0.0]);

        // Run through a script so we observe `$Console::Return` and synchronous nested execution.
        assert!(a.scripts.call("caller.cs", &[], &mut a.world));
        assert_eq!(a.scripts.vars.get("clsRet"), Some("0"));
        assert_eq!(a.scripts.vars.get("badArgsRet"), Some("0"));
        assert_eq!(a.scripts.vars.get("missingRet"), Some("0"));
        assert_eq!(a.scripts.vars.get("okRet"), Some("1"));
        assert_eq!(a.scripts.vars.get("pickedArgs"), Some("NoName0 ConnorAction do do"));
        assert_eq!(a.world.items.count(CONNOR, "INVITEM_BronzePlate"), 1);
        assert!(a.world.requests.is_empty(), "conClickItem must not turn Connor or queue requests: {:?}", a.world.requests);
        assert_eq!(a.test_command("cls", "t").as_deref(), Some("0"));
    }

    #[test]
    fn use_alternate_lightmap_switches_interior_ignores_non_interior_and_returns_0() {
        let mut a = active("", &[]);
        a.add_buildings([ActiveBuilding {
            name: "gnome13".into(),
            collision_type: 0,
            script: None,
            accepts_inventory: None,
            accept_all_items: false,
            too_far_away_action: 1,
            do_not_point_at: false,
            bounds: ([0.0; 3], [0.0; 3]),
            placement: Placement::at([0.0; 3]),
        }]);
        a.world.known.insert("anvil".into());

        assert_eq!(a.test_command("useAlternateLightmap gnome13", "t").as_deref(), Some("0"));
        assert!(a.world.requests.is_empty());

        assert_eq!(a.test_command("useAlternateLightmap missing 1", "t").as_deref(), Some("0"));
        assert!(a.take_log().iter().any(|n| n.contains("useAlternateLightmap: Could not find object missing")));

        assert_eq!(a.test_command("useAlternateLightmap anvil 1", "t").as_deref(), Some("0"));
        assert!(a.world.requests.is_empty());

        assert_eq!(a.test_command("useAlternateLightmap gnome13 1", "t").as_deref(), Some("0"));
        assert_eq!(a.world.alt_lightmaps.get("gnome13"), Some(&true));
        assert!(matches!(
            a.world.requests.as_slice(),
            [Request::UseAlternateLightmap { name, alt: true, .. }] if name == "gnome13"
        ));
        a.world.requests.clear();

        assert_eq!(a.test_command("useAlternateLightmap GNOME13 0", "t").as_deref(), Some("0"));
        assert_eq!(a.world.alt_lightmaps.get("gnome13"), Some(&false));
        assert!(matches!(
            a.world.requests.as_slice(),
            [Request::UseAlternateLightmap { name, alt: false, .. }] if name == "gnome13"
        ));
    }

    fn boulder_anim(name: &str, pos: [f32; 3], script: Option<&str>) -> AnimObject {
        let movement = crate::door::DoorMovement {
            name: "pushston".into(),
            start: 0.0,
            speed: 1.0,
            repeat: true,
            cut_short: true,
            play_time: 1.0,
            frame_steps: Vec::new(),
            first_in_file: true,
            frame_parts: Vec::new(),
            cues: Vec::new(),
            transitions: Vec::new(),
        };
        let mut player = NamedAnimPlayer::new(name, vec![movement], 0, Placement::at(pos));
        player.playing = true;
        AnimObject {
            player,
            script: script.map(str::to_string),
            gone: false,
            character: None,
            translucency: None,
            boulder: Some(BoulderState { prev_pos: [0.0; 3], forced_active: false, frozen: false }),
            lava_tile: None,
            push_tile: None,
        }
    }

    #[test]
    fn kq_boulder_startup_freezes_on_cue_50_and_delegates_other_cues() {
        let mut a = active("", &[]);
        a.world.sources.insert("b.cs".into(), b"set cueArgs $1 $2 $3\n".to_vec());
        a.add_anims([boulder_anim("boulder", [1000.0, 2000.0, 500.0], Some("b.cs"))]);
        a.world.frozen.insert("boulder".into());

        a.start();
        assert_eq!(
            a.world.anims[0].boulder,
            Some(BoulderState { prev_pos: [1000.0, 2000.0, 500.0], forced_active: true, frozen: false })
        );
        assert!(a.world.anims[0].player.phase > 0.0);
        assert!(!a.world.frozen.contains("boulder"));
        assert!(matches!(
            a.world.requests.as_slice(),
            [Request::MakeActive { name, on: true, .. }] if name == "boulder"
        ));
        a.world.requests.clear();

        for _ in 0..8 {
            a.update();
        }
        assert!(!a.world.frozen.contains("boulder"));
        assert!(a.world.anims[0].boulder.unwrap().forced_active);

        // On update 9 (now = 8/15 s > 0.5 s), Cue 50 arrives, clears forced_active, and freezes without calling b.cs.
        a.update();
        assert!(a.world.frozen.contains("boulder"));
        assert!(!a.world.anims[0].boulder.unwrap().forced_active);
        assert!(matches!(
            a.world.requests.as_slice(),
            [Request::MakeActive { name, on: false, .. }] if name == "boulder"
        ));
        assert_eq!(a.scripts.vars.get("cueArgs"), None);

        // Non-50 cues still delegate to KQObject's cue handler.
        assert_eq!(a.test_command("sendEvent 0 boulder KQCueEvent 99", "t").as_deref(), Some("0"));
        a.update();
        assert_eq!(a.scripts.vars.get("cueArgs"), Some("boulder Cue 99"));
        assert!(a.world.anims[0].boulder.unwrap().frozen);
    }

    #[test]
    fn kq_boulder_pushed_rolls_when_connor_pushes_and_rotates_on_move_event() {
        let mut a = active("", &[]);
        a.add_anims([boulder_anim("boulder", [1000.0, 2000.0, 500.0], None)]);
        a.start();
        for _ in 0..9 {
            a.update();
        }
        assert!(a.world.frozen.contains("boulder"));
        assert!(a.world.anims[0].boulder.unwrap().frozen);
        let phase0 = a.world.anims[0].player.phase;

        // Ignored for rolling/rotation when Connor is not in Push state.
        // Also verify boulder stays frozen even if external draw-distance state clears world.frozen.
        a.world.frozen.clear();
        a.boulder_pushed("boulder", [1000.0, 2050.0, 500.0], [1000.0, 1900.0, 500.0], false);
        a.update();
        assert_eq!(a.world.anims[0].player.base.position, [1000.0, 2050.0, 500.0]);
        assert_eq!(a.world.anims[0].player.phase, phase0);

        // Ignored when position differs from prev_pos by < 1e-6.
        a.boulder_pushed("boulder", [1000.0, 2000.0, 500.0], [1000.0, 1900.0, 500.0], true);
        assert_eq!(a.world.anims[0].player.phase, phase0);

        // Pushed north (+Y) from (1000, 1900) while in Push: advances 1 update, re-freezes, queues turn +0.1 s later.
        a.boulder_pushed("boulder", [1000.0, 2050.0, 500.0], [1000.0, 1900.0, 500.0], true);
        let phase1 = a.world.anims[0].player.phase;
        assert!(phase1 > phase0);
        assert!(a.world.frozen.contains("boulder"));
        assert!(a.world.anims[0].boulder.unwrap().frozen);
        assert_eq!(a.world.anims[0].boulder.unwrap().prev_pos, [1000.0, 2050.0, 500.0]);

        // After 3 updates (now reaches +2/15 s > 0.1 s), KQMoveEvent turns boulder without advancing phase again.
        for _ in 0..3 {
            a.update();
        }
        assert_eq!(a.world.anims[0].player.phase, phase1);
        assert_eq!(a.world.anims[0].player.base.position, [1000.0, 2050.0, 500.0]);
        let yaw = crate::connor_auto::heading_towards([1000.0, 1900.0, 500.0], [1000.0, 2000.0]);
        let expected_rot = kq8_data::objects::rotation([0.0, 0.0, yaw + std::f32::consts::PI]);
        for i in 0..3 {
            for j in 0..3 {
                assert!((a.world.anims[0].player.base.rotation[i][j] - expected_rot[i][j]).abs() < 1e-4);
            }
        }

        // Scripted move updates prev_pos so next push checks from new spot.
        assert_eq!(a.test_command("move boulder 0 5000 6000 700", "t").as_deref(), Some("0"));
        assert_eq!(a.world.anims[0].boulder.unwrap().prev_pos, [5000.0, 6000.0, 700.0]);
    }

    #[test]
    fn pushed_object_triggers_mask_1_trap() {
        use crate::trap::TrapSettings;
        let script = b"if test $2 == On\n checkDistance $1 boulder 3500\n if test $Console::Return == 1\n  set Gnome::Boulder::Hit $3\n endif\nendif\n".to_vec();
        let mut a = Active::new(Vars::default(), vec![], vec![], ["Connor".to_string()], [("bouldtrp.cs".into(), script)]);
        a.add_anims([boulder_anim("boulder", [100_000.0, 91_250.0, 20_540.0], None)]);
        a.add_traps([Trap::new(TrapSettings {
            name: "Bouldtrp".into(),
            position: [100_000.0, 91_250.0, 20_700.0],
            min: [-750.0, -750.0, 750.0],
            max: [750.0, 750.0, 750.0],
            script: Some("bouldtrp.cs".into()),
            mask: 1,
            trap_type: 0,
            inner_percent: None,
            lookup_call: false,
            spirit_damage: None,
        })]);
        a.start();

        let (min, max) = ([-850.0, -850.0, -20.0], [850.0, 850.0, 1750.0]);
        let balls = crate::collide::BallStack::from_box(min, max);
        let connor_v = Visitor { name: "Connor", collision_type: CONNOR_TYPE, from: [100_000.0, 91_250.0, 20_700.0], position: [100_000.0, 91_250.0, 20_700.0], min: [-200.0, -200.0, 0.0], max: [200.0, 200.0, 1300.0], balls: &balls };
        assert!(a.connor_moved(&connor_v).is_empty(), "mask 1 must ignore Connor");

        let boulder_v = Visitor {
            name: "boulder",
            collision_type: 257,
            from: [101_000.0, 91_250.0, 20_540.0],
            position: [100_000.0, 91_250.0, 20_540.0],
            min,
            max,
            balls: &balls,
        };
        assert_eq!(a.object_moved(&boulder_v), vec!["Bouldtrp On boulder".to_string()]);
        assert_eq!(a.scripts.vars.get("Gnome::Boulder::Hit"), Some("boulder"));
    }

    #[test]
    fn move_boulder_emits_request_for_collider() {
        let mut a = active("", &[]);
        a.add_anims([boulder_anim("boulder", [103_894.0, 90_758.0, 20_540.0], None)]);
        a.start();
        a.world.requests.clear();

        // Rotation-only move does not emit Request::Move.
        assert_eq!(a.test_command("move boulder 1 0 0 0 0 0 1.5", "t").as_deref(), Some("0"));
        assert!(a.world.requests.is_empty(), "{:?}", a.world.requests);

        assert_eq!(a.test_command("move boulder 0 101950 91915 17470", "t").as_deref(), Some("0"));
        assert_eq!(a.world.anims[0].player.base.position, [101_950.0, 91_915.0, 17_470.0]);
        assert_eq!(a.world.anims[0].boulder.unwrap().prev_pos, [101_950.0, 91_915.0, 17_470.0]);
        assert!(matches!(
            a.world.requests.as_slice(),
            [Request::Move { who, flags: 0, position, .. }] if who == "boulder" && *position == [101_950.0, 91_915.0, 17_470.0]
        ), "{:?}", a.world.requests);
    }

    #[test]
    fn collision_type_updates_character_for_swing_pick() {
        let mut a = active("", &[]);
        let mut c = crate::character::Character::new(false, 0x20, 0.0, false, false, true, 1);
        c.collision_type = 0x4002;
        c.bounds = Some(([-835.0, -835.0, 0.0], [835.0, 835.0, 1670.0]));
        let player = crate::named_anim::tests::still_then_open("Dragon");
        a.add_anims([AnimObject { player, script: None, gone: false, character: Some(Box::new(c)), translucency: None, boulder: None, lava_tile: None, push_tile: None }]);
        a.start();
        a.world.anims[0].player.base.position = [100_117.0, 138_250.0, 14_915.0];

        let origin = [100_117.0, 136_000.0, 15_500.0];
        let dir = [0.0, 1.0, 0.0];
        assert!(a.world.mask_pick(origin, dir, crate::weapons::SWING_PICK, &[], &[]).is_none());

        assert_eq!(a.test_command("KQObject::collisionType Dragon -64", "t").as_deref(), Some("0"));
        assert_eq!(a.world.anims[0].character.as_ref().unwrap().collision_type, 0x4002);
        assert!(a.world.mask_pick(origin, dir, crate::weapons::SWING_PICK, &[], &[]).is_none());

        assert_eq!(a.test_command("KQObject::collisionType Dragon +64", "t").as_deref(), Some("0"));
        assert_eq!(a.world.anims[0].character.as_ref().unwrap().collision_type, 0x4042);
        let hit = a.world.mask_pick(origin, dir, crate::weapons::SWING_PICK, &[], &[]);
        assert_eq!(hit.as_ref().map(|h| (h.name.as_str(), h.collision_type, h.character)), Some(("Dragon", 0x4042, Some(0))));
    }

    #[test]
    fn check_inventory_accepts_numeric_id_for_connor_and_world() {
        let mut a = active("", &[]);
        a.world.items = crate::item::tests::items();
        let carried = a.world.items.make("INVITEM_Crystal", 1, Place::Carried("Connor".into())).unwrap().name.clone();
        let in_world = a
            .world
            .items
            .make("INVITEM_SilverCoins", 5, Place::World { position: [100.0, 200.0, 300.0], angles: [0.0; 3] })
            .unwrap()
            .name
            .clone();
        a.world.sources.insert(
            "t.cs".into(),
            b"KQMonster::checkInventory Connor 3020 VarA\nset RetA $Console::Return\nKQMonster::checkInventory world 4030 VarB\nset RetB $Console::Return\nKQMonster::checkInventory Connor 0 VarC\nset RetC $Console::Return\n".to_vec(),
        );
        assert!(a.scripts.call("t.cs", &[], &mut a.world));
        assert_eq!(a.scripts.vars.get("RetA"), Some("1"));
        assert_eq!(a.scripts.vars.get("VarA"), Some(carried.as_str()));
        assert_eq!(a.scripts.vars.get("RetB"), Some("1"));
        assert_eq!(a.scripts.vars.get("VarB"), Some(in_world.as_str()));
        assert_eq!(a.scripts.vars.get("RetC"), Some("0"));
        assert_eq!(a.scripts.vars.get("VarC"), None);
    }

    #[test]
    fn get_loc_and_check_distance_resolve_world_items() {
        let mut a = active("", &[]);
        a.world.items = crate::item::tests::items();
        let in_world = a
            .world
            .items
            .make("INVITEM_Crystal", 1, Place::World { position: [1000.0, 2000.0, 300.0], angles: [0.0, 0.0, 1.5] })
            .unwrap()
            .name
            .clone();
        let carried = a.world.items.make("INVITEM_SilverCoins", 5, Place::Carried("Connor".into())).unwrap().name.clone();
        let script = format!(
            "getLoc {in_world}\nset RLoc $Console::Return\ncheckDistance {in_world} 1100 2000 300 150\nset InRange $Console::Return\ncheckDistance {in_world} 1200 2000 300 150\nset OutRange $Console::Return\ngetLoc {carried}\nset RCarried $Console::Return\n"
        );
        a.world.sources.insert("t.cs".into(), script.into_bytes());
        assert!(a.scripts.call("t.cs", &[], &mut a.world));

        assert_eq!(a.scripts.vars.get("RLoc"), Some("0"));
        assert_eq!(a.scripts.vars.get("KQObject::locOnly"), Some("1000 2000 300"));
        assert!(a.scripts.vars.get("KQObject::loc").is_some_and(|l| l.starts_with("1000 2000 300 ")));
        assert_eq!(a.scripts.vars.get("InRange"), Some("1"));
        assert_eq!(a.scripts.vars.get("OutRange"), Some("0"));
        assert_eq!(a.scripts.vars.get("RCarried"), Some("1"));
    }

    fn shop_drop_types() -> kq8_data::items::ItemTypes {
        let row = |n: usize, name: &str, id: i64, s1: i64, s3: i64, cat: &str| {
            format!(
                "item{n}=\tKQInventoryItemType\t{name}\t{id}\t0\t{s1}\t0\t{s3}\t0\t0\t{cat}\tIDBMP_X\t1 0 0 1\tNoModeChange\t0\t1\tnone\tnone\tnone\tx.kqs\tnone\t1\t256\n"
            )
        };
        let text = format!(
            "[InventoryItemTypeList]\nnumItems=4\n{}{}{}{}",
            row(0, "INVITEM_BronzePlate", 2070, 0, 8, "Armor"),
            row(1, "INVITEM_NoArmor", 2120, 0, 0, "Armor"),
            row(2, "INVITEM_WarHammer", 1080, 50, 0, "ShortWeapon"),
            row(3, "INVITEM_Fists", 1280, 0, 0, "ShortWeapon"),
        );
        kq8_data::items::ItemTypes::parse(text.as_bytes()).0
    }

    #[test]
    fn drop_item_moves_equipped_armor_with_rotation_unapplies_and_restores_placeholder() {
        let mut a = active("", &[]);
        a.world.items = crate::item::Items::new(shop_drop_types(), []);
        a.set_connor_stats(crate::stats::ConnorStats { stats: crate::stats::Stats([20, 10, 0, 5, 0]), level: 1 });
        let no_armor = a.world.items.add_named("NoArmor", "INVITEM_NoArmor", 1, -1, Place::Carried("Connor".into())).unwrap().name.clone();
        let bronze = a
            .world
            .items
            .make("INVITEM_BronzePlate", 1, Place::World { position: [10.0, 20.0, 30.0], angles: [-1.1, 0.0, 2.4] })
            .unwrap()
            .name
            .clone();
        a.world.known.insert(no_armor.to_ascii_lowercase());
        a.world.known.insert(bronze.to_ascii_lowercase());
        assert_eq!(a.test_command(&format!("conClickItem {bronze}"), "t").as_deref(), Some("1"));
        assert_eq!(a.world.items.get(&no_armor).map(|o| o.place.clone()), Some(Place::Gone));
        assert_eq!(a.world.connor_stats.unwrap().stats.0[3], 13);

        let script = "KQMonster::dropItem Connor INVITEM_BronzePlate 147535 43484 12595 -1.1 0 2.4\nset Ret $Console::Return\nset Dropped $NewInvItem\n";
        a.world.sources.insert("drop.cs".into(), script.as_bytes().to_vec());
        assert!(a.scripts.call("drop.cs", &[], &mut a.world));
        assert_eq!(a.scripts.vars.get("Ret"), Some("0"));
        assert_eq!(a.scripts.vars.get("Dropped"), Some(bronze.as_str()));
        let dropped_obj = a.world.items.get(&bronze).unwrap();
        assert_eq!(dropped_obj.place, Place::World { position: [147535.0, 43484.0, 12595.0], angles: [-1.1, 0.0, 2.4] });
        assert_eq!(dropped_obj.third, -1);
        assert_eq!(a.world.connor_stats.unwrap().stats.0[3], 5);
        assert_eq!(a.world.items.count("Connor", "INVITEM_BronzePlate"), 0);
        assert_eq!(a.world.items.count("Connor", "INVITEM_NoArmor"), 1);
    }

    #[test]
    fn drop_item_keeps_script_on_short_weapon_and_restores_fists() {
        let mut a = active("", &[]);
        a.world.items = crate::item::Items::new(shop_drop_types(), []);
        a.set_connor_stats(crate::stats::ConnorStats { stats: crate::stats::Stats([20, 10, 0, 5, 0]), level: 1 });
        let fists = a.world.items.make("INVITEM_Fists", 1, Place::Carried("Connor".into())).unwrap().name.clone();
        let hammer = a
            .world
            .items
            .make("INVITEM_WarHammer", 1, Place::World { position: [60563.0, 61355.0, 18115.0], angles: [0.0; 3] })
            .unwrap()
            .name
            .clone();
        a.world.items.objects.iter_mut().find(|o| o.name == hammer).unwrap().script = Some("WarHammr.cs".into());
        a.world.known.insert(fists.to_ascii_lowercase());
        a.world.known.insert(hammer.to_ascii_lowercase());
        a.world.weapon_mode = crate::weapons::WeaponMode::Hand;
        a.world.weapon_ready = Some("INVITEM_Fists".into());
        assert_eq!(a.test_command(&format!("conClickItem {hammer}"), "t").as_deref(), Some("1"));
        assert_eq!(a.world.connor_stats.unwrap().stats.0[1], 60);
        assert_eq!(a.world.weapon_ready.as_deref(), Some("INVITEM_WarHammer"));

        let script = "KQMonster::dropItem Connor INVITEM_WarHammer 60563 61355 18115 0 0 0\nset Dropped $NewInvItem\n";
        a.world.sources.insert("dropw.cs".into(), script.as_bytes().to_vec());
        assert!(a.scripts.call("dropw.cs", &[], &mut a.world));
        assert_eq!(a.scripts.vars.get("Dropped"), Some(hammer.as_str()));
        let obj = a.world.items.get(&hammer).unwrap();
        assert_eq!(obj.script.as_deref(), Some("WarHammr.cs"));
        assert_eq!(obj.place, Place::World { position: [60563.0, 61355.0, 18115.0], angles: [0.0; 3] });
        assert_eq!(a.world.connor_stats.unwrap().stats.0[1], 10);
        assert_eq!((a.world.weapon_mode, a.world.weapon_ready.clone()), (crate::weapons::WeaponMode::None, None));
        assert_eq!(a.world.items.count("Connor", "INVITEM_Fists"), 1);
    }

    #[test]
    fn prior_gone_kept_states_and_came_in_survive_resave() {
        let mut a = active("", &[]);
        let m = |name: &str| crate::named_anim::tests::movement(name, 0.0, 1.0, false, false, vec![]);
        let p = NamedAnimPlayer::new("obj", vec![m("open"), m("closed")], 0, Placement::at([0.0; 3]));
        let mut obj = ActiveObject {
            player: p,
            script: None,
            bounds: None,
            collision_type: 0x20,
            collision_mask: 0,
            accepts_inventory: None,
            accept_all_items: false,
            too_far_away_action: 0,
            do_not_point_at: false,
            hidden: false,
            gone: false,
            delete_when_done: false,
        };
        obj.player.phase = 1.0;
        a.add_objects([obj]);
        a.world.prior_gone.insert("goblin22".into());
        a.world.prior_kept_states.insert("obj".into());
        a.world.seed_came_in([("waterfa2.kq".into(), "Waterfall2".into())]);

        assert!(a.world.is_deleted("goblin22"));
        assert!(a.world.gone_names().contains(&"goblin22".to_string()));
        assert_eq!(a.world.kept_states().iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), vec!["obj"]);
        assert_eq!(a.world.came_in_files(), vec!["waterfa2.kq".to_string()]);

        // If a loaded object is later deleted, came_in_files omits it while gone_names keeps both.
        a.world.prior_gone.insert("waterfall2".into());
        assert!(a.world.came_in_files().is_empty());
    }

    #[test]
    fn load_kq_copy_saves_spec_and_plain_hidden_persists_in_kept_states() {
        let mut a = active("", &[]);
        let tpl_player = crate::named_anim::tests::still_then_open("altrfire");
        a.world.set_templates([(
            "altrfire.kq".to_string(),
            Template {
                name: "altrfire".into(),
                script: None,
                placement: Placement::at([0.0; 3]),
                kind: TemplateKind::Anim(Box::new(tpl_player)),
                dithered: 0,
                class: "KQAnimObject".into(),
            },
        )]);
        assert_eq!(a.test_command("loadKQ altrfire.kq altrfr.0 97300 95800 5950 0 0 1.57", "t").as_deref(), Some("0"));
        let came = a.world.came_in_files();
        assert_eq!(came.len(), 1);
        assert!(came[0].starts_with("altrfire.kq altrfr.0 97300 95800 5950 "), "{came:?}");
        assert_eq!(a.test_command("deleteObject altrfr.0", "t").as_deref(), Some("0"));
        assert!(a.world.came_in_files().is_empty());

        let lightng = crate::named_anim::tests::still_then_open("lightng");
        a.add_anims([AnimObject {
            player: lightng,
            script: None,
            gone: false,
            character: None,
            translucency: None,
            boulder: None,
            lava_tile: None,
            push_tile: None,
        }]);
        assert_eq!(a.test_command("KQObject::setHidden lightng 1", "t").as_deref(), Some("0"));
        let states = a.world.kept_states();
        let st = states.iter().find(|s| s.name == "lightng").expect("lightng in kept_states");
        assert_eq!(st.hidden, Some(true));
    }

    #[test]
    fn moved_or_unhidden_characters_persist_in_kept_states() {
        let mut a = active("", &[]);
        let mk_char = |name: &str, pos: [f32; 3]| AnimObject {
            player: NamedAnimPlayer::new(
                name,
                vec![crate::named_anim::tests::movement("stop", 0.0, 1.0, true, true, vec![])],
                0,
                Placement::at(pos),
            ),
            script: None,
            gone: false,
            character: Some(Box::new(crate::character::Character::new(false, 0x20, 0.0, false, false, false, 1))),
            translucency: None,
            boulder: None,
            lava_tile: None,
            push_tile: None,
        };
        a.add_anims([
            mk_char("IdleChar", [0.0, 0.0, 0.0]),
            mk_char("Lucfight1", [100_000.0, 95_000.0, 9_400.0]),
            mk_char("LucEnd", [100_000.0, 97_000.0, 9_400.0]),
        ]);

        // Untouched characters are omitted from kept_states.
        assert!(a.world.kept_states().is_empty());

        assert_eq!(a.test_command("move Lucfight1 0 100032 101700 4660 0 0 0", "t").as_deref(), Some("0"));
        assert_eq!(a.test_command("KQObject::setHidden LucEnd 0", "t").as_deref(), Some("0"));

        let states = a.world.kept_states();
        assert!(states.iter().all(|s| s.name != "IdleChar"));
        let lf = states.iter().find(|s| s.name == "Lucfight1").expect("Lucfight1 in kept_states");
        assert_eq!(lf.placement.position, [100_032.0, 101_700.0, 4_660.0]);
        let le = states.iter().find(|s| s.name == "LucEnd").expect("LucEnd in kept_states");
        assert_eq!(le.hidden, Some(false));
    }

    #[test]
    fn dying_character_survives_save_and_runs_die_script_after_restore() {
        use crate::fight::{Fight, HitKind};
        use kq8_data::characters::FightSettings;
        let die_script = "if test $2 == Die\n deleteObject wall\nendif\n";
        let make_world = || {
            let mut a = Active::new(
                Vars::default(),
                vec![],
                vec![],
                ["Connor".to_string(), "wall".to_string()],
                [("lucfight.cs".to_string(), die_script.as_bytes().to_vec())],
            );
            let mut ch = crate::character::Character::new(false, 0x20, 0.0, false, false, false, 1);
            ch.fight = Some(Fight::new(FightSettings {
                type_name: "lucfight".into(),
                stats: [100, 10, 0, 0, 0],
                attack_delay: 1.0,
                ranged_weapon: None,
                projectile: None,
                fire: false,
                drops: Vec::new(),
                attack_more: None,
                dead_dts: None,
                ided_kqs: None,
                projd_kqs: None,
                ouch_sound: Some("lu_ouch.aud".into()),
                normal_react_percent: None,
                special_react_anim: None,
                special_react_percent: None,
                likely_to_flee: None,
                must_flee: false,
                shoot_offsets: Vec::new(),
                from: "test".into(),
            }));
            let player = NamedAnimPlayer::new(
                "Lucfight1",
                vec![
                    crate::named_anim::tests::movement("stop", 0.0, 1.0, true, true, vec![]),
                    crate::named_anim::tests::movement("die", 0.0, 1.0, false, false, vec![]),
                ],
                0,
                Placement::at([100_032.0, 101_700.0, 4_660.0]),
            );
            a.world.characters_in_range.insert("lucfight1".into());
            a.add_anims([AnimObject {
                player,
                script: Some("lucfight.cs".into()),
                gone: false,
                character: Some(Box::new(ch)),
                translucency: None,
                boulder: None,
                lava_tile: None,
                push_tile: None,
            }]);
            a
        };

        let mut a = make_world();
        a.world.character_dies(0, HitKind::Normal, false);
        a.world.anims[0].player.phase = 0.5;
        assert!(!a.world.gone_names().iter().any(|n| n.eq_ignore_ascii_case("Lucfight1")));
        let states = a.world.kept_states();
        let st = states.iter().find(|s| s.name == "Lucfight1").expect("dying Lucfight1 kept");
        assert!(st.dying);
        assert!(st.movement.eq_ignore_ascii_case("die"), "got {}", st.movement);

        let mut b = make_world();
        b.world.restore_dying_character(&st.name, &st.movement, st.phase);
        assert!(!b.world.is_deleted("wall"));
        for _ in 0..25 {
            b.update();
        }
        assert!(b.world.is_deleted("wall"));
        assert!(b.world.anims[0].gone);
    }

    fn lava_tile_anim(name: &str) -> AnimObject {
        let mut names = vec!["stop", "up", "stopup", "down", "stop1", "up1", "stopup1", "down1"];
        let movements = names
            .drain(..)
            .enumerate()
            .map(|(idx, n)| crate::door::DoorMovement {
                name: n.to_string(),
                start: 0.0,
                speed: 1.0,
                repeat: false,
                cut_short: false,
                play_time: 1.0,
                frame_steps: vec![crate::door::identity(); 15],
                first_in_file: idx == 0,
                frame_parts: Vec::new(),
                cues: Vec::new(),
                transitions: Vec::new(),
            })
            .collect();
        AnimObject {
            player: NamedAnimPlayer::new(name, movements, 0, Placement::at([0.0, 0.0, 100.0])),
            script: None,
            gone: false,
            character: None,
            translucency: None,
            boulder: None,
            lava_tile: Some(crate::lava_tile::LavaTileState::default()),
            push_tile: None,
        }
    }

    #[test]
    fn kq_lava_tile_cycle_cues_and_reversing() {
        let mut a = active("", &[]);
        a.add_anims([lava_tile_anim("tile00"), lava_tile_anim("tile43")]);

        // Test setState Connor Tile3 dispatches Request::ConnorTile3.
        assert_eq!(a.test_command("KQMonster::setState Connor Tile3", "t").as_deref(), Some("0"));
        assert!(matches!(a.world.requests.pop(), Some(Request::ConnorTile3 { .. })));

        // Cue 2403 raises tile43 (activeCount = 1, unhidden, starts "up").
        assert_eq!(a.test_command("sendEvent 0 tile43 KQCueEvent 2403", "t").as_deref(), Some("0"));
        a.update();
        assert_eq!(a.world.anims[1].player.movement_name(), "up");
        assert_eq!(a.world.anims[1].lava_tile.unwrap().active_count, 1);
        assert!(!a.world.plain_hidden.get("tile43").copied().unwrap_or(false));

        // Let "up" run to completion -> transitions to "stopup" and queues 7.0 s down.
        for _ in 0..20 {
            a.update();
        }
        assert_eq!(a.world.anims[1].player.movement_name(), "stopup");

        // Advance ~7.0 s until delayed "down" starts, then let it finish -> "stop", then 0.1 s -> "up".
        for _ in 0..115 {
            if a.world.anims[1].player.movement_name() == "down" {
                break;
            }
            a.update();
        }
        assert_eq!(a.world.anims[1].player.movement_name(), "down");
        for _ in 0..20 {
            if a.world.anims[1].player.movement_name() == "stop" {
                break;
            }
            a.update();
        }
        assert_eq!(a.world.anims[1].player.movement_name(), "stop");
        for _ in 0..5 {
            if a.world.anims[1].player.movement_name() == "up" {
                break;
            }
            a.update();
        }
        assert_eq!(a.world.anims[1].player.movement_name(), "up");
        // Advance a few updates into "up" so phase > 0 before reversing.
        a.update();
        a.update();
        a.update();

        // Mid-rise Cue 2401 sinks permanently by reversing "up" -> ends at phase 0 -> Z -50, "stop", hidden.
        let _ = a.test_command("sendEvent 0 tile43 KQCueEvent 2401", "t");
        a.update();
        assert!(a.world.anims[1].lava_tile.unwrap().reversing);
        for _ in 0..20 {
            a.update();
        }
        assert_eq!(a.world.anims[1].player.movement_name(), "stop");
        assert!((a.world.anims[1].player.base.position[2] - 50.0).abs() < 1e-3);
        assert_eq!(a.world.plain_hidden.get("tile43").copied(), Some(true));

        // Cue 2400 with bitmap locks tile00 up and swaps lvtile01.bmp.
        let _ = a.test_command("sendEvent 0 tile00 KQCueEvent 2400 lvtile03.bmp", "t");
        a.update();
        assert_eq!(a.world.anims[0].lava_tile.unwrap().mode, 1);
        assert_eq!(a.world.anims[0].player.movement_name(), "up1");
        assert_eq!(
            a.world.bmp_swaps.get("tile00"),
            Some(&vec![("lvtile01.bmp".into(), "lvtile03.bmp".into())])
        );
    }

    #[test]
    fn batch5_lava_tile_stays_high_when_down_starts() {
        use crate::door::{identity, DoorMovement};
        let mut up_steps = vec![identity(); 31];
        for step in &mut up_steps[1..=30] {
            step.p = [0.0, 0.0, 25.0];
        }
        let mut dn_steps = vec![identity(); 51];
        for step in &mut dn_steps[26..=50] {
            step.p = [0.0, 0.0, -30.0];
        }
        let mov = |name: &str, start: f32, speed: f32, play_time: f32, steps: Vec<_>| DoorMovement {
            name: name.into(),
            start,
            speed,
            repeat: false,
            cut_short: speed == 0.0,
            play_time,
            frame_steps: steps,
            first_in_file: true,
            frame_parts: Vec::new(),
            cues: Vec::new(),
            transitions: Vec::new(),
        };
        let movements = vec![
            mov("stop", 0.999, 0.0, 3.3333, dn_steps.clone()),
            mov("down", 0.0, 1.0, 3.3333, dn_steps),
            mov("up", 0.0, 1.0, 2.0, up_steps.clone()),
            mov("stopup", 0.999, 0.0, 2.0, up_steps),
        ];
        let mut player = NamedAnimPlayer::new("tile00", movements, 0, Placement::at([86_640.0, 151_943.0, -700.0]));
        player.loops_move_base = true;
        let mut a = active("", &[]);
        a.add_anims([AnimObject {
            player,
            script: None,
            gone: false,
            character: None,
            translucency: None,
            boulder: None,
            lava_tile: Some(crate::lava_tile::LavaTileState::default()),
            push_tile: None,
        }]);
        assert_eq!(a.test_command("sendEvent 0 tile00 KQCueEvent 2403", "t").as_deref(), Some("0"));
        a.update();
        for _ in 0..35 {
            if a.world.anims[0].player.movement_name() == "stopup" {
                break;
            }
            a.update();
        }
        assert_eq!(a.world.anims[0].player.movement_name(), "stopup");
        assert!((a.world.anims[0].player.base.position[2] - 50.0).abs() < 1e-2);
        for _ in 0..115 {
            if a.world.anims[0].player.movement_name() == "down" {
                break;
            }
            a.update();
        }
        assert_eq!(a.world.anims[0].player.movement_name(), "down");
        // Frames 0..25 are the high vibration phase: tile must stay at full rise height (+50), not drop.
        assert!((a.world.anims[0].player.base.position[2] - 50.0).abs() < 1e-2);
        for _ in 0..15 {
            a.update();
        }
        assert!((a.world.anims[0].player.base.position[2] - 50.0).abs() < 1e-2);
        for _ in 0..50 {
            if a.world.anims[0].player.movement_name() == "stop" {
                break;
            }
            a.update();
        }
        assert_eq!(a.world.anims[0].player.movement_name(), "stop");
        assert!((a.world.anims[0].player.base.position[2] + 700.0).abs() < 1e-2);
    }

    #[test]
    fn snowexit_connor_send_event_cue_triggers_archon_special_from_off_range() {
        let mut a = active("", &[]);
        a.world.known.insert("shpyrmid".into());
        a.world.known.insert("archon".into());
        a.world.sources.insert(
            "shpyrmid.cs".into(),
            b"if test $2 == Cue\n if test $3 == 1\n  getEndLoop Archon $1 1\n  KQMonster::setState Archon Special start\n  move Archon 0 113910 77721 17538 0 0 3.14\n else if test $3 == 300\n  if test $5 == start\n   set Snowexit::ArchonDone 1\n  endif\n endif\n endif\nendif\n".to_vec(),
        );
        let mut sh = Clickable::plain("shpyrmid", "KQObject", [-100.0; 3], [100.0; 3], Placement::at([113_815.0, 77_767.0, 16_698.0]), 33);
        sh.script = Some("shpyrmid.cs".into());
        a.world.clickables.push(sh);
        let mov = |name: &str, repeat: bool| crate::door::DoorMovement {
            name: name.into(),
            start: 0.0,
            speed: 1.0,
            repeat,
            cut_short: repeat,
            play_time: 1.0,
            frame_steps: Vec::new(),
            first_in_file: true,
            frame_parts: Vec::new(),
            cues: Vec::new(),
            transitions: Vec::new(),
        };
        let mut ch = crate::character::Character::new(false, 32, 0.0, false, false, false, 1);
        ch.in_range = false;
        a.add_anims([AnimObject {
            player: NamedAnimPlayer::new("Archon", vec![mov("stop", true), mov("start", false)], 0, Placement::at([100.0, 100.0, 0.0])),
            script: None,
            gone: false,
            character: Some(Box::new(ch)),
            translucency: None,
            boulder: None,
            lava_tile: None,
            push_tile: None,
        }]);
        let msg = a.world.cue_event(CONNOR, "sendEvent shpyrmid KQCueEvent 1 0");
        assert!(msg.is_some());
        a.update();
        assert_eq!(a.world.anims[0].player.movement_name(), "start");
        assert!((a.world.anims[0].player.base.position[0] - 113_910.0).abs() < 1e-3);
        a.world.characters_in_range.insert("archon".into());
        for _ in 0..25 {
            a.update();
            if a.scripts.vars.get("Snowexit::ArchonDone") == Some("1") {
                break;
            }
        }
        assert_eq!(a.scripts.vars.get("Snowexit::ArchonDone"), Some("1"));
    }

    #[test]
    fn batch6_play_avi_set_groups_and_puzzle_command() {
        let mut doors = active("", &[]);
        doors.world.known.insert("snowmane".into());
        doors.world.known.insert("pond".into());

        // script-commands.md 12g: playAvi pushes (filename, allow_skip=false) or logs usage.
        assert_eq!(doors.test_command("playAvi", "t").as_deref(), Some("0"));
        assert!(doors.world.log.iter().any(|l| l.contains("usage:  playAvi filename")));
        assert_eq!(doors.test_command("playAvi w32mdl_1.dll", "t").as_deref(), Some("1"));
        assert_eq!(doors.world.movie_requests, vec![("w32mdl_1.dll".to_string(), false)]);

        // script-commands.md 12f: setGroupsActive3D / setGroupsActive3DFar.
        assert_eq!(doors.test_command("KQObject::setGroupsActive3D snowmane 1097", "t").as_deref(), Some("0"));
        assert_eq!(doors.test_command("KQObject::setGroupsActive3DFar snowmane 1088", "t").as_deref(), Some("0"));
        assert!(doors.world.requests.iter().any(|r| matches!(r, Request::SetGroupsActive3D { name, far: false, flags: 1097, .. } if name == "snowmane")));
        assert!(doors.world.requests.iter().any(|r| matches!(r, Request::SetGroupsActive3D { name, far: true, flags: 1088, .. } if name == "snowmane")));

        // emitters.md KQPuzzleCommand: 7th known event type -> GroundAnimPuzzle request.
        assert_eq!(doors.test_command("sendEvent 0 pond KQPuzzleCommand 2", "t").as_deref(), Some("0"));
        doors.update();
        assert!(doors.world.requests.iter().any(|r| matches!(r, Request::GroundAnimPuzzle { name, cmd: 2, .. } if name == "pond")));
    }

    #[test]
    fn batch6_dragon_head_regrows_or_cauterizes_with_flame_sword_to_kill_dragon() {
        use crate::character::Character;
        use crate::dragon::{DragonHead, DRAGON_RESURFACE_MASK, DRAGON_RESURFACE_TYPE};
        use crate::magic_map::MapState;
        use kq8_data::characters::{AiSettings, CharacterKeys, FightSettings};

        let mv = |n: &str, rep: bool, cut: bool, cues: Vec<crate::door::Cue>| crate::named_anim::tests::movement(n, 0.0, 1.0, rep, cut, cues);
        let head_player = |name: &str, pos: [f32; 3]| {
            NamedAnimPlayer::new(
                name,
                vec![
                    mv("stop", true, true, vec![]),
                    mv("attack", false, false, vec![crate::door::Cue { phase: 0.5, action: "Do".into() }]),
                    mv("attack2", false, false, vec![crate::door::Cue { phase: 0.5, action: "Do".into() }]),
                    mv("lopt", true, false, vec![]),
                    mv("synge", true, false, vec![]),
                    mv("rebirth", false, false, vec![]),
                ],
                0,
                Placement::at(pos),
            )
            .with_stop_names(Some("stop"), None)
        };
        let make_head = |name: &str, pos: [f32; 3], fire: &str| {
            let k = CharacterKeys::from_section(&kq8_data::kq_text::parse(
                format!("[{name}]\nclassType=KQDragonHead\nnoTurn=1\ndeadPause=3\nbiteRad=3000\nfireFile={fire}\ncolliderMask=0\n").as_bytes(),
            )[0]).unwrap();
            let mut ai = AiSettings::from_keys(&k);
            ai.alarm_radius = 6000.0;
            ai.attack_dist = 6000.0;
            ai.team = Some("dragteam".into());
            let fs = FightSettings {
                type_name: name.into(),
                stats: [600, 200, 0, 25, 0],
                attack_delay: 1.0,
                ranged_weapon: None,
                projectile: None,
                fire: false,
                drops: vec![],
                attack_more: None,
                dead_dts: None,
                ided_kqs: None,
                projd_kqs: None,
                ouch_sound: Some("dr_ouch.aud".into()),
                normal_react_percent: None,
                special_react_anim: None,
                special_react_percent: None,
                likely_to_flee: None,
                must_flee: false,
                shoot_offsets: vec![],
                from: "test".into(),
            };
            let mut c = Character::new(false, k.flags, 0.0, false, true, false, 11);
            c.ai = Some(crate::character_ai::Ai::new(ai, pos, 1000.0, false));
            c.fight = Some(crate::fight::Fight::new(fs));
            c.dragon_head = Some(DragonHead::new(3.0, 3000.0, Some(fire.into()), 600));
            let mut p = head_player(name, pos);
            p.base.position = [pos[0] + 100.0, pos[1], pos[2]];
            AnimObject { player: p, script: None, gone: false, character: Some(Box::new(c)), translucency: None, boulder: None, lava_tile: None, push_tile: None }
        };
        let body_player = NamedAnimPlayer::new(
            "dragbody",
            vec![mv("stop", true, true, vec![]), mv("die", false, false, vec![])],
            0,
            Placement::at([182_334.0, 490_176.0, 30_902.0]),
        );
        let mut body_c = Character::new(false, 0x20, 0.0, false, true, false, 1);
        let body_fs = FightSettings {
            type_name: "dragonbody".into(),
            stats: [300, 25, 0, 100, 50_000],
            attack_delay: 1.0,
            ranged_weapon: None,
            projectile: None,
            fire: false,
            drops: vec![],
            attack_more: None,
            dead_dts: Some("db_dead.KQS".into()),
            ided_kqs: None,
            projd_kqs: None,
            ouch_sound: Some("sword.aud".into()),
            normal_react_percent: None,
            special_react_anim: None,
            special_react_percent: None,
            likely_to_flee: None,
            must_flee: false,
            shoot_offsets: vec![],
            from: "test".into(),
        };
        body_c.fight = Some(crate::fight::Fight::new(body_fs));
        body_c.dragon_body = true;

        let mut a = Active::new(
            Default::default(),
            vec![],
            vec![Clickable::plain("dragwall", "KQObject", [-10.0; 3], [10.0; 3], Placement::at([0.0; 3]), 1)],
            ["Connor".into(), "draglhed".into(), "dragrhed".into(), "dragbody".into(), "dragwall".into()],
            vec![],
        );
        let mut items = Items::default();
        items.types.types.push(kq8_data::items::ItemType {
            key: "item0".into(),
            class: "KQInventoryItemType".into(),
            name: "INVITEM_FlameSword".into(),
            id: Some(1110),
            category: "ShortWeapon".into(),
            land_sound: None,
            pickup_sound: None,
            shape: "fswd.kqs".into(),
            radius: None,
            translucency: None,
            stats: [0, 10, 0, 0, 0],
            combine: false,
            picture: String::new(),
            message: "0 0 0 0".into(),
            mode: "SwordMode".into(),
            duration: 0.0,
            use_sound: None,
            cursor: None,
            extra: None,
        });
        let _ = items.make("INVITEM_FlameSword", 1, crate::item::Place::Carried(CONNOR.into()));
        a.world.items = items;
        a.world.templates.insert("dragdbox.kq".into(), Template {
            name: "dragdbox".into(),
            class: "KQObject".into(),
            placement: Placement::at([182_974.0, 490_884.0, 30_902.0]),
            script: Some("dragwall.cs".into()),
            dithered: 0,
            kind: TemplateKind::Still { bounds: Some(([-100.0; 3], [100.0; 3])), collision_type: 33 },
        });
        a.world.connor_stats = Some(crate::stats::ConnorStats { stats: crate::stats::Stats([10, 10, 0, 0, 100]), level: 1 });
        let map_keys = kq8_data::magic_map::MapKeys {
            name: "iceMap".into(),
            north: 100.0,
            south: 0.0,
            east: 100.0,
            west: 0.0,
            use_fog: true,
            fog_radius: None,
            hold_map_loc: false,
            is_active: false,
            blank_map: "ic_blnk.bmp".into(),
            full_map: "ic_map.bmp".into(),
            arrow_pba: String::new(),
            map_name: None,
            earned_teleport: false,
            teleport_script: None,
            teleport_portal: None,
            icons: vec![],
            runs: vec![],
        };
        a.world.map = Some(MapState::new("iceMap.kq", map_keys, None, None, None, None));
        a.world.connor_at = Some([182_500.0, 488_000.0, 32_000.0]);
        a.world.weapon_mode = crate::weapons::WeaponMode::None;
        a.add_anims([
            AnimObject { player: body_player, script: None, gone: false, character: Some(Box::new(body_c)), translucency: None, boulder: None, lava_tile: None, push_tile: None },
            make_head("draglhed", [182_734.0, 488_910.0, 32_300.0], "draglfir.kq"),
            make_head("dragrhed", [182_000.0, 488_910.0, 32_200.0], "dragrfir.kq"),
        ]);
        a.world.characters_in_range.extend(["dragbody".into(), "draglhed".into(), "dragrhed".into()]);
        struct Flat;
        impl crate::connor_mover::GroundLookup for Flat {
            fn ground(&self, _x: f32, _y: f32) -> Option<(f32, [f32; 3])> {
                Some((100.0, [0.0, 0.0, 1.0]))
            }
        }

        // Wait -> snaps head back to home.
        let _ = a.test_command("KQMonster::setState draglhed Wait", "t");
        assert_eq!(a.world.anims[1].player.base.position, [182_734.0, 488_910.0, 32_300.0]);

        // Kill draglhed WITHOUT Flame Sword melee -> plays lopt, spawns dl_cut.kqs KQAnimOnce, waits 3.0 s on Cue 300, then rebirths.
        a.world.character_dies(1, crate::fight::HitKind::Normal, false);
        assert_eq!(a.world.anims[1].player.movement_name(), "lopt");
        assert!(!a.world.anims[1].character.as_ref().unwrap().dragon_head.as_ref().unwrap().cauterized);
        // Step through dl_cut.kqs (~1 s = 15 frames) + Cue 300 + 3.0 s deadPause + 1 s rebirth.
        for _ in 0..95 {
            a.update();
            a.world.characters_ai(&Flat, &[], &[]);
        }
        let dh = a.world.anims[1].character.as_ref().unwrap().dragon_head.as_ref().unwrap();
        assert!(!dh.cut_pending && !dh.rebirthing && dh.regrow_at.is_none());
        let c = a.world.anims[1].character.as_ref().unwrap();
        assert_eq!(c.state, crate::character::State::Wait);
        assert_eq!((c.collision_type, c.collision_mask), (DRAGON_RESURFACE_TYPE, DRAGON_RESURFACE_MASK));
        assert_eq!(c.fight.as_ref().unwrap().stats.0[0], 600);
        assert!(matches!(a.world.anims[1].player.movement_name(), "stop" | "attack" | "Attack2"));
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::SpawnEmitter { file, follow, .. } if file == "draglfir.kq" && follow == "draglhed")));

        // Now draw Flame Sword in melee mode (WeaponMode::Hand) and kill both heads!
        a.world.weapon_mode = crate::weapons::WeaponMode::Hand;
        a.world.character_dies(1, crate::fight::HitKind::Fire, false);
        assert_eq!(a.world.anims[1].player.movement_name(), "synge");
        assert!(a.world.anims[1].character.as_ref().unwrap().dragon_head.as_ref().unwrap().cauterized);
        for _ in 0..25 {
            a.update();
            a.world.characters_ai(&Flat, &[], &[]);
        }
        assert_eq!(a.world.dragon_cauterized_count, 1);

        a.world.character_dies(2, crate::fight::HitKind::Fire, false);
        for _ in 0..45 {
            a.update();
            a.world.characters_ai(&Flat, &[], &[]);
        }
        assert_eq!(a.world.dragon_cauterized_count, 2);
        // Added ic_cave.bmp (48, 42), killed dragbody (+50,000 XP, db_dead.KQS corpse), loaded dragdbox, deleted heads + dragwall.
        assert!(a.world.map.as_ref().unwrap().icons.iter().any(|i| i.file == "ic_cave.bmp" && (i.x, i.y) == (48, 42)));
        assert_eq!(a.world.connor_stats.unwrap().level, 2);
        assert_eq!(a.world.connor_stats.unwrap().stats.0[4], 50_090);
        assert!(a.world.corpses.iter().any(|c| c.shape == "db_dead.KQS"));
        assert!(a.world.is_gone("draglhed") && a.world.is_gone("dragrhed") && a.world.is_gone("dragwall"));
        assert!(a.world.known.contains("dragdbox") && !a.world.is_gone("dragdbox"));
    }

    #[test]
    fn batch7_commands_12i_to_12n_camera_health_save_kill_credits_and_die_now() {
        let mut a = active("", &[]);
        a.world.connor_stats = Some(crate::stats::ConnorStats {
            stats: crate::stats::Stats([100, 10, 0, 0, 0]),
            level: 10,
        });

        // 12i: KQObject::setFootStepSound
        assert_eq!(a.test_command("KQObject::setFootStepSound temple_e 3", "t").as_deref(), Some("0"));
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::SetFootStepSound { name, sound: 3, .. } if name == "temple_e")));

        // 12j: KQCamera::setHeight2 / setHeight + Camera unit check
        assert_eq!(a.test_command("KQCamera::setHeight2 2000", "t").as_deref(), Some("0"));
        assert_eq!(a.test_command("KQCamera::setHeight 1", "t").as_deref(), Some("0"));
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::SetCameraHeight2 { height, .. } if (*height - 2000.0).abs() < 0.01)));
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::SetCameraHeight { use_alt: true, .. })));
        let mut cam = crate::camera::Camera::new([0.0, 3000.0, crate::camera::MIN_HEIGHT]);
        cam.set_height2(2000.0);
        assert_eq!(cam.set_height(true), (1400.0, 2000.0));
        assert_eq!(cam.set_height(false), (2000.0, 1400.0));

        // 12k: KQConner::reduceHealth: level 10 (100 max): 0.5 -> 50, then 0.5 min 0.02 -> 2 (clamped from 0).
        assert_eq!(a.test_command("KQConner::reduceHealth 0.5 0.02", "t").as_deref(), Some("0"));
        assert_eq!(a.world.connor_stats.unwrap().stats.0[0], 50);
        assert_eq!(a.test_command("KQConner::reduceHealth 0.5 0.02", "t").as_deref(), Some("0"));
        assert_eq!(a.world.connor_stats.unwrap().stats.0[0], 2);

        // 12l: checkSave + Journey preservation + killGame + doCredits
        assert_eq!(a.test_command("checkSave", "t").as_deref(), Some("0"));
        a.world.saved_this_session = true;
        assert_eq!(a.test_command("checkSave", "t").as_deref(), Some("1"));
        let j = crate::journey::Journey::take(&a.world, &a.scripts.vars, "Daventry");
        assert!(j.saved_this_session);
        let mut b = active("", &[]);
        j.give(&mut b.world, &mut b.scripts.vars);
        assert!(b.world.saved_this_session);

        assert_eq!(a.test_command("killGame", "t").as_deref(), Some("0"));
        assert_eq!(a.test_command("doCredits", "t").as_deref(), Some("0"));
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::KillGame { .. })));
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::DoCredits { .. })));

        // 12m: KQMonster::setState Connor Die Now
        let words: Vec<String> = ["KQMonster::speak", "Connor", "Connor", "1000", "0", "0", "1", "1", "1"].into_iter().map(str::to_string).collect();
        a.world.speak(&words, "t");
        assert_eq!(a.test_command("KQMonster::setState Connor Die Now", "t").as_deref(), Some("0"));
        assert_eq!(a.world.connor_stats.unwrap().stats.0[0], 0);
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::ConnorDies { now: true, .. })));

        // 12n: clearstateChangeNotify lowercase alias works; beep stays unregistered (unknown).
        assert_eq!(a.test_command("KQMonster::clearstateChangeNotify wiz Connor", "t").as_deref(), Some("0"));
        assert_eq!(a.test_command("beep", "t"), None);
    }

    #[test]
    fn batch7_kq_push_tile_chain_push_border_block_and_solve() {
        let mv = |name: &str| crate::door::DoorMovement {
            name: name.into(),
            start: 0.0,
            speed: 1.0,
            repeat: name == "stop",
            cut_short: false,
            play_time: 1.0,
            frame_steps: vec![crate::door::identity(); 15],
            first_in_file: name == "stop",
            frame_parts: Vec::new(),
            cues: Vec::new(),
            transitions: Vec::new(),
        };
        let make_tile = |name: &str, cell: i32, pos: [f32; 3]| AnimObject {
            player: NamedAnimPlayer::new(
                name,
                vec![mv("stop"), mv("down"), mv("up"), mv("right"), mv("left")],
                0,
                Placement::at(pos),
            ),
            script: None,
            gone: false,
            character: None,
            translucency: None,
            boulder: None,
            lava_tile: None,
            push_tile: Some(crate::push_tile::PushTile::new(cell)),
        };

        // Start almost solved: order02 is at cell 30, order01..order09 expect [11,12,13,21,22,23,31,32,33];
        // place order02 at 31 and order01 at 21, push order02 left? Even better:
        // Put order02 at 42 (row 4 border) and order01 at 11, push order02 north (0,-1 => up -> 32) solves!
        let mut a = active("door03a\n", &[]);
        a.world.known.insert("door03a".into());
        a.world.forced_first_person = false;
        a.add_anims([
            make_tile("order01", 11, [99_220.0, 131_530.0, 4_000.0]),
            make_tile("order02", 42, [100_000.0, 129_190.0, 4_000.0]),
            make_tile("order03", 13, [100_780.0, 131_530.0, 4_000.0]),
            make_tile("order04", 21, [99_220.0, 130_750.0, 4_000.0]),
            make_tile("order05", 22, [100_000.0, 130_750.0, 4_000.0]),
            make_tile("order06", 23, [100_780.0, 130_750.0, 4_000.0]),
            make_tile("order07", 31, [99_220.0, 129_970.0, 4_000.0]),
            make_tile("order08", 32, [100_000.0, 129_970.0, 4_000.0]),
            make_tile("order09", 33, [100_780.0, 129_970.0, 4_000.0]),
        ]);

        // Pushing order02 south (+10 -> cell 52, out of 5x5 grid!) is blocked -> trypush & collision restored.
        assert!(a.push_call_with_normal("order02", [0.0, 1.0, 0.0]));
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::ConnorSpecial { items, .. } if items == "AnimList=tempush.anm,AnimListOn,trypush")));
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::HandsOff { on: false, .. })));
        assert_eq!(a.world.anims[1].push_tile.unwrap().tile_pos, 42);
        a.world.requests.clear();

        // Pushing order02 north (normal (0,-1) => up, delta -10) pushes chain [order02 (42->32), order08 (32->22? Wait: order05 is at 22!)].
        // Wait: chain 42 -> 32 -> 22 -> 12 (empty!): pushes ALL THREE! Check that first, then verify blocked vs solve cleanly!
        assert!(a.push_call_with_normal("order02", [0.0, -1.0, 0.0]));
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::ConnorSpecial { items, .. } if items == "AnimList=tempush.anm,AnimListOn,tempush")));
        assert!(a.world.requests.iter().any(|r| matches!(r, Request::Move { who, position, .. } if who == "Connor" && (*position == [100_000.0, 128_330.0, 4_025.0]))));
        // Chain moved order02(42->32), order08(32->22), order05(22->12).
        assert_eq!(a.world.anims[1].push_tile.unwrap().tile_pos, 32);
        assert_eq!(a.world.anims[7].push_tile.unwrap().tile_pos, 22);
        assert_eq!(a.world.anims[4].push_tile.unwrap().tile_pos, 12);

        // Now test exact solve case in a fresh puzzle (order01 at 10, pushed right (+1 -> 11), 12..33 already solved).
        let mut s = active("if test $2 == Cue\n set S::DoorCue $3 $4\nendif\n", &[]);
        s.world.known.insert("door03a".into());
        s.world.doors.push(crate::active::ActiveDoor {
            door: crate::door::Door::new("door03a", Vec::new(), 0, Placement::at([0.0; 3])),
            script: Some("door.cs".into()),
            bounds: Some(([-10.0; 3], [10.0; 3])),
            collision_type: 1,
            collision_mask: 1,
            accepts_inventory: None,
            accept_all_items: false,
            too_far_away_action: 0,
            do_not_point_at: false,
            gone: false,
        });
        s.world.sources.insert("door.cs".into(), b"if test $2 == Cue\n set S::DoorCue $3 $4\nendif\n".to_vec());
        s.add_anims([
            make_tile("order01", 10, [98_440.0, 131_530.0, 4_000.0]),
            make_tile("order02", 12, [100_000.0, 131_530.0, 4_000.0]),
            make_tile("order03", 13, [100_780.0, 131_530.0, 4_000.0]),
            make_tile("order04", 21, [99_220.0, 130_750.0, 4_000.0]),
            make_tile("order05", 22, [100_000.0, 130_750.0, 4_000.0]),
            make_tile("order06", 23, [100_780.0, 130_750.0, 4_000.0]),
            make_tile("order07", 31, [99_220.0, 129_970.0, 4_000.0]),
            make_tile("order08", 32, [100_000.0, 129_970.0, 4_000.0]),
            make_tile("order09", 33, [100_780.0, 129_970.0, 4_000.0]),
        ]);
        assert!(s.push_call_with_normal("order01", [-1.0, 0.0, 0.0]));
        assert_eq!(s.world.anims[0].push_tile.unwrap().tile_pos, 11);
        for _ in 0..20 {
            s.update();
        }
        assert_eq!(s.world.anims[0].player.base.position, [99_220.0, 131_530.0, 4_000.0]);
        assert_eq!(s.scripts.vars.get("S::DoorCue"), Some("1 0"));
        assert!(s.world.requests.iter().filter(|r| matches!(r, Request::CollisionType { collision_type: 1, .. })).count() == 9);
    }

    #[test]
    fn batch7_kq_lucreto_zero_hit_taunt_move_time_and_swap() {
        use crate::character::Character;
        use kq8_data::characters::{AiSettings, CharacterKeys, FightSettings};
        let mut a = active("", &[]);
        let mut c_melee = Character::new(false, 0x20, 0.0, false, false, true, 1);
        c_melee.state = crate::character::State::Wait;
        c_melee.in_range = true;
        c_melee.lucreto = Some(crate::lucreto::Lucreto::new(2000.0, 5.0, false));
        c_melee.ai = Some(crate::character_ai::Ai::new(
            AiSettings::from_keys(&CharacterKeys::from_section(&kq8_data::kq_text::parse(
                b"[LucEnd]\nclassType=KQLucreto\nchangeDist=2000\n",
            )[0]).unwrap()),
            [100_000.0, 97_000.0, 9_400.0],
            500.0,
            false,
        ));
        c_melee.fight = Some(crate::fight::Fight::new(FightSettings {
            type_name: "lucend".into(),
            stats: [1000, 50, 0, 100, 0],
            attack_delay: 1.0,
            ranged_weapon: None,
            projectile: None,
            fire: false,
            drops: vec![],
            attack_more: None,
            dead_dts: None,
            ided_kqs: None,
            projd_kqs: None,
            ouch_sound: None,
            normal_react_percent: None,
            special_react_anim: None,
            special_react_percent: None,
            likely_to_flee: None,
            must_flee: false,
            shoot_offsets: vec![],
            from: "test".into(),
        }));

        let mut c_ranged = Character::new(false, 0x20, 0.0, false, false, false, 2);
        c_ranged.state = crate::character::State::Wait;
        c_ranged.lucreto = Some(crate::lucreto::Lucreto::new(2000.0, 5.0, true));
        let mut r_ai = AiSettings::from_keys(&CharacterKeys::from_section(&kq8_data::kq_text::parse(
            b"[LucEndFar]\nclassType=KQLucreto\ndoMode=1\nchangeDist=2000\nhidden=1\n",
        )[0]).unwrap());
        r_ai.do_mode = 1;
        c_ranged.ai = Some(crate::character_ai::Ai::new(r_ai, [100_000.0, 97_000.0, 9_400.0], 0.0, false));

        let mv_stop = || crate::door::DoorMovement {
            name: "stop".into(),
            start: 0.0,
            speed: 1.0,
            repeat: true,
            cut_short: true,
            play_time: 1.0,
            frame_steps: vec![crate::door::identity(); 2],
            first_in_file: true,
            frame_parts: Vec::new(),
            cues: Vec::new(),
            transitions: Vec::new(),
        };
        a.add_anims([
            AnimObject {
                player: NamedAnimPlayer::new("LucEnd", vec![mv_stop()], 0, Placement::at([100_000.0, 97_000.0, 9_400.0])),
                script: None,
                gone: false,
                character: Some(Box::new(c_melee)),
                translucency: None,
                boulder: None,
                lava_tile: None,
                push_tile: None,
            },
            AnimObject {
                player: NamedAnimPlayer::new("LucEndFar", vec![mv_stop()], 0, Placement::at([0.0, 0.0, 0.0])),
                script: None,
                gone: false,
                character: Some(Box::new(c_ranged)),
                translucency: None,
                boulder: None,
                lava_tile: None,
                push_tile: None,
            },
        ]);

        a.world.monsters.push(Monster { name: "LucEnd".into(), position: [100_000.0, 97_000.0, 9_400.0], script: None, goodbye: None, welcome_back: None });
        a.world.monsters.push(Monster { name: "LucEndFar".into(), position: [100_000.0, 97_000.0, 9_400.0], script: None, goodbye: None, welcome_back: None });
        // 0-damage hit -> 7000 0 0 51 1 taunt (e.g. ProjImmune ranged hit).
        a.world.hit_character(0, "Connor", 0, crate::fight::HitKind::Normal);
        assert!(a.world.talk.log.iter().any(|l| l.contains("LucEnd") && l.contains("7000") && l.contains("51")), "{:?}", a.world.talk.log);
        assert!(a.world.fight_log.iter().any(|l| l.contains("7000 0 0 51 1 taunt")), "{:?}", a.world.fight_log);
        assert_eq!(a.world.anims[0].character.as_ref().unwrap().ai.as_ref().unwrap().hit_count, 0);

        // Positive-damage hit (even with Protect=100) uses normal hit handling (reactback, no taunt).
        a.world.fight_log.clear();
        a.world.hit_character(0, "Connor", 50, crate::fight::HitKind::Normal);
        assert!(!a.world.fight_log.iter().any(|l| l.contains("7000 0 0 51 1 taunt")), "{:?}", a.world.fight_log);

        // Before moveTime (5.0 s): even when Connor is > 2000 units away, stays Wait without swapping.
        a.world.connor_at = Some([105_000.0, 97_000.0, 9_400.0]);
        assert!(a.world.lucreto_step(0, 1.0));
        assert!(!a.world.hidden_now("LucEnd", false));
        assert!(a.world.hidden_now("LucEndFar", true));

        // After moveTime (6.0 s): distance 5000 > changeDist 2000 -> swaps LucEnd -> LucEndFar at exact pos!
        assert!(a.world.lucreto_step(0, 6.0));
        assert!(a.world.hidden_now("LucEnd", false));
        assert!(!a.world.hidden_now("LucEndFar", true));
        assert_eq!(a.world.anims[1].player.base.position, [100_000.0, 97_000.0, 9_400.0]);
        assert!(!a.world.anims[0].character.as_ref().unwrap().gravity);
        assert!(a.world.anims[1].character.as_ref().unwrap().gravity);
    }

    #[test]
    fn tiletps_move_and_kq_move_event_teleport_connor() {
        let mut a = active("", &[]);
        assert_eq!(a.test_command("move Connor 0. 92640 149940 600 0 0 3.14", "tiletps").as_deref(), Some("0"));
        assert_eq!(
            a.test_command("sendEvent .06 Connor KQMoveEvent 0 92640 149940 600 0 0 3.14 0", "tiletps").as_deref(),
            Some("0")
        );
        a.update();
        a.update();
        let moves: Vec<_> = a
            .world
            .requests
            .iter()
            .filter_map(|r| match r {
                Request::Move { who, flags, position, turn, .. } if who.eq_ignore_ascii_case("Connor") => {
                    Some((*flags, *position, *turn))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            moves,
            vec![
                (0, [92_640.0, 149_940.0, 600.0], [0.0, 0.0, 3.14]),
                (0, [92_640.0, 149_940.0, 600.0], [0.0, 0.0, 3.14]),
            ],
            "log={:?}",
            a.world.log
        );
    }

    #[test]
    fn lava_tile_save_restore_preserves_solved_bridge_and_mid_puzzle() {
        use crate::door::{identity, DoorMovement};
        let mv = |name: &str| DoorMovement {
            name: name.to_string(),
            start: 0.0,
            speed: 1.0,
            repeat: false,
            cut_short: false,
            play_time: 1.0,
            frame_steps: vec![identity(); 2],
            first_in_file: true,
            frame_parts: Vec::new(),
            cues: Vec::new(),
            transitions: Vec::new(),
        };
        let make_tile = |name: &str, x: f32, y: f32| AnimObject {
            player: NamedAnimPlayer::new(
                name,
                vec![mv("stop"), mv("down"), mv("up"), mv("stopup"), mv("stop1"), mv("down1"), mv("up1"), mv("stopup1")],
                0,
                Placement::at([x, y, -700.0]),
            ),
            script: None,
            gone: false,
            character: None,
            translucency: None,
            boulder: None,
            lava_tile: Some(crate::lava_tile::LavaTileState::default()),
            push_tile: None,
        };

        let mut a = active("", &[]);
        a.add_anims([make_tile("tile03", 92_640.0, 151_943.0), make_tile("tile12", 90_640.0, 153_943.0)]);
        // tile03 locked on center bridge at z=50 (stopup1, unhidden, lvtile01.bmp);
        // tile12 reversing mid-down1 with prime 3 bitmap.
        a.world.queue.send(a.world.now(), 0.0, "tile03", "KQCueEvent", &["2403".into()], "test");
        a.update();
        a.world.anims[0].player.base.position[2] = 50.0;
        a.world.anims[0].player.start("stopup1");
        a.world.queue.send(a.world.now(), 0.0, "tile03", "KQCueEvent", &["2400".into(), "lvtile01.bmp".into()], "test");
        a.world.queue.send(a.world.now(), 0.0, "tile12", "KQCueEvent", &["2403".into()], "test");
        a.update();
        a.world.anims[1].player.start_at_phase_with_speed("down", 0.4, 1.0);
        a.world.queue.send(a.world.now(), 0.0, "tile12", "KQCueEvent", &["2400".into(), "lvtile03.bmp".into()], "test");
        a.update();

        let saved = a.world.kept_lava_tiles();
        assert_eq!(saved.len(), 2);

        let mut b = active("", &[]);
        b.add_anims([make_tile("tile03", 92_640.0, 151_943.0), make_tile("tile12", 90_640.0, 153_943.0)]);
        b.world.restore_lava_tiles(&saved);

        assert!(!b.world.hidden_now("tile03", true));
        assert_eq!(b.world.anims[0].player.movement_name(), "stopup1");
        assert!((b.world.anims[0].player.base.position[2] - 50.0).abs() < 1e-3);
        assert_eq!(b.world.anims[0].lava_tile.unwrap().mode, 1);
        assert_eq!(b.world.bmp_swaps.get("tile03"), Some(&vec![("lvtile01.bmp".to_string(), "lvtile01.bmp".to_string())]));
        assert!(b.world.anims[1].lava_tile.unwrap().reversing);
        assert_eq!(b.world.anims[1].player.speed_override, Some(-1.0));
        assert_eq!(b.world.bmp_swaps.get("tile12"), Some(&vec![("lvtile01.bmp".to_string(), "lvtile03.bmp".to_string())]));
    }

    #[test]
    fn lava_tile_save_restore_does_not_launch_stopped_tiles_into_sky() {
        use crate::door::{identity, DoorMovement};
        let shift_up = kq8_data::shape::Transform {
            p: [0.0, 0.0, 750.0],
            ..identity()
        };
        let mv = |name: &str, speed: f32, repeat: bool, steps: Vec<kq8_data::shape::Transform>| DoorMovement {
            name: name.to_string(),
            start: 0.0,
            speed,
            repeat,
            cut_short: repeat,
            play_time: 1.0,
            frame_steps: steps,
            first_in_file: true,
            frame_parts: Vec::new(),
            cues: Vec::new(),
            transitions: Vec::new(),
        };
        let make_tile = |name: &str, x: f32, y: f32| {
            let mut p = NamedAnimPlayer::new(
                name,
                vec![
                    mv("stop", 0.0, true, vec![identity(), identity()]),
                    mv("up", 1.0, false, vec![identity(), shift_up]),
                    mv("stopup", 0.0, true, vec![identity(), shift_up]),
                    mv("stop1", 0.0, true, vec![identity(), identity()]),
                    mv("up1", 1.0, false, vec![identity(), shift_up]),
                    mv("stopup1", 0.0, true, vec![identity(), shift_up]),
                ],
                0,
                Placement::at([x, y, -700.0]),
            );
            p.loops_move_base = true;
            AnimObject {
                player: p,
                script: None,
                gone: false,
                character: None,
                translucency: None,
                boulder: None,
                lava_tile: Some(crate::lava_tile::LavaTileState::default()),
                push_tile: None,
            }
        };

        let mut a = active("", &[]);
        a.add_anims([
            make_tile("tile01", 90_640.0, 151_943.0),
            make_tile("tile03", 92_640.0, 151_943.0),
            make_tile("tile05", 94_640.0, 151_943.0),
        ]);
        // tile01: waiting at top (stopup, mode=0, speed=0.0)
        // tile03: locked metal bridge (stopup1, mode=1, speed=0.0)
        // tile05: mid-rise (up, phase=0.4, speed=1.0)
        a.world.queue.send(a.world.now(), 0.0, "tile01", "KQCueEvent", &["2403".into()], "test");
        a.world.queue.send(a.world.now(), 0.0, "tile03", "KQCueEvent", &["2403".into()], "test");
        a.world.queue.send(a.world.now(), 0.0, "tile05", "KQCueEvent", &["2403".into()], "test");
        a.update();

        a.world.anims[0].player.base.position[2] = 50.0;
        a.world.anims[0].player.start("stopup");
        a.world.anims[1].player.base.position[2] = 50.0;
        a.world.anims[1].player.start("stopup1");
        a.world.anims[1].lava_tile.as_mut().unwrap().mode = 1;
        a.world.anims[2].player.start_at_phase_with_speed("up", 0.4, 1.0);

        let saved = a.world.kept_lava_tiles();
        assert_eq!(saved.len(), 3);
        assert_eq!(saved[0].speed, 0.0);
        assert_eq!(saved[1].speed, 0.0);
        assert_eq!(saved[2].speed, 1.0);

        let mut b = active("", &[]);
        b.add_anims([
            make_tile("tile01", 90_640.0, 151_943.0),
            make_tile("tile03", 92_640.0, 151_943.0),
            make_tile("tile05", 94_640.0, 151_943.0),
        ]);
        b.world.restore_lava_tiles(&saved);

        for _ in 0..5 {
            b.update();
        }
        // Rising tile advances through `up` normally.
        assert_eq!(b.world.anims[2].player.movement_name(), "up");
        assert!(b.world.anims[2].player.phase > 0.4);

        for _ in 0..55 {
            b.update();
        }

        // Neither stopup nor stopup1 may play or gain +750 Z per loop!
        assert!(!b.world.anims[0].player.playing);
        assert_eq!(b.world.anims[0].player.speed(), 0.0);
        assert!((b.world.anims[0].player.base.position[2] - 50.0).abs() < 1e-3);

        assert!(!b.world.anims[1].player.playing);
        assert_eq!(b.world.anims[1].player.speed(), 0.0);
        assert!((b.world.anims[1].player.base.position[2] - 50.0).abs() < 1e-3);
    }

    #[test]
    fn dragon_head_save_restore_preserves_cauterized_and_severed_regrowth() {
        use crate::character::Character;
        use crate::door::{identity, DoorMovement};
        use crate::dragon::DragonHead;
        use kq8_data::characters::{AiSettings, CharacterKeys, FightSettings};

        let mv = |name: &str, rep: bool| DoorMovement {
            name: name.to_string(),
            start: 0.0,
            speed: 1.0,
            repeat: rep,
            cut_short: rep,
            play_time: 1.0,
            frame_steps: vec![identity(); 3],
            first_in_file: true,
            frame_parts: Vec::new(),
            cues: Vec::new(),
            transitions: Vec::new(),
        };
        let make_head = |name: &str, fire: &str| {
            let k = CharacterKeys::from_section(
                &kq8_data::kq_text::parse(b"[h]\nclassType=KQDragonHead\nalarmDist=6000\nattackDist=6000\nnoTurn=1\n")[0],
            )
            .unwrap();
            let mut c = Character::new(false, k.flags, 0.0, false, true, false, 1);
            c.fight = Some(crate::fight::Fight::new(FightSettings {
                type_name: name.into(),
                stats: [600, 200, 0, 25, 0],
                attack_delay: 1.0,
                ranged_weapon: None,
                projectile: None,
                fire: false,
                drops: vec![],
                attack_more: None,
                dead_dts: None,
                ided_kqs: None,
                projd_kqs: None,
                ouch_sound: None,
                normal_react_percent: None,
                special_react_anim: None,
                special_react_percent: None,
                likely_to_flee: None,
                must_flee: false,
                shoot_offsets: vec![],
                from: "test".into(),
            }));
            c.dragon_head = Some(DragonHead::new(3.0, 3000.0, Some(fire.into()), 600));
            c.ai = Some(crate::character_ai::Ai::new(AiSettings::from_keys(&k), [182_000.0, 488_910.0, 32_200.0], 0.0, false));
            AnimObject {
                player: NamedAnimPlayer::new(
                    name,
                    vec![mv("Wait", true), mv("lopt", false), mv("synge", false), mv("rebirth", false)],
                    0,
                    Placement::at([182_000.0, 488_910.0, 32_200.0]),
                ),
                script: None,
                gone: false,
                character: Some(Box::new(c)),
                translucency: None,
                boulder: None,
                lava_tile: None,
                push_tile: None,
            }
        };

        let mut a = active("", &[]);
        a.add_anims([make_head("draglhed", "draglfir.kq"), make_head("dragrhed", "dragrfir.kq")]);
        // Left head killed with Flame Sword (cauterized), right head severed with ordinary sword.
        a.world.weapon_mode = crate::weapons::WeaponMode::Hand;
        a.world.items.objects.push(crate::item::ItemObject {
            name: "fswd".into(),
            kind: crate::fight::FLAME_SWORD.into(),
            quantity: 1,
            third: 0,
            place: crate::item::Place::Carried(CONNOR.into()),
            hidden: false,
            script: None,
            do_not_point_at: false,
            added: 1,
        });
        a.world.dragon_head_dies(0, crate::fight::HitKind::Normal, 1.0);
        a.world.anims[0].character.as_deref_mut().unwrap().dragon_head.as_mut().unwrap().cut_pending = false;

        a.world.weapon_mode = crate::weapons::WeaponMode::None;
        a.world.dragon_head_dies(1, crate::fight::HitKind::Normal, 1.0);
        // Simulate save during cut_pending (before Cue 300) AND check gone_names omits both heads.
        let gone = a.world.gone_names();
        assert!(!gone.contains(&"draglhed".to_string()) && !gone.contains(&"dragrhed".to_string()), "{gone:?}");
        let saved = a.world.kept_dragon_heads();
        assert_eq!(saved.len(), 2);

        let mut b = active("", &[]);
        b.add_anims([make_head("draglhed", "draglfir.kq"), make_head("dragrhed", "dragrfir.kq")]);
        b.world.set_current_time(1.6);
        b.world.restore_dragon_heads(&saved, true, false);
        assert_eq!(b.world.dragon_cauterized_count, 1);
        assert!(b.world.dragon_cauterize_spoken);
        // Right head had cut_pending without regrow_at -> restore schedules regrowth at now + deadPause (4.6).
        let regrow = b.world.anims[1].character.as_deref().unwrap().dragon_head.as_ref().unwrap().regrow_at.unwrap();
        assert!((regrow - (b.world.now() + 3.0)).abs() < 1e-6, "regrow={regrow}");
        assert_eq!(b.world.anims[0].player.movement_name(), "synge");
        assert_eq!(b.world.anims[1].player.movement_name(), "lopt");
        // Advance past 4.6s: right head regrows!
        b.world.dragon_regrow_step(4.7);
        assert!(b.world.anims[1].character.as_deref().unwrap().dragon_head.as_ref().unwrap().rebirthing);
    }

    #[test]
    fn load_kq_dormant_reloads_after_delete_object() {
        let mut a = active("", &[]);
        a.world.sources.insert("place.cs".into(), b"loadKQ pyramid.kq\n".to_vec());
        a.world.sources.insert("take.cs".into(), b"deleteObject pyramid\n".to_vec());
        a.set_dormant([("PYRAMID.KQ".to_string(), "pyramid".to_string(), None)]);

        // First placement: loads pyramid from dormant.
        a.scripts.call("place.cs", &[], &mut a.world);
        let first_loads: Vec<_> = a
            .world
            .requests
            .iter()
            .filter(|r| matches!(r, Request::Load { name, .. } if name == "pyramid"))
            .collect();
        assert_eq!(first_loads.len(), 1);
        assert!(!a.world.is_deleted("pyramid"));
        assert_eq!(a.world.came_in_files(), vec!["pyramid.kq".to_string()]);
        a.world.requests.clear();
        a.update();

        // Player picks crystal pyramid back up: deleteObject hides pyramid.
        a.scripts.call("take.cs", &[], &mut a.world);
        assert!(a.world.is_deleted("pyramid"));
        a.world.requests.clear();
        a.update();

        // Second placement in a later event: pyramid reloads cleanly from dormant!
        a.scripts.call("place.cs", &[], &mut a.world);
        let second_loads: Vec<_> = a
            .world
            .requests
            .iter()
            .filter(|r| matches!(r, Request::Load { name, .. } if name == "pyramid"))
            .collect();
        assert_eq!(second_loads.len(), 1);
        assert!(!a.world.is_deleted("pyramid"));
        assert_eq!(a.world.came_in_files(), vec!["pyramid.kq".to_string()]);
    }

    #[test]
    fn connor_in_trap_and_remove_from_trap_q213() {
        use crate::collide::BallStack;
        use crate::trap::{TrapSettings, STICKY};
        let words = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
        let make_trap = |name: &str, trap_type: u32, inner: Option<f32>| {
            Trap::new(TrapSettings {
                name: name.into(),
                position: [0.0; 3],
                min: [-500.0, -500.0, 0.0],
                max: [500.0, 500.0, 1000.0],
                script: Some("portal.cs".into()),
                mask: 4,
                trap_type,
                inner_percent: inner,
                lookup_call: false,
                spirit_damage: None,
            })
        };
        let mut a = active("", &[]);
        a.world.sources.insert("portal.cs".into(), b"set P::Called $2 $3\n".to_vec());
        a.add_traps([
            make_trap("portalt6", STICKY, Some(0.9)),
            make_trap("gone_trap", 0, None),
        ]);
        a.world.traps[1].gone = true;
        a.world.traps[0].set_pending(vec!["Connor".into()]);

        // KQConner::inTrap: wrong arg count, missing trap, wrong case, gone trap, pending-only -> "0".
        assert_eq!(a.world.world_command(&words("KQConner::inTrap"), "t"), Some("0".into()));
        assert_eq!(a.world.world_command(&words("KQConner::inTrap a b"), "t"), Some("0".into()));
        assert_eq!(a.world.world_command(&words("KQConner::inTrap missing"), "t"), Some("0".into()));
        assert_eq!(a.world.world_command(&words("KQConner::inTrap PORTALT6"), "t"), Some("0".into()));
        assert_eq!(a.world.world_command(&words("KQConner::inTrap gone_trap"), "t"), Some("0".into()));
        assert_eq!(a.world.world_command(&words("KQConner::inTrap portalt6"), "t"), Some("0".into()));

        // KQConner::removeFromTrap: wrong arg count, missing trap, wrong case, gone trap -> "0", pending untouched.
        assert_eq!(a.world.world_command(&words("KQConner::removeFromTrap"), "t"), Some("0".into()));
        assert_eq!(a.world.world_command(&words("KQConner::removeFromTrap a b"), "t"), Some("0".into()));
        assert_eq!(a.world.world_command(&words("KQConner::removeFromTrap missing"), "t"), Some("0".into()));
        assert_eq!(a.world.world_command(&words("KQConner::removeFromTrap PORTALT6"), "t"), Some("0".into()));
        assert_eq!(a.world.world_command(&words("KQConner::removeFromTrap gone_trap"), "t"), Some("0".into()));
        assert_eq!(a.world.traps[0].pending_trapped, vec!["Connor".to_string()]);

        // While Connor is in pending_trapped and another visitor is live inside:
        // removeFromTrap removes Connor ONLY from pending_trapped without touching inside/shrunk or calling Off/Cue 302.
        a.world.traps[0].inside.push("Other".into());
        a.world.traps[0].shrunk = false;
        assert_eq!(a.world.world_command(&words("KQConner::removeFromTrap portalt6"), "t"), Some("0".into()));
        assert!(a.world.traps[0].pending_trapped.is_empty());
        assert_eq!(a.world.traps[0].inside, vec!["Other".to_string()]);
        assert!(!a.world.traps[0].shrunk);
        assert!(a.scripts.vars.get("P::Called").is_none());
        assert!(a.world.calls_out.is_empty());

        // Clearing pending_trapped unblocks normal On entry for Connor (here alone after removing Other).
        a.world.traps[0].inside.clear();
        a.world.traps[0].shrunk = true;
        let balls = BallStack::from_box([-200.0, -200.0, 0.0], [200.0, 200.0, 1300.0]);
        let v = Visitor {
            name: CONNOR,
            collision_type: CONNOR_TYPE,
            from: [0.0; 3],
            position: [0.0; 3],
            min: [-200.0, -200.0, 0.0],
            max: [200.0, 200.0, 1300.0],
            balls: &balls,
        };
        let calls = a.connor_moved(&v);
        assert_eq!(calls, vec!["portalt6 On Connor".to_string()]);
        assert_eq!(a.world.world_command(&words("KQConner::inTrap portalt6"), "t"), Some("1".into()));

        // kept_trap_visitors & apply_pending_trap_visitors round-trip (case-insensitive trap match).
        let kept = a.world.kept_trap_visitors();
        assert_eq!(kept, vec![("portalt6".to_string(), vec![CONNOR.to_string()])]);
        let mut b = active("", &[]);
        b.add_traps([make_trap("portalt6", 0, None), make_trap("gone_trap", 0, None)]);
        b.world.traps[1].gone = true;
        b.world.apply_pending_trap_visitors(&[
            ("PORTALT6".to_string(), vec![CONNOR.to_string()]),
            ("gone_trap".to_string(), vec![CONNOR.to_string()]),
        ]);
        assert_eq!(b.world.traps[0].pending_trapped, vec![CONNOR.to_string()]);
        assert!(b.world.traps[1].pending_trapped.is_empty());

        // Q208: SageGnomeEarnedTeleport syncs with map_marks.sage_gnome.
        assert_eq!(a.world.world_command(&words("setConnorFlag SageGnomeEarnedTeleport 1"), "t"), Some("0".into()));
        assert!(a.world.map_marks.sage_gnome);
        assert_eq!(a.world.world_command(&words("getConnorFlag SageGnomeEarnedTeleport"), "t"), Some("1".into()));
        assert_eq!(a.world.world_command(&words("setConnorFlag SageGnomeEarnedTeleport 0"), "t"), Some("0".into()));
        assert!(!a.world.map_marks.sage_gnome);
        assert_eq!(a.world.world_command(&words("getConnorFlag SageGnomeEarnedTeleport"), "t"), Some("0".into()));
        a.world.map_marks.sage_gnome = true;
        assert_eq!(a.world.world_command(&words("getConnorFlag SageGnomeEarnedTeleport"), "t"), Some("1".into()));
    }

    #[test]
    fn firetrap_template_and_standing_still_liquid_damage() {
        use crate::collide::BallStack;
        let words = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
        let firetrap_cs = "if test $2 == On\n  KQObject::lightOnFire $3 1\nelse if test $2 == Off\n  KQObject::lightOnFire $3 0\nendif\nendif\n";
        let mut a = active("", &[]);
        a.world.sources.insert("firetrap.cs".into(), firetrap_cs.as_bytes().to_vec());
        a.world.connor_stats = Some(crate::stats::ConnorStats { stats: Stats([40, 10, 5, 0, 0]), level: 4 });
        a.scripts.vars.set("KQWorld::PoisonTime", "5".into());
        let ts = crate::trap::TrapSettings {
            name: "firetrap".into(),
            position: [0.0; 3],
            min: [-2080.0, -340.0, 0.0],
            max: [2020.0, 250.0, 4410.0],
            script: Some("firetrap.cs".into()),
            mask: 4,
            trap_type: 0,
            inner_percent: None,
            lookup_call: false,
            spirit_damage: None,
        };
        a.world.set_templates(vec![(
            "firetrap.kq".into(),
            Template {
                name: "firetrap".into(),
                script: Some("firetrap.cs".into()),
                placement: Placement::at([0.0; 3]),
                kind: TemplateKind::Trap(Box::new(ts)),
                dithered: 0,
                class: "KQTrap".into(),
            },
        )]);

        // 1. loadKQ spawns live rotated KQTrap and records it in came_in.
        assert_eq!(a.world.world_command(&words("loadKQ firetrap.kq firetrap.0 97300 95800 5950 0 0 1.57"), "t"), Some("0".into()));
        assert_eq!(a.world.traps.len(), 1);
        assert_eq!(a.world.traps[0].settings.name, "firetrap.0");
        assert!((a.world.traps[0].settings.max[0] - 342.0).abs() < 3.0);
        assert_eq!(a.world.came_in.len(), 1);
        assert!(a.world.came_in[0].0.starts_with("firetrap.kq firetrap.0 97300 95800 5950"));

        // 2. Connor walks into firetrap.0 -> firetrap.cs On Connor -> on_fire contains "connor".
        let balls = BallStack::from_box([-200.0, -200.0, 0.0], [200.0, 200.0, 1300.0]);
        let enter = Visitor {
            name: CONNOR,
            collision_type: CONNOR_TYPE,
            from: [98000.0, 95800.0, 5950.0],
            position: [97300.0, 95800.0, 5950.0],
            min: [-200.0, -200.0, 0.0],
            max: [200.0, 200.0, 1300.0],
            balls: &balls,
        };
        a.connor_moved(&enter);
        assert!(a.world.on_fire.contains("connor"));

        // 3. Standing still on a dry floor while on fire deals Fire damage via PoisonTime and plays poison<n>.aud.
        let before = a.world.connor_stats.unwrap().stats.0[0];
        let dry_still = crate::water::LiquidSample { flags: 0, surface: 5950.0, feet: 5950.0, moved: false };
        a.connor_liquid(dry_still);
        let after = a.world.connor_stats.unwrap().stats.0[0];
        assert!(after < before, "on_fire must hurt while standing still: {before} -> {after}");
        assert!(a.world.log.iter().any(|l| l.contains("kind Fire")), "expected Fire hit log");
        assert!(a.world.log.iter().any(|l| l.contains("KQSound::play poison")), "expected poison sound log");

        // 4. Leaving firetrap.0 (sweep starting outside clears `staying`) clears on_fire and dry floor stops hurting.
        let leave_step1 = Visitor {
            name: CONNOR,
            collision_type: CONNOR_TYPE,
            from: [97300.0, 95800.0, 5950.0],
            position: [99000.0, 95800.0, 5950.0],
            min: [-200.0, -200.0, 0.0],
            max: [200.0, 200.0, 1300.0],
            balls: &balls,
        };
        a.connor_moved(&leave_step1);
        let leave_step2 = Visitor {
            name: CONNOR,
            collision_type: CONNOR_TYPE,
            from: [99000.0, 95800.0, 5950.0],
            position: [99500.0, 95800.0, 5950.0],
            min: [-200.0, -200.0, 0.0],
            max: [200.0, 200.0, 1300.0],
            balls: &balls,
        };
        a.connor_moved(&leave_step2);
        assert!(!a.world.on_fire.contains("connor"));
        let hp_after_leave = a.world.connor_stats.unwrap().stats.0[0];
        a.connor_liquid(dry_still);
        assert_eq!(a.world.connor_stats.unwrap().stats.0[0], hp_after_leave);

        // 5. Standing still in deep POISON water (not on fire) also deals damage.
        let poison_still = crate::water::LiquidSample { flags: kq8_data::envinfo::POISON, surface: 6500.0, feet: 5950.0, moved: false };
        a.connor_liquid(poison_still);
        assert!(a.world.connor_stats.unwrap().stats.0[0] < hp_after_leave, "standing still in deep poison must hurt");
    }
}
