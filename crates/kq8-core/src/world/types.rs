//! Data types and small helpers for [`super::WorldState`] and [`super::Active`].

use crate::chest::{Chest, ChestState};
use crate::collide::{pair_collides, BoxCollider, ColliderKind, Placement, CONNOR_MASK, CONNOR_TYPE};
use crate::door::{Door, DoorState};
use crate::item::Accepts;
use crate::named_anim::{NamedAnimPlayer, Request as AnimRequest, Started};
use crate::script::{looks_like_number, number_value};
use kq8_data::msg::Tuple;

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
    /// `KQObject::setUseGravity Connor 0|1` / `KQMonster::setMonUseGravity
    /// Connor 0|1` (`connor-physics.md` "Is gravity on at the start?",
    /// `characters.md` rule 8): switches Connor's mover gravity on or off.
    ConnorGravity { on: bool, at: String },
    /// `KQMonster::changeAnmFile Connor <file>` (`characters.md` rule 22,
    /// `Q214`): swaps Connor's active script `.anm` movement list without
    /// interrupting his currently playing movement.
    ConnorChangeAnmFile { file: String, at: String },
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
    /// has his movement. `set_cooldown`: false when the attacker's
    /// `specialConnorReactAnim` temporarily overrode Connor's
    /// `specialReactAnim` (`swamp-bubble.md` rule 4).
    ConnorHurt { roll_over: bool, special: Option<String>, set_cooldown: bool, at: String, terrain: bool },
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
    /// `KQMonster::changeAnmFile` override (e.g. `Some("dragqen2.anm")`),
    /// persisted so reloading restores the swapped movement list.
    pub anim_file: Option<String>,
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

pub(super) fn cue_args(data: &[String]) -> Vec<String> {
    let n = |k: usize| data.get(k).cloned().unwrap_or_else(|| "0".into());
    let mut args = vec!["Cue".to_string(), n(0), n(1)];
    if let Some(v) = data.get(2).filter(|v| !looks_like_number(v) || number_value(v) != 0.0) {
        args.push(v.clone());
    }
    args
}

/// `KQAnimPlayEvent <movement>` to an object's player (`anim-scripts.md`
/// rule 4), and its log line.
pub(super) fn anim_request(player: &mut NamedAnimPlayer, data: &[String], what: &str, from: &str) -> String {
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
pub(super) fn started_line(what: &str, s: &Started, movements: &[crate::door::DoorMovement], why: &str) -> String {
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
pub(super) struct ClickRules<'a> {
    pub(super) name: &'a str,
    pub(super) too_far_away_action: i64,
}

/// An accept list for the log.
pub(super) fn describe_accepts(a: &Accepts) -> String {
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

/// Optional click/collision-box metadata carried by an animated `loadKQ`
/// template (such as Dead City's `feather.kq` and `sclfthr.kq`;
/// `objects.md` rule 4, `clicking.md`).
#[derive(Debug, Clone)]
pub struct TemplateClick {
    pub bounds: ([f32; 3], [f32; 3]),
    pub collision_type: u32,
    pub accepts_inventory: Option<String>,
    pub accept_all_items: bool,
    pub too_far_away_action: i64,
    pub do_not_point_at: bool,
}

/// Optional gravity/mover settings for a runtime `loadKQ` still template with
/// `useGravity=1` (e.g. Dead City's `sclfthr.kq` riding `scalelt`/`scalert`).
#[derive(Debug, Clone)]
pub struct StillGravity {
    pub collision_mask: u32,
    pub keep_on_ground: i32,
    pub step_up: f32,
    pub step_down: f32,
}

#[derive(Debug, Clone)]
pub enum TemplateKind {
    /// An animated object (`KQAnimOnce`, `KQAnimObject`): its player and
    /// optional click/collision box metadata.
    Anim { player: Box<NamedAnimPlayer>, click: Option<TemplateClick> },
    /// A still model: its `BOUNDS.KQ` box, if any, collision type, and optional gravity mover.
    Still { bounds: Option<([f32; 3], [f32; 3])>, collision_type: u32, gravity: Option<StillGravity> },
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
pub(super) const RIVER_EMPTY: Tuple = Tuple { file: 2000, noun: 13, verb: 14, case: 0, seq: 1 };
pub(super) const RIVER_PART1: Tuple = Tuple { file: 2000, noun: 8, verb: 7, case: 16, seq: 1 };
pub(super) const RIVER_PART2: Tuple = Tuple { file: 2000, noun: 8, verb: 7, case: 16, seq: 2 };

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
pub(super) enum RiverStage {
    WaitingPart1,
    WaitingSpecial { special_at: f64, part2_at: f64 },
    WaitingPart2 { part2_at: f64 },
    WaitingOut,
}

#[derive(Debug, Clone)]
pub(super) struct RiverDip {
    pub(super) river: usize,
    pub(super) item_object: String,
    pub(super) is_lock: bool,
    pub(super) stage: RiverStage,
    pub(super) was_fp: bool,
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

