//! The camera that follows Connor (M2 step 2f, docs/DESIGN.md), using
//! `kq8_core::camera` (rules from docs/behaviour/camera.md). Its logic runs
//! in the fixed 15-per-second schedule right after Connor; drawing blends
//! between its last two updates. F switches to the free flying camera and
//! back.
//!
//! Keys from `MASK/Camera.sae` (F11 mode, Page Up/Down tilt, Home reset)
//! and `MASK/Connor.sae` (right mouse `MoveCamera`, Shift `ModifyDn`).
//! Mouse value = the mouse's movement as a share of the window (one window
//! width sideways, one window height forward/back; camera.md "Swinging and
//! zooming" rule 1, M3 3o-3).

use kq8_core::kq8r_settings::CameraStyle;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::prelude::*;
use kq8_core::camera::{connor_moved, follow_switch, ground_line_hit, view_angles, view_direction, wrap, Camera, Followed, Input, Mode, ViewBlockers, DEFAULT_TILT, FOLLOW_TURN_FROM};
use kq8_core::camera_flight::{Flight, Spots, View};
use kq8_core::connor_mover::GroundLookup as _;
use kq8_core::collide::{BoxCollider, BuildingCollider};

use crate::connor_view::{key_code, ConnorSim};
use crate::log::Log;
use crate::door_view::DoorSim;
use crate::load::VIEW_BLOCKING;
use crate::terrain_view::{Buildings, Fly, GroundLookup, ViewBlockerSet};
use crate::{to_bevy, Shared, UNITS_PER_METRE};

/// What blocks the view line now (camera.md "Obstacles"): the drawn
/// ground, the blocking buildings, object boxes and doors as they stand.
/// (Clicks used it too until M3 step 3g-2; they now test only clickable
/// shapes, clicking.md rules 1-8.)
pub struct Blockers<'a> {
    terrain: &'a kq8_data::Terrain,
    buildings: Vec<&'a BuildingCollider>,
    boxes: &'a [BoxCollider],
    doors: Vec<BoxCollider>,
}

impl ViewBlockers for Blockers<'_> {
    fn first_block(&self, from: [f32; 3], to: [f32; 3]) -> Option<([f32; 3], String)> {
        let dist = |p: [f32; 3]| (0..3).map(|k| (p[k] - from[k]).powi(2)).sum::<f32>();
        let surface = |x: f32, y: f32| self.terrain.height_at(x, y).map(|g| g.height);
        let mut hits: Vec<([f32; 3], String)> = Vec::new();
        if let Some(h) = ground_line_hit(&surface, self.terrain.settings.square_size(), from, to) {
            hits.push((h, "the ground".into()));
        }
        for b in &self.buildings {
            if let Some(h) = b.line_hit(from, to) {
                hits.push((h, format!("building {}", b.name)));
            }
        }
        for b in self.boxes.iter().chain(&self.doors) {
            if let Some(h) = b.line_hit(from, to) {
                hits.push((h, format!("box {}", b.name)));
            }
        }
        hits.into_iter().min_by(|a, b| dist(a.0).total_cmp(&dist(b.0)))
    }

    fn surface_hit(&self, from: [f32; 3], to: [f32; 3]) -> Option<[f32; 3]> {
        surface_line(self.terrain)(from, to)
    }
}

/// The line test against the drawn surface (camera.md "Obstacles" item 1),
/// for the height rule's deep lift (Q100 b).
pub fn surface_line(terrain: &kq8_data::Terrain) -> impl Fn([f32; 3], [f32; 3]) -> Option<[f32; 3]> + '_ {
    move |from, to| ground_line_hit(&|x, y| terrain.height_at(x, y).map(|g| g.height), terrain.settings.square_size(), from, to)
}

/// The view blockers as they stand now (doors move).
pub fn view_blockers<'a>(
    terrain: &'a kq8_data::Terrain,
    buildings: Option<&'a Buildings>,
    blockers: Option<&'a ViewBlockerSet>,
    doors: Option<&DoorSim>,
) -> Blockers<'a> {
    Blockers {
        terrain,
        buildings: match (buildings, blockers) {
            (Some(b), Some(v)) => b.0.iter().zip(&v.building_types).filter(|(_, t)| *t & VIEW_BLOCKING != 0).map(|(b, _)| b).collect(),
            (Some(b), None) => b.0.iter().collect(),
            _ => Vec::new(),
        },
        boxes: blockers.map_or(&[][..], |v| &v.boxes[..]),
        doors: doors
            .map(|d| {
                let w = &d.active.world;
                // Not while its collider is out (object-lighting.md rule 41).
                w.doors.iter().filter(|a| a.collision_type & VIEW_BLOCKING != 0 && !w.is_switched_off(&a.door.name)).filter_map(|a| a.collider()).collect()
            })
            .unwrap_or_default(),
    }
}

/// Which camera draws the view: the game camera or the free one.
#[derive(Resource)]
pub struct CameraChoice {
    pub game: bool,
}

struct Keys {
    change_mode: Option<KeyCode>,
    first_person: Option<KeyCode>,
    tilt_up: Option<KeyCode>,
    tilt_down: Option<KeyCode>,
    reset: Option<KeyCode>,
    shift: Option<KeyCode>,
    mouse: Option<MouseButton>,
}

impl GameCam {
    /// Applies Center Camera (`row 7`) and Modify Action (`row 9`) from `movekeys.kq`.
    pub fn apply_movekeys(&mut self, bytes: &[u8]) {
        let mk = kq8_core::submenus::MoveKeysFile::parse(bytes);
        if let Some(b) = mk.bindings.get(7) {
            self.keys.reset = crate::menu_view::vk_to_keycode(b.vk);
        }
        if let Some(b) = mk.bindings.get(9) {
            self.keys.shift = crate::menu_view::vk_to_keycode(b.vk);
        }
    }

    /// The flights ended since the last call (U-2).
    pub fn take_flights_ended(&mut self) -> u32 {
        std::mem::take(&mut self.flights_ended)
    }

    /// True while a `KQCamera::flyToCamLoc` flight is active.
    pub fn is_flying(&self) -> bool {
        self.flight.is_some()
    }

    /// The camera's position after the last update (game units).
    pub fn position(&self) -> [f32; 3] {
        self.cam.position
    }

    /// The camera's angles after the last update (`[tilt, roll, heading]`,
    /// matching `move KQCamera`'s `rx ry rz` convention, `camera.md`).
    pub fn angles(&self) -> [f32; 3] {
        [self.cam.view_tilt, self.view.roll, self.cam.heading]
    }

    /// Whether the camera is currently in first-person mode (`first-person.md`).
    pub fn is_first_person(&self) -> bool {
        self.cam.is_first_person()
    }

    pub fn modern_active(&self) -> bool {
        self.camera_style() == CameraStyle::Modern && self.following && self.places && self.aims
            && !self.cam.hold && self.flight.is_none() && self.around.is_none()
            && !self.is_first_person() && !self.pending.contains(&"start (stand-in)")
    }

    pub fn pick_start(&self) -> f32 {
        if self.modern_active() { self.cam.modern_pick_start } else { 0.0 }
    }

    pub fn camera_style(&self) -> CameraStyle {
        self.cam.camera_style()
    }

    /// Whether the M7 enhanced 1st-person FPS camera is enabled.
    pub fn is_enhanced_1p(&self) -> bool {
        self.cam.is_enhanced_1p()
    }

    /// Enables or disables the M7 enhanced 1st-person FPS camera.
    pub fn set_enhanced_1p(&mut self, on: bool) {
        if self.cam.is_enhanced_1p() == on {
            return;
        }
        self.cam.set_enhanced_1p(on);
        self.fps_free_cursor = false;
        self.fps_just_locked = on;
        if !on {
            self.fps_locked = false;
        }
        self.log.detail(format!(
            "camera update {}: enhanced 1st-person camera -> {} (M7 Step 3)",
            self.updates,
            onoff(on)
        ));
    }

    pub fn set_first_person_sensitivity(&mut self, percent: i32) {
        if self.first_person_sensitivity != percent {
            self.first_person_sensitivity = percent;
            self.log.detail(format!("camera sensitivity -> {percent}%"));
        }
    }

    /// True while enhanced 1P FPS cursor lock and mouse-look are currently active.
    pub fn is_fps_locked(&self) -> bool {
        self.fps_locked
    }

    /// True while enhanced 1P mode is enabled and Connor is currently in first-person view.
    pub fn is_enhanced_1p_active(&self) -> bool {
        self.cam.is_enhanced_1p() && self.cam.is_first_person() && self.following
    }

    /// Switches the third-person camera style from the current pose.
    pub fn set_camera_style(&mut self, style: CameraStyle) {
        if self.cam.camera_style() == style {
            return;
        }
        self.cam.set_camera_style(style);
        self.fps_free_cursor = false;
        self.fps_just_locked = true;
        self.mouse = Vec2::ZERO;
        self.pending.push("camera_style");
        self.log.detail(format!(
            "camera update {}: third-person camera -> {style}",
            self.updates
        ));
    }

    /// Enters first-person mode, snapping `previous = current` so there is
    /// no 1-frame camera fly between third-person and eyes (`first-person.md` 1, 2).
    pub fn enter_first_person(&mut self, connor_pos: [f32; 3], connor_yaw: f32) {
        self.cam.enter_first_person(connor_pos, connor_yaw);
        self.following = true;
        self.places = true;
        self.aims = true;
        self.view.tilt = self.cam.view_tilt;
        self.view.heading = self.cam.heading;
        self.view.roll = 0.0;
        self.roll_before = 0.0;
        self.current = (self.cam.position, self.cam.view_tilt, self.cam.heading);
        self.previous = self.current;
        self.fps_yaw = wrap(connor_yaw);
        self.fps_pitch = self.cam.fp_tilt();
        self.fps_free_cursor = false;
        self.fps_just_locked = true;
        self.last_connor = Some((connor_pos, connor_yaw));
        self.last_fp_log = None;
        let p = self.cam.position;
        self.log.detail(format!(
            "camera update {}: ENTER first-person: eye ({:.1}, {:.1}, {:.1}) connor ({:.1}, {:.1}, {:.1}) yaw {:.3} player_tilt {:+.3} heading {:.3} (first-person.md 1, 2)",
            self.updates, p[0], p[1], p[2], connor_pos[0], connor_pos[1], connor_pos[2], connor_yaw, self.cam.fp_tilt(), self.cam.heading
        ));
    }

    /// Leaves first-person mode and restores the saved third-person offset
    /// and rotation, snapping `previous = current` (`first-person.md` 1.5).
    pub fn exit_first_person(&mut self, connor_pos: [f32; 3], connor_yaw: f32) {
        let used_fallback = self.cam.exit_first_person(connor_pos, connor_yaw);
        self.cam.reset_enhanced_sync();
        self.view.tilt = self.cam.view_tilt;
        self.view.heading = self.cam.heading;
        self.view.roll = 0.0;
        self.roll_before = 0.0;
        self.current = (self.cam.position, self.cam.view_tilt, self.cam.heading);
        self.previous = self.current;
        self.last_fp_log = None;
        self.pending.push("exit_fp");
        let p = self.cam.position;
        self.log.detail(format!(
            "camera update {}: EXIT first-person: pos ({:.1}, {:.1}, {:.1}) heading {:.3} view_tilt {:+.3} tilt {:+.3} fallback={used_fallback}",
            self.updates, p[0], p[1], p[2], self.cam.heading, self.cam.view_tilt, self.cam.tilt,
        ));
    }

    /// Snapshots the camera state for saving (`KQCamera`, `savefile.md` rule 19).
    pub fn snapshot(&self, can_change_fp_mode: bool) -> kq8_core::save_game::SavedCameraState {
        kq8_core::save_game::SavedCameraState {
            position: self.cam.position,
            heading: self.cam.heading,
            view_tilt: self.cam.view_tilt,
            tilt: self.cam.tilt,
            roll: self.view.roll,
            following: self.following,
            follow_object: if self.following { Some("Connor".into()) } else { None },
            range: self.cam.range,
            mode_fixed: matches!(self.cam.mode, Mode::Fixed { .. }),
            first_person: self.cam.is_first_person(),
            can_change_fp_mode,
            hold: self.cam.hold,
            offset: [0.0; 3],
            con_head_height: self.cam.aim_height,
            cam_height1: self.cam.default_height,
            cam_height2: self.cam.alt_height,
            follow_height: self.cam.follow_height,
        }
    }

    /// Restores the saved camera pose and state directly without running a start-of-world
    /// stand-in jump behind Connor (`savefile.md` rules 19, 40).
    pub fn restore(
        &mut self,
        s: &kq8_core::save_game::SavedCameraState,
        connor_base: Option<([f32; 3], f32)>,
    ) {
        self.cam.position = s.position;
        self.cam.heading = wrap(s.heading);
        self.cam.view_tilt = s.view_tilt;
        self.cam.tilt = s.tilt;
        self.view = View {
            tilt: s.view_tilt,
            heading: self.cam.heading,
            roll: s.roll,
            locked: false,
        };
        self.roll_before = s.roll;
        self.following = s.following;
        self.places = s.following;
        self.aims = s.following;
        self.cam.range = s.range;
        self.cam.hold = s.hold;
        self.cam.aim_height = s.con_head_height;
        self.cam.default_height = s.cam_height1;
        self.cam.alt_height = s.cam_height2;
        self.cam.follow_height = s.follow_height;
        self.cam.mode = if s.mode_fixed {
            let dist = connor_base.map_or(s.range.0, |(b, _)| {
                let aim = self.cam.aim_point(b);
                ((s.position[0] - aim[0]).powi(2)
                    + (s.position[1] - aim[1]).powi(2)
                    + (s.position[2] - aim[2]).powi(2))
                .sqrt()
            });
            Mode::Fixed { distance: dist.clamp(s.range.0, s.range.1) }
        } else {
            Mode::Normal
        };
        self.cam.set_first_person_flag(s.first_person);
        self.cam.reset_loaded_view();
        self.frame_camera = None;
        self.blend_from = None;
        self.last_fp_log = None;
        self.cam.placed();
        self.current = (s.position, s.view_tilt, self.cam.heading);
        self.previous = self.current;
        self.flight = None;
        self.flight_stepped_this_tick = false;
        self.pending.clear();
        self.last_connor = connor_base;
        self.log.detail(format!(
            "camera restore: pos ({:.1}, {:.1}, {:.1}) heading {:.3} view_tilt {:+.3} tilt {:+.3} following {} hold {} fp {} can_change_fp {}",
            s.position[0], s.position[1], s.position[2], self.cam.heading, self.cam.view_tilt, self.cam.tilt, self.following, self.cam.hold, s.first_person, s.can_change_fp_mode
        ));
    }

    /// `KQCamera::setRange` from a script (M3 step 3d-3); false = refused.
    pub fn set_range(&mut self, min: f32, max: f32) -> bool {
        let old = self.cam.range;
        let ok = self.cam.set_range(min, max);
        self.log.detail(format!(
            "camera update {}: range ({:.0}, {:.0}) -> {} (script)",
            self.updates,
            old.0,
            old.1,
            if ok { format!("({min:.0}, {max:.0})") } else { "refused".into() }
        ));
        ok
    }
}

#[derive(Resource)]
pub struct GameCam {
    cam: Camera,
    /// (position, view tilt, view heading) after the last two updates.
    previous: ([f32; 3], f32, f32),
    current: ([f32; 3], f32, f32),
    /// Where the camera was before a move that is drawn gliding, not cut
    /// (the rope climb, [`GameCam::glide_look_from`]): the next tick's
    /// `previous`.
    glide_from: Option<([f32; 3], f32, f32)>,
    /// The roll at the start of this update, drawn blended to `view.roll`
    /// (G-2).
    roll_before: f32,
    keys: Keys,
    /// Mouse movement (pixels) and presses gathered between updates.
    mouse: Vec2,
    stick_look: bool,
    frame_camera: Option<bool>,
    blend_from: Option<(Transform, f32)>,
    frame_count: u32,
    frame_log_time: f32,
    /// Accumulated mouse wheel scroll notches between updates (M7 Step 2).
    scroll_zoom: f32,
    /// Live per-frame FPS yaw (Connor heading) and pitch (zero-latency mouse look, M7 Step 3).
    pub fps_yaw: f32,
    pub fps_pitch: f32,
    /// Percent of the default mouse speed for enhanced first-person look.
    first_person_sensitivity: i32,
    /// When true in enhanced 1P mode, right-click unlocked the cursor for UI/world clicks.
    pub fps_free_cursor: bool,
    /// Discards one frame of `motion.delta` immediately after locking the cursor.
    pub fps_just_locked: bool,
    /// Movement since a right press over the world with the pointer free.
    right_press: Option<f32>,
    /// True while enhanced 1P FPS cursor lock & mouse-look are active (M7 Step 3).
    pub fps_locked: bool,
    /// The button was held at the last tick (its press and release are
    /// causes for a camera update).
    mouse_was_held: bool,
    pressed_mode: bool,
    pub pressed_fp: bool,
    pressed_reset: bool,
    last_fp_log: Option<(f32, u32)>,
    updates: u64,
    log: Log,
    /// `KQCamera::follow none` (M3 3k-3, `camera.md` rule 1): `false` =
    /// the camera stays where it is.
    pub following: bool,
    /// `camera.md` "Camera flights and cuts" (M3 3m-4): the spot list,
    /// the flight under way, the view of a flight or cut (with the roll,
    /// logged, not drawn), and the "places" / "aims" switches `follow`
    /// sets.
    spots: Spots,
    flight: Option<Flight>,
    /// The flight stepped in `camera_flight_step` earlier this tick
    /// (before `door_step`), so `camera_step` preserves `previous` and
    /// does not step it a second time.
    flight_stepped_this_tick: bool,
    view: View,
    places: bool,
    aims: bool,
    /// `camera.md` "When the camera updates at all" (M3 3n-1): Connor's
    /// base and heading at the last tick (for the "Connor moved" test),
    /// causes waiting for this tick's camera update (`follow`, the start)
    /// and the scripts' `move Connor` this tick (for the log). The "turn
    /// back" switch is the camera's (`Camera::turn_back`).
    last_connor: Option<([f32; 3], f32)>,
    pending: Vec<&'static str>,
    script_moves: Vec<String>,
    /// A conversation's right button (M4 4e-5, `conversation.md` rule 14):
    /// the camera swings and zooms around this point instead of Connor;
    /// Connor's moves don't move it.
    around: Option<[f32; 3]>,
    /// `ropeandhook.md` rule 9 (Q147 c): after the rope is taken at the
    /// top, Connor's first move is not followed (once); `move_skipped`
    /// tells `rope_view` it happened (the first-person lock goes then).
    pub skip_next_move: bool,
    pub move_skipped: bool,
    /// `tile-puzzle.md` rules 7a, 13 (Q178, I-4): when the flight under
    /// way ends, follow Connor again with the hold switch set to this;
    /// `follow_due` carries it from the flight's last update to the tick.
    after_flight: Option<bool>,
    follow_due: Option<bool>,
    /// U-2 (`fighting.md` 7a, Q195): flights ended since the core was last
    /// told (each sends Cue 201 to Connor).
    flights_ended: u32,
    /// Q197 (`fighting.md` 7a): a `move KQCamera` cut occurred since the last
    /// tick; if `KQCamera::follow Connor` runs in the same tick, frame 0
    /// snaps straight to the followed spot instead of blending from the cut.
    just_cut: bool,
    /// Active `KQCamera::shake` (`camera.md`).
    shake: Option<kq8_core::camera::CameraShake>,
}

impl GameCam {
    /// `tile-puzzle.md` rule 7a (I-4): the hold switch.
    pub fn set_hold(&mut self, on: bool) -> String {
        let was = std::mem::replace(&mut self.cam.hold, on);
        let line = format!("camera update {}: hold switch {} -> {} (tile-puzzle.md rule 7a)", self.updates, onoff(was), onoff(on));
        self.log.detail(line.clone());
        line
    }

    /// `tile-puzzle.md` rule 13 (I-4): when the flight under way (or the
    /// one asked for this update) ends, follow Connor again, the hold
    /// switch then `hold`.
    pub fn follow_after_flight(&mut self, hold: bool) -> String {
        self.after_flight = Some(hold);
        let line = format!("camera update {}: when the flight ends: follow Connor again, hold switch {} (tile-puzzle.md rule 13)", self.updates, onoff(hold));
        self.log.detail(line.clone());
        line
    }

    /// The view drawn now as (tilt, heading).
    fn view_now(&self) -> (f32, f32) {
        (self.cam.view_tilt, self.cam.heading)
    }

    /// `KQCamera::follow Connor|none` (`camera.md` rule 1, "Shake and
    /// cutscene cameras"). Following Connor again starts from where the
    /// camera is: its next update pulls it in or pushes it out to the
    /// range; a view more than 0.4 rad off Connor switches the "turn back"
    /// switch on (the heading then turns back 1/3 per update), otherwise
    /// the heading goes by the four states ("Turning the view toward
    /// Connor"); the tilt is the default at once.
    pub fn follow(&mut self, connor: bool, connor_base: [f32; 3]) -> String {
        self.following = connor;
        let around = self.around.take().map_or(String::new(), |p| format!(" (no longer around ({:.0}, {:.0}, {:.0}))", p[0], p[1], p[2]));
        if !around.is_empty() {
            self.log.detail(format!("camera update {}: follow{around}", self.updates));
        }
        // Both switches follow `follow` (rule 1 of the flights); following
        // an object switches the obstacle avoidance on again.
        self.places = connor;
        self.aims = connor;
        if !connor {
            let flying = if self.flight.is_some() { "; the flight goes on without aiming" } else { "" };
            return format!("the camera stays where it is (places and aims off){flying}");
        }
        self.cam.avoid = true;
        self.cam.reset_enhanced_sync();
        let ended = match self.flight.take() {
            Some(f) => format!(" (the flight ends at update {} of {}: STAND-IN, the original adds its steps until the end, overruled by the leash)", f.k, f.n),
            None => String::new(),
        };
        let p = self.cam.position;
        let aim = Camera::aim_for(connor_base);
        let towards = view_angles(std::array::from_fn(|k| aim[k] - p[k])).1;
        let heading = self.cam.heading;
        let off = wrap(heading - towards);
        let turns = off.abs() > FOLLOW_TURN_FROM;
        self.cam.tilt = DEFAULT_TILT;
        // "When the camera updates at all" item 2: one update right after
        // the command, with the aim point counting as not moved.
        self.pending.push("follow");
        // Item 3: the "turn back" switch: on when the view is more than 0.4
        // rad off, then off when the camera is farther than the maximum (one
        // `follow` finding both leaves it off, Q100 c).
        let distance = (0..3).map(|k| (p[k] - aim[k]).powi(2)).sum::<f32>().sqrt();
        let was = self.cam.turn_back;
        self.cam.turn_back = follow_switch(was, off, distance, self.cam.range.1);
        let switch = match (was, self.cam.turn_back) {
            (false, true) => "the \"turn back\" switch goes ON: the camera updates every update until a flight ends (the original clears it no other way)".to_string(),
            (true, false) => format!("the \"turn back\" switch goes OFF (camera {distance:.1} from the aim point, farther than the maximum {:.0})", self.cam.range.1),
            (true, true) => "the \"turn back\" switch stays ON".to_string(),
            (false, false) => String::new(),
        };
        if !switch.is_empty() {
            self.log.detail(format!("camera tick {}: {switch}", self.updates));
        }
        format!(
            "the camera follows Connor again, from where it is: view heading {heading:.3}, Connor at {towards:.3} ({off:+.3} off): {}{ended}{}",
            if turns { "turns back 1/3 per update" } else { "0.4 rad or less: the heading goes by the four states" },
            if switch.is_empty() { String::new() } else { format!("; {switch}") }
        )
    }

    /// `KQCamera::follow <other> [1]` (`camera.md` "Camera flights and cuts"):
    /// switches `aims` on (and `places` unless `aim_only`), keeping `following`
    /// off so a subsequent `flyToCamLoc` aims at the flight target.
    pub fn follow_other(&mut self, name: &str, aim_only: bool) -> String {
        self.following = false;
        self.places = !aim_only;
        self.aims = true;
        let line = format!(
            "follow {name}: places {}, aims on (camera.md flights & cuts)",
            if self.places { "on" } else { "off" }
        );
        self.log.detail(format!("camera update {}: {line}", self.updates));
        line
    }

    /// `ropeandhook.md` rules 18, 20 (M6 6a-3): the camera stops following
    /// and goes to `spot`, looking straight at `aim` (no roll).
    pub fn look_from(&mut self, spot: [f32; 3], aim: [f32; 3]) -> String {
        self.skip_next_move = false;
        if self.following {
            self.follow(false, aim);
        }
        let (tilt, heading) = view_angles(std::array::from_fn(|k| aim[k] - spot[k]));
        self.move_to(0, spot, [tilt, 0.0, heading])
    }

    /// [`Self::look_from`] drawn gliding from where the camera was, between
    /// the two updates, as the following camera is (ours: a script's move
    /// is a cut; the rope climb's moves each update were drawn as cuts and
    /// stuttered, the user's report 2026-10-25). Same place and view.
    pub fn glide_look_from(&mut self, spot: [f32; 3], aim: [f32; 3]) -> String {
        let before = self.glide_from.unwrap_or(self.current);
        let line = self.look_from(spot, aim);
        self.glide_from = Some(before);
        line
    }

    /// The camera-move (right) button, if the key map gives one.
    pub fn mouse_button(&self) -> Option<MouseButton> {
        self.keys.mouse
    }

    /// `conversation.md` rule 14 (M4 4e-5): the player swings and zooms the
    /// camera around `point` (its base, as Connor's feet), not Connor;
    /// `None`: around Connor again. STAND-IN (Q126): the following
    /// camera's rules with that point in Connor's place.
    pub fn around(&mut self, point: Option<[f32; 3]>) -> String {
        self.around = point;
        self.following = true;
        self.places = true;
        self.aims = true;
        self.cam.avoid = true;
        let line = match point {
            Some(p) => format!("the camera swings around ({:.0}, {:.0}, {:.0}) (aim 1400 above), not Connor; Connor's moves don't move it (Q126 stand-in)", p[0], p[1], p[2]),
            None => "the camera follows Connor again".to_string(),
        };
        self.log.detail(format!("camera update {}: {line}", self.updates));
        line
    }

    /// `KQCamera::setHeight2 <height>` (`script-commands.md` rule 12j, Batch 7).
    pub fn set_height2(&mut self, height: f32) -> String {
        self.cam.set_height2(height);
        let line = format!("camHeight2 = {height:.1} (script-commands.md rule 12j)");
        self.log.detail(format!("camera update {}: {line}", self.updates));
        line
    }

    /// `KQCamera::setHeight <0|1>` (`script-commands.md` rule 12j, Q212):
    /// switches the saved third-person follow height and immediately runs one
    /// follow-camera update when in third person and following (respecting
    /// `hold`, and leaving `aim_height` and zoom untouched).
    ///
    /// Q212 first-person rule: when first-person camera mode is added later,
    /// `set_height` updates only the saved third-person follow height and
    /// leaves the `1,200`-unit first-person eye height untouched until
    /// returning to third person.
    pub fn set_height(&mut self, use_alt: bool, lookup: Option<&GroundLookup>) -> String {
        let (old, new) = self.cam.set_height(use_alt);
        let mut updated = "";
        if !self.cam.is_first_person() && self.following && !self.cam.hold {
            if let Some((connor_base, facing)) = self.last_connor {
                struct NoGround;
                impl kq8_core::connor_mover::GroundLookup for NoGround {
                    fn ground(&self, _: f32, _: f32) -> Option<(f32, [f32; 3])> {
                        None
                    }
                }
                let base = self.around.unwrap_or(connor_base);
                let ground: &dyn kq8_core::connor_mover::GroundLookup = match lookup {
                    Some(l) => &l.0,
                    None => &NoGround,
                };
                self.cam.update_with(Followed { base, facing }, false, &Input::default(), ground, None);
                self.current = (self.cam.position, self.cam.view_tilt, self.cam.heading);
                updated = "; ran follow update";
            }
        }
        let line = format!("follow height {old:.1} -> {new:.1} (use_alt={use_alt}; script-commands.md rule 12j){updated}");
        self.log.detail(format!("camera update {}: {line}", self.updates));
        line
    }

    /// A script's `move Connor` this tick (for the log: the camera update
    /// it causes comes after the script, in `camera_step`).
    pub fn connor_moved_by_script(&mut self, at: &str) {
        self.script_moves.push(at.to_string());
    }

    /// `KQCamera::addCamLoc` (rule 1).
    pub fn add_spot(&mut self, spot: [f32; 3], newlist: bool) -> String {
        self.spots.add(spot, newlist);
        let line = format!("spot ({:.0}, {:.0}, {:.0}) added; the list has {}", spot[0], spot[1], spot[2], self.spots.0.len());
        self.log.detail(format!("camera update {}: {line}", self.updates));
        line
    }

    /// The view a flight or cut starts from: the one drawn now, with the
    /// roll kept.
    fn start_view(&self) -> View {
        let (tilt, heading) = self.view_now();
        View { tilt, heading, roll: self.view.roll, locked: false }
    }

    /// Draws the view of a flight or cut from where the camera is; the
    /// follow camera's heading goes on from it.
    fn show_view(&mut self) {
        self.cam.placed();
        self.cam.heading = self.view.heading;
        self.cam.view_tilt = self.view.tilt;
        self.current = (self.cam.position, self.view.tilt, self.view.heading);
    }

    /// `KQCamera::flyToCamLoc` (rule 4): to the spot nearest the camera, in
    /// N updates from the next camera update on (`camera_step`). An empty
    /// list: nothing, an error ("Do not reproduce").
    pub fn fly(&mut self, aim: [f32; 3], seconds: Option<f32>, end_roll: Option<f32>) -> String {
        let Some(spot) = self.spots.nearest(self.cam.position) else {
            let line = "ERROR flyToCamLoc: no spot in the list (addCamLoc); the camera stays".to_string();
            self.log.detail(format!("camera update {}: {line}", self.updates));
            return line;
        };
        let p = self.cam.position;
        self.view = self.start_view();
        let f = Flight::new(p, self.view.roll, spot, aim, seconds, end_roll);
        self.following = false;
        self.cam.avoid = false;
        self.cam.tilt = DEFAULT_TILT;
        self.places = false;
        let line = format!(
            "flight: N = {} updates from ({:.1}, {:.1}, {:.1}) to the spot ({:.0}, {:.0}, {:.0}), step ({:.2}, {:.2}, {:.2}), roll {:.3} -> {:.3}; aiming at ({:.0}, {:.0}, {:.0}) + 1400; places off, aims {}",
            f.n, p[0], p[1], p[2], spot[0], spot[1], spot[2], f.step[0], f.step[1], f.step[2], self.view.roll, end_roll.unwrap_or(0.0), aim[0], aim[1], aim[2], if self.aims { "on" } else { "off" }
        );
        self.log.detail(format!("camera update {}: {line}", self.updates));
        self.flight = Some(f);
        line
    }

    /// `KQCamera::cutToCamLoc` (rule 3): on the nearest spot at once, then
    /// one follow update. An empty list: nothing, an error.
    pub fn cut_to(&mut self, aim: [f32; 3], roll: f32, ground: &dyn Fn(f32, f32) -> Option<f32>, surface_line: &dyn Fn([f32; 3], [f32; 3]) -> Option<[f32; 3]>) -> String {
        let Some(spot) = self.spots.nearest(self.cam.position) else {
            let line = "ERROR cutToCamLoc: no spot in the list (addCamLoc); the camera stays".to_string();
            self.log.detail(format!("camera update {}: {line}", self.updates));
            return line;
        };
        self.view = self.start_view();
        // Rule 6 (Q172): a running flight goes on from the cut's spot (its
        // count and steps kept); its last update pulls the camera onto the
        // range around the cut's aim point.
        let flying = match self.flight.as_mut() {
            Some(f) => {
                f.aim = aim;
                format!("; the flight goes on ({} of {} updates done), now aiming at the cut's point", f.k, f.n)
            }
            None => String::new(),
        };
        self.following = false;
        self.cam.avoid = false;
        self.cam.tilt = DEFAULT_TILT;
        let c = kq8_core::camera_flight::cut(spot, aim, roll, &mut self.view, self.places, self.aims, self.cam.range, ground, surface_line);
        let (p, from) = (c.position, c.pulled_from);
        self.cam.position = p;
        self.show_view();
        self.previous = self.current;
        let height = c.height.map_or(String::new(), height_note);
        let line = format!(
            "cut to the spot ({:.0}, {:.0}, {:.0}){}; at ({:.1}, {:.1}, {:.1}), view heading {:.3}, tilt {:+.3}, roll {:.3}; places {}, aims {}{height}{flying}",
            spot[0], spot[1], spot[2],
            from.map_or(String::new(), |d| format!(", pulled onto the range from {d:.1}")),
            p[0], p[1], p[2], self.view.heading, self.view.tilt, self.view.roll, self.places, self.aims
        );
        self.log.detail(format!("camera update {}: {line}", self.updates));
        line
    }

    /// One update of the flight under way (`camera_flight_step`).
    fn flight_step(&mut self, ground: &dyn Fn(f32, f32) -> Option<f32>, surface_line: &dyn Fn([f32; 3], [f32; 3]) -> Option<[f32; 3]>) {
        let Some(f) = self.flight.as_mut() else { return };
        let mut p = self.cam.position;
        let s = f.update(&mut p, &mut self.view, self.aims, self.cam.range, ground, surface_line);
        let step = f.step;
        self.cam.position = p;
        self.show_view();
        let mut line = format!(
            "camera update {}: flight {}/{}: at ({:.1}, {:.1}, {:.1}), step ({:.2}, {:.2}, {:.2}), roll {:.3}, view heading {:.3}, tilt {:+.3}{}; places {}, aims {}",
            self.updates, s.k, s.n, p[0], p[1], p[2], step[0], step[1], step[2], self.view.roll, self.view.heading, self.view.tilt,
            s.aimed.map_or(String::new(), |a| format!(" ({a})")),
            s.k >= s.n || self.places, self.aims
        );
        if s.k >= s.n {
            // Rule 4, the last update: "places" back on, pulled onto the range.
            self.places = true;
            if std::mem::take(&mut self.cam.turn_back) {
                line += "; the \"turn back\" switch goes OFF (a flight ended)";
            }
            line += &format!(
                "; last update: its last step (on the spot unless a move during the flight, rule 6), places on: {}{}; the flight is over, the camera stays here",
                s.pulled_from.map_or("within the range: stays".to_string(), |d| format!("{d:.1} from the point 1400 above the aim: pulled onto the range ({:.0}, {:.0})", self.cam.range.0, self.cam.range.1)),
                s.height.map_or(String::new(), height_note)
            );
            self.flight = None;
            self.flights_ended += 1;
            line += "; Cue 201 to Connor (fighting.md 7a)";
            if let Some(hold) = self.after_flight.take() {
                self.follow_due = Some(hold);
                line += "; Connor is followed again (tile-puzzle.md rule 13)";
            }
        }
        self.log.detail(line);
    }

    /// `handsOff 1` (`anim-scripts.md` rule 21): fixed mode (F11) goes back
    /// to normal mode; the mouse is ignored while it is on (`camera_step`).
    pub fn hands_off(&mut self) -> Option<String> {
        if let Mode::Fixed { .. } = self.cam.mode {
            self.cam.mode = Mode::Normal;
            return Some("fixed camera mode back to normal".into());
        }
        None
    }

    /// `move KQCamera <flags> x y z rx ry rz` (`camera.md` "Shake and
    /// cutscene cameras"): flags bit 1 adds the position, bit 2 adds the
    /// angles to the current view; rx = tilt, rz = heading; the camera
    /// takes that place and view at once. ry (roll) is not drawn (logged).
    pub fn move_to(&mut self, flags: u32, position: [f32; 3], turn: [f32; 3]) -> String {
        self.just_cut = true;
        let old = self.cam.position;
        let (old_tilt, old_heading) = self.view_now();
        self.cam.position = if flags & 1 != 0 { std::array::from_fn(|k| old[k] + position[k]) } else { position };
        self.cam.placed();
        let (tilt, heading) = if flags & 2 != 0 { (old_tilt + turn[0], old_heading + turn[2]) } else { (turn[0], turn[2]) };
        let dir = view_direction(tilt, heading);
        let p = self.cam.position;
        self.cam.heading = wrap(heading);
        self.cam.view_tilt = tilt;
        self.current = (p, tilt, self.cam.heading);
        self.previous = self.current;
        // A flight under way goes on from here; with "aims" on it turns
        // back to its aim at the next update (flights rule 6).
        self.view = View { tilt, heading, roll: if flags & 2 != 0 { self.view.roll + turn[1] } else { turn[1] }, locked: false };
        self.roll_before = self.view.roll;
        let roll = if turn[1] != 0.0 { format!("; roll {:.3}", self.view.roll) } else { String::new() };
        // While following (camera.md "`move KQCamera` while following"):
        // this place and view stand until the next camera update; its
        // heading then goes by the four states, from this one.
        let held = if self.following && self.flight.is_none() {
            "; still following: stays until the next camera update (tilt set at once, heading by the four states from here)"
        } else {
            ""
        };
        let line = format!(
            "camera moved from ({:.0}, {:.0}, {:.0}) to ({:.0}, {:.0}, {:.0}), view tilt {tilt:.3}, heading {heading:.3} (looks along ({:.3}, {:.3}, {:.3})){roll}{held}",
            old[0], old[1], old[2], p[0], p[1], p[2], dir[0], dir[1], dir[2]
        );
        self.log.detail(format!("camera update {}: {line}", self.updates));
        line
    }

    /// `KQCamera::shake <seconds> <xMax> <xPeriod> <zMax> <zPeriod>` (`camera.md`).
    pub fn start_shake(&mut self, seconds: f32, x_max: f32, x_period: f32, z_max: f32, z_period: f32) -> String {
        self.shake = Some(kq8_core::camera::CameraShake::new(seconds, x_max, x_period, z_max, z_period));
        let line = format!("shake {seconds} s (xMax {x_max}, xPeriod {x_period}, zMax {z_max}, zPeriod {z_period}) (camera.md)");
        self.log.detail(format!("camera update {}: {line}", self.updates));
        line
    }
}

/// The height rule on a flight's last update or a cut (Q97: the aim point
/// counts as not moved), for the log.
fn height_note((h, ground): (kq8_core::camera::HeightStep, Option<f32>)) -> String {
    format!(
        "; height rule, aim not moved (Q97): {} (z before it {:.1}; wanted {:.1}; the floor-grid ground here {}{})",
        h.words(),
        h.before,
        h.wanted,
        ground.map_or("none".to_string(), |g| format!("{g:.1}, + 1400 = {:.1}", g + kq8_core::camera::MIN_HEIGHT)),
        match h.then {
            kq8_core::camera::HeightThen::Kept if h.before > h.wanted => format!(", {:.1} above the wanted height: kept", h.before - h.wanted),
            kq8_core::camera::HeightThen::Kept => format!(", {:.1} under the wanted height: kept", h.wanted - h.before),
            _ => String::new(),
        }
    )
}

/// Makes the game camera. `start`: where the world script put `KQCamera`
/// (Q27 d), else behind Connor.
pub fn make(
    connor_at: [f32; 3],
    heading: f32,
    start: Option<[f32; 3]>,
    camera_keys: &[kq8_data::action_map::Binding],
    connor_keys: &[kq8_data::action_map::Binding],
    main_log: &mut Log,
) -> Option<GameCam> {
    use kq8_data::action_map::key_for;
    let position = start.unwrap_or_else(|| {
        let forward = [heading.sin(), -heading.cos()];
        [connor_at[0] - forward[0] * 3000.0, connor_at[1] - forward[1] * 3000.0, connor_at[2] + 1400.0]
    });
    let key = |list: &[kq8_data::action_map::Binding], action: &str, value: f32| key_for(list, action, value).and_then(key_code);
    let mouse = connor_keys
        .iter()
        .find(|b| b.press && b.device == "MOU" && b.action.eq_ignore_ascii_case("MoveCamera"))
        .and_then(|b| match b.key.split_whitespace().next() {
            Some("r") => Some(MouseButton::Right),
            Some("l") => Some(MouseButton::Left),
            _ => None,
        });
    let mut keys = Keys {
        change_mode: key(camera_keys, "CameraChangeMode", 0.0),
        first_person: key(connor_keys, "CameraFirstPerson", 0.0)
            .or_else(|| key(camera_keys, "CameraFirstPerson", 0.0))
            .or(Some(KeyCode::F2)),
        tilt_up: key(camera_keys, "RotateX", 0.05),
        tilt_down: key(camera_keys, "RotateX", -0.05),
        reset: key(camera_keys, "ResetX", 0.0),
        shift: key(connor_keys, "ModifyDn", 0.0),
        mouse,
    };
    if let Ok(bytes) = std::fs::read(crate::menu_view::user_config_path("movekeys.kq")) {
        let mk = kq8_core::submenus::MoveKeysFile::parse(&bytes);
        if let Some(b) = mk.bindings.get(7) {
            keys.reset = crate::menu_view::vk_to_keycode(b.vk);
        }
        if let Some(b) = mk.bindings.get(9) {
            keys.shift = crate::menu_view::vk_to_keycode(b.vk);
        }
    }
    main_log.summary(format!(
        "camera: starts at ({:.0}, {:.0}, {:.0}) ({}); keys: mode {:?}, tilt up {:?}, tilt down {:?}, reset {:?}, modifier {:?}, mouse {:?}",
        position[0],
        position[1],
        position[2],
        if start.is_some() { "the world script's KQCamera" } else { "behind Connor" },
        keys.change_mode,
        keys.tilt_up,
        keys.tilt_down,
        keys.reset,
        keys.shift,
        keys.mouse
    ));
    let log = match Log::create("camera") {
        Ok(l) => l,
        Err(e) => {
            main_log.summary(format!("camera: cannot create camera.log: {e}"));
            return None;
        }
    };
    let mut cam = Camera::new(position);
    cam.look_at(Camera::aim_for(connor_at));
    let mut g = GameCam {
        previous: (position, cam.view_tilt, cam.heading),
        current: (position, cam.view_tilt, cam.heading),
        glide_from: None,
        roll_before: 0.0,
        cam,
        keys,
        mouse: Vec2::ZERO,
        stick_look: false,
        frame_camera: None,
        blend_from: None,
        frame_count: 0,
        frame_log_time: 0.0,
        scroll_zoom: 0.0,
        fps_yaw: heading,
        fps_pitch: kq8_core::camera::FP_ENTRY_TILT,
        first_person_sensitivity: kq8_core::kq8r_settings::DEFAULT_FIRST_PERSON_SENSITIVITY,
        fps_free_cursor: false,
        fps_just_locked: false,
        right_press: None,
        fps_locked: false,
        mouse_was_held: false,
        pressed_mode: false,
        pressed_fp: false,
        pressed_reset: false,
        last_fp_log: None,
        updates: 0,
        log,
        following: true,
        spots: Spots::default(),
        flight: None,
        flight_stepped_this_tick: false,
        view: View { tilt: DEFAULT_TILT, heading: 0.0, roll: 0.0, locked: false },
        places: true,
        aims: true,
        last_connor: None,
        // STAND-IN (Q27 d): Daventry's start-up script has `KQCamera::follow
        // none`; how the original's camera starts following was not traced.
        // One update on the first tick, as before 3n-1.
        pending: vec!["start (stand-in)"],
        script_moves: Vec::new(),
        around: None,
        skip_next_move: false,
        move_skipped: false,
        after_flight: None,
        flights_ended: 0,
        follow_due: None,
        just_cut: false,
        shake: None,
    };
    g.log.detail("update x y z distance_to_aim terrain_below height_above_terrain tilt mode range_min range_max | connor_moving blocked_by hit swing_step swing_left pulled_in inside_building | causes (one line per camera update; a tick without one has no line) | height_step aim_moved_sum wanted start_z before_z | heading_state_before->after error turn left [mouse_offset] [switched] heading view_tilt | centre_line_at_connor (height above his feet where the view's centre line passes him; his box is 1,300 tall)");
    Some(g)
}

/// Gathers mouse movement and key presses between updates; F switches
/// between the game camera and the free one.
// A Bevy system gets everything it uses as arguments; splitting it up
// would not make it clearer.
#[allow(clippy::too_many_arguments)]
pub fn camera_input(
    keys: Res<ButtonInput<KeyCode>>,
    mut buttons: ResMut<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    game: Option<ResMut<GameCam>>,
    mut choice: ResMut<CameraChoice>,
    mut fly: ResMut<Fly>,
    camera: Query<&Transform, With<Camera3d>>,
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    shared: Res<Shared>,
    map_drag: Res<crate::gui_view::MapDrag>,
    cover: Res<crate::gui_view::GuiCover>,
    gui: Option<Res<crate::gui_view::Gui>>,
    mut key_at: ResMut<crate::gui_view::KeyAt>,
    debug_menu: Res<crate::debug_menu::DebugMenu>,
    (mut sim, pad): (Option<ResMut<ConnorSim>>, Option<Res<crate::gamepad_input::Pad>>),
) {
    let Some(mut game) = game else { return };
    let test_f5 = sim.as_deref().and_then(|c| {
        key_at.0.iter().position(|(name, n)| c.updates >= *n && name.eq_ignore_ascii_case("f5"))
    });
    if let Some(index) = test_f5 {
        key_at.0.remove(index);
    }
    if keys.just_pressed(KeyCode::F5) || test_f5.is_some() {
        choice.game = !choice.game;
        if !choice.game {
            if let Some(connor) = sim.as_deref_mut() {
                connor.stop_for_free_camera();
            }
            // The free camera starts where the game camera was looking.
            if let Ok(t) = camera.single() {
                let (yaw, pitch, _) = t.rotation.to_euler(EulerRot::YXZ);
                fly.yaw = yaw;
                fly.pitch = pitch;
            }
        }
        shared.log.lock().unwrap().summary(format!("camera: {}", if choice.game { "game camera (follows Connor)" } else { "free flying camera" }));
    }
    if !choice.game {
        return;
    }
    let modern = game.modern_active();
    let sensitivity = game.first_person_sensitivity as f32 / 100.0;
    let look = pad.as_deref().map_or(Vec2::ZERO, |p| p.look) * sensitivity;
    if !modern || !game.fps_free_cursor || !windows.single().is_ok_and(|w| w.focused)
        || !gui.as_deref().is_some_and(|g| g.allows_fps_lock()) {
        game.right_press = None;
    }
    let enhanced_1p_live = (game.is_enhanced_1p_active() || modern)
        && !debug_menu.open
        && map_drag.0.is_none()
        && sim.as_deref().is_some_and(|s| !s.hands_off);
    if enhanced_1p_live {
        // The bar has already consumed its key this frame. A controller
        // toggling the bar keeps its crosshair and virtual pointer.
        if modern && !pad.as_deref().is_some_and(|p| p.active) {
            if let Some(g) = gui.as_deref().filter(|g| g.bar_key_pressed(&keys)) {
                game.fps_free_cursor = g.panels.bottom_shown();
            }
        }
        let panel = windows.single().ok().and_then(|w| cover.panel_at(w, game.fps_locked));
        let right = MouseButton::Right;
        // Preserve right-click toggling. A drag with the free pointer
        // turns the view without grabbing it on release.
        let toggle = if modern {
            if buttons.just_pressed(right) && game.fps_free_cursor && panel.is_none() {
                game.right_press = Some(0.0);
            }
            if let Some(distance) = &mut game.right_press {
                *distance += motion.delta.length();
            }
            let tap = buttons.just_released(right) && game.right_press.take().is_some_and(|d| d < 3.0);
            keys.just_pressed(KeyCode::KeyZ) || buttons.just_pressed(MouseButton::Middle)
                || tap || (!game.fps_free_cursor && buttons.just_pressed(right))
        } else { buttons.just_pressed(right) };
        if toggle && gui.as_deref().is_some_and(|g| g.allows_fps_lock()) {
            game.right_press = None;
            if let Some(panel) = panel.filter(|_| !modern || buttons.just_released(right)) {
                game.log.detail(format!("FPS cursor stays free: right click on {panel}"));
            } else {
                game.fps_free_cursor = !game.fps_free_cursor;
                if !game.fps_free_cursor {
                    game.fps_just_locked = true;
                }
                // Presses in the same frame as a cursor handoff have no
                // settled cursor position to use for a world click.
                buttons.clear_just_pressed(MouseButton::Left);
            }
        }
        if game.fps_locked && !game.fps_free_cursor {
            if std::mem::take(&mut game.fps_just_locked) {
                // Skip one frame of motion delta after re-locking to prevent any jump.
            } else if modern {
                if let Ok(w) = windows.single() {
                    game.mouse += motion.delta * sensitivity / w.height().max(1.0);
                }
            } else if motion.delta != Vec2::ZERO || look != Vec2::ZERO {
                let sens = kq8_core::camera::ENHANCED_FP_MOUSE_SENS
                    * (game.first_person_sensitivity as f32 / 100.0);
                game.fps_yaw = wrap(game.fps_yaw - motion.delta.x * sens - look.x);
                game.fps_pitch = (game.fps_pitch - motion.delta.y * sens - look.y)
                    .clamp(kq8_core::camera::ENHANCED_FP_PITCH_MIN, kq8_core::camera::ENHANCED_FP_PITCH_MAX);
                let pitch = game.fps_pitch;
                game.cam.set_fp_tilt(pitch);
                if let Some(s) = sim.as_deref_mut() {
                    if s.walker.mode == kq8_core::connor::Mode::Free {
                        s.set_fps_heading(game.fps_yaw);
                    }
                }
            }
        } else if modern && game.fps_free_cursor && game.right_press.is_some_and(|d| d >= 3.0) && buttons.pressed(right)
            && gui.as_deref().is_some_and(|g| g.allows_fps_lock()) {
            if let Ok(w) = windows.single() {
                if w.focused && panel.is_none() {
                    game.mouse += motion.delta * sensitivity / w.height().max(1.0);
                }
            }
        } else if let Some(s) = sim.as_deref() {
            game.fps_yaw = wrap(s.walker.heading);
            game.fps_pitch = game.cam.fp_tilt();
        }
    } else if let Some(s) = sim.as_deref() {
        game.fps_yaw = wrap(s.walker.heading);
        game.fps_pitch = game.cam.fp_tilt();
    }
    // The mouse's own movement (not the cursor's place, so a drag doesn't
    // stop at the window's edge: our method) as a share of the window.
    // M6 6d-4: not while a drag that started on the magic map runs.
    if !debug_menu.open && map_drag.0.is_none() && (!enhanced_1p_live || modern) {
        if let (true, Ok(w)) = (!modern && game.keys.mouse.is_some_and(|b| buttons.pressed(b)), windows.single()) {
            if w.width() > 0.0 && w.height() > 0.0 {
                let gain = if game.camera_style() == CameraStyle::Enhanced { sensitivity } else { 1.0 };
                game.mouse += motion.delta * gain / Vec2::new(w.width(), w.height());
            }
        }
        let dy = match scroll.unit {
            MouseScrollUnit::Line => scroll.delta.y,
            MouseScrollUnit::Pixel => scroll.delta.y / 48.0,
        };
        if dy != 0.0 {
            if game.camera_style() != CameraStyle::Modern {
                game.scroll_zoom += dy;
            } else if modern && gui.as_deref().is_some_and(|g| g.allows_fps_lock())
                && !pad.as_deref().is_some_and(|p| p.inventory.is_some())
                && windows.single().is_ok_and(|w| w.focused && cover.panel_at(w, game.fps_locked).is_none()) {
                game.scroll_zoom += dy.clamp(-5.0, 5.0);
            }
        }
    }
    if look != Vec2::ZERO && game.is_first_person() && !game.is_enhanced_1p_active() {
        if let Some(s) = sim.as_deref_mut().filter(|s| s.walker.mode == kq8_core::connor::Mode::Free) {
            s.set_fps_heading(wrap(s.walker.heading - look.x));
            let tilt = game.cam.fp_tilt() - look.y;
            game.cam.set_fp_tilt(tilt.clamp(kq8_core::camera::FP_TILT_MIN, kq8_core::camera::FP_TILT_MAX));
        }
    } else if look != Vec2::ZERO && !game.is_first_person() {
        game.stick_look = true;
        use kq8_core::camera::{ENHANCED_YAW_PER_UNIT, ENHANCED_PITCH_PER_UNIT};
        game.mouse += if modern {
            look / kq8_core::orbit_camera::LOOK_PER_WINDOW
        } else {
            look / Vec2::new(ENHANCED_YAW_PER_UNIT, ENHANCED_PITCH_PER_UNIT)
        };
    }
    if game.keys.change_mode.is_some_and(|k| keys.just_pressed(k)) {
        game.pressed_mode = true;
    }
    if game.keys.first_person.is_some_and(|k| keys.just_pressed(k)) {
        game.pressed_fp = true;
    }
    if game.keys.reset.is_some_and(|k| keys.just_pressed(k)) {
        game.pressed_reset = true;
    }
}

/// Runs a non-following camera flight before `door_step` so that a
/// script's `move KQCamera` in `EndLoop` on the flight's final tick
/// (e.g. IceWorld `DragQeen.cs` `EndLoop cdsc10`) is not overwritten by
/// the flight's last update (`camera.md` rule 4, 7).
pub fn camera_flight_step(game: Option<ResMut<GameCam>>, lookup: Option<Res<GroundLookup>>) {
    let (Some(mut game), Some(lookup)) = (game, lookup) else { return };
    let g = &mut *game;
    if g.following || g.flight.is_none() {
        return;
    }
    g.previous = g.current;
    let ground = |x: f32, y: f32| lookup.0.ground(x, y).map(|h| h.0);
    g.flight_step(&ground, &surface_line(&lookup.0));
    g.flight_stepped_this_tick = true;
}

/// One camera update, right after Connor's (fixed 15 per second).
#[allow(clippy::too_many_arguments)]
pub fn camera_step(
    pad: Option<Res<crate::gamepad_input::Pad>>,
    game: Option<ResMut<GameCam>>,
    sim: Option<Res<ConnorSim>>,
    lookup: Option<Res<GroundLookup>>,
    buildings: Option<Res<Buildings>>,
    blockers: Option<Res<ViewBlockerSet>>,
    doors: Option<Res<DoorSim>>,
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    choice: Res<CameraChoice>,
    shared: Res<Shared>,
) {
    let (Some(mut game), Some(sim), Some(lookup)) = (game, sim, lookup) else { return };
    let g = &mut *game;
    g.updates += 1;
    g.roll_before = g.view.roll;
    let cut_follow = std::mem::take(&mut g.just_cut) && g.pending.contains(&"follow");
    let snap_follow = (cut_follow || g.pending.contains(&"exit_fp")) && g.glide_from.is_none() && g.following;
    let flight_stepped = std::mem::take(&mut g.flight_stepped_this_tick);
    // A gliding move since the last tick (the rope climb) is drawn from
    // where the camera was before it.
    if let Some(from) = g.glide_from.take() {
        let (a, b) = (from.0, g.current.0);
        g.log.detail(format!("camera tick {}: drawn gliding from ({:.0}, {:.0}, {:.0}) to ({:.0}, {:.0}, {:.0}) over this update (the rope climb; ours)", g.updates, a[0], a[1], a[2], b[0], b[1], b[2]));
        g.previous = from;
    } else if !flight_stepped {
        g.previous = g.current;
    }
    // "Connor moved" (camera.md "When the camera updates at all" item 1):
    // his position or facing changed since the last tick. Our camera runs
    // after Connor's update and this tick's scripts, so the update it
    // causes comes after a trap's `move KQCamera` (the note's queue).
    let now = (sim.mover.position, sim.walker.heading);
    let prev_connor = g.last_connor;
    // M4 4e-5: around a conversation partner, Connor's moves don't count.
    let mut moved = prev_connor.is_some_and(|l| connor_moved(l, now)) && g.around.is_none();
    g.last_connor = Some(now);
    // ropeandhook.md rule 9 (Q147 c): the first move after the rope was
    // taken at the top is not followed; the flag goes.
    if moved && g.following && std::mem::take(&mut g.skip_next_move) {
        moved = false;
        g.move_skipped = true;
        g.log.detail(format!("camera tick {}: Connor's first move since the rope was taken at the top: not followed, the camera stays (ropeandhook.md rule 9); the flag is cleared", g.updates));
    }
    let script_moves = std::mem::take(&mut g.script_moves);
    let scroll_zoom = std::mem::take(&mut g.scroll_zoom);
    let shake_step = g.shake.as_mut().map(|s| s.step());
    if matches!(shake_step, Some(kq8_core::camera::ShakeStep::Ended)) {
        g.shake = None;
    }
    // `KQCamera::follow none` (camera.md rule 1): it stays where it is,
    // unless a flight is under way (M3 3m-4).
    if !g.following {
        g.mouse = Vec2::ZERO;
        g.pending.clear();
        match shake_step {
            Some(kq8_core::camera::ShakeStep::Active { pitch, yaw }) => {
                g.cam.view_tilt += pitch;
                g.cam.heading = wrap(g.cam.heading + yaw);
                g.view.tilt = g.cam.view_tilt;
                g.view.heading = g.cam.heading;
                g.current = (g.cam.position, g.cam.view_tilt, g.cam.heading);
                g.log.detail(format!("camera tick {}: shake fixed pitch {:+.4}, yaw {:+.4} -> view_tilt {:.4}, heading {:.4}", g.updates, pitch, yaw, g.cam.view_tilt, g.cam.heading));
            }
            Some(kq8_core::camera::ShakeStep::Ended) => {
                g.log.detail(format!("camera tick {}: shake ended (fixed mode: view kept)", g.updates));
            }
            None => {}
        }
        if let Some(hold) = g.follow_due.take() {
            g.follow(true, sim.mover.position);
            g.set_hold(hold);
        }
        return;
    }
    // One range for walking and running: the user saw no difference in
    // the original (Q27 e), so the run switch does not change it.
    let held = |k: Option<KeyCode>| choice.game && k.is_some_and(|k| keys.pressed(k));
    // handsOff (anim-scripts.md rule 21): the mouse-look button does
    // nothing; the camera's own keys still work.
    let input = Input {
        mouse_held: choice.game && !sim.hands_off && (g.stick_look || (g.modern_active() && g.mouse != Vec2::ZERO)
            || (!g.modern_active() && g.keys.mouse.is_some_and(|b| buttons.pressed(b)))),
        // Directions checked by eye by the user against the original
        // (2026-10-11): mouse left swings the camera left, mouse down
        // (towards you; screen y grows downwards) zooms in.
        mouse_x: -g.mouse.x,
        mouse_forward: g.mouse.y,
        mouse_scroll: if choice.game && !sim.hands_off { scroll_zoom } else { 0.0 },
        fps_pitch_delta: 0.0,
        shift: held(g.keys.shift),
        tilt_keys: i8::from(held(g.keys.tilt_up)) - i8::from(held(g.keys.tilt_down)),
        reset_tilt: g.pressed_reset,
        change_mode: g.pressed_mode,
        suspend_orbit_trailing: !choice.game || sim.hands_off || !script_moves.is_empty()
            || (g.camera_style() == CameraStyle::Modern && !g.modern_active())
            || (g.camera_style() == CameraStyle::Enhanced && pad.as_deref().is_some_and(|p| p.walk.is_some())),
    };
    g.mouse = Vec2::ZERO;
    g.stick_look = false;
    g.pressed_mode = false;
    g.pressed_reset = false;
    // FP-4 (first-person.md 1, 2, 4): eye placement, slope tilt, FP controls.
    if g.cam.is_first_person() {
        let moved_xy = prev_connor.map_or(0.0, |(p, _)| (now.0[0] - p[0]).abs() + (now.0[1] - p[1]).abs());
        let fp = g.cam.update_first_person(
            sim.mover.position,
            sim.walker.heading,
            sim.mover.on_ground,
            sim.ground_normal,
            &input,
            moved_xy,
        );
        g.view.roll = 0.0;
        if let Some(s) = shake_step {
            let (pitch, roll, yaw) = kq8_core::camera::CameraShake::first_person_angles(s);
            if matches!(s, kq8_core::camera::ShakeStep::Ended) {
                g.cam.shaking = false;
            } else {
                g.cam.shaking = true;
            }
            g.cam.view_tilt = pitch;
            g.cam.heading = wrap(sim.walker.heading + yaw);
            g.view.roll = roll;
        }
        g.view.tilt = g.cam.view_tilt;
        g.view.heading = g.cam.heading;
        g.current = (g.cam.position, g.cam.view_tilt, g.cam.heading);
        let changed = g.last_fp_log.is_none_or(|(sl, og)| (fp.slope_tilt - sl).abs() > 0.005 || fp.off_ground != og);
        if g.updates.is_multiple_of(15) || changed || shake_step.is_some() {
            g.last_fp_log = Some((fp.slope_tilt, fp.off_ground));
            g.log.detail(format!(
                "camera update {} [FP]: eye ({:.1}, {:.1}, {:.1}) connor ({:.1}, {:.1}, {:.1}) yaw {:.3} player_tilt {:+.3} slope_tilt {:+.3} eff_pitch {:+.3} off_ground {}",
                g.updates,
                fp.eye_pos[0], fp.eye_pos[1], fp.eye_pos[2],
                sim.mover.position[0], sim.mover.position[1], sim.mover.position[2],
                sim.walker.heading,
                fp.player_tilt,
                fp.slope_tilt,
                g.cam.view_tilt,
                fp.off_ground,
            ));
        }
        return;
    }
    // Ticks without a "moved" message (Connor is moving, the previous aim
    // point), then the causes of a camera update this tick.
    let base = g.around.unwrap_or(sim.mover.position);
    if g.cam.tick(moved, base, input.mouse_held) {
        g.log.detail(format!("camera tick {}: 3 updates without \"Connor moved\": still; the previous aim point reset to where he stands", g.updates));
    }
    let mut causes: Vec<String> = Vec::new();
    if moved {
        causes.push(if script_moves.is_empty() { "moved".into() } else { "moved(script)".into() });
    }
    if !script_moves.is_empty() {
        g.log.detail(format!(
            "camera tick {}: script's move Connor ({}): {}",
            g.updates,
            script_moves.join("; "),
            if moved { "\"Connor moved\" after the script: one camera update below, from where the script left the camera" } else { "changed nothing: no message" }
        ));
    }
    let pending = std::mem::take(&mut g.pending);
    if pending.contains(&"start (stand-in)") {
        // Part of the start stand-in (Q27 d): the view starts looking
        // straight at Connor where he is now (`--at` puts him there after
        // the camera was made).
        g.cam.look_at(Camera::aim_for(base));
    }
    if !pending.is_empty() {
        // `follow` (and our start): the aim point counts as not moved.
        g.cam.not_moved(base);
        causes.extend(pending.iter().map(|c| c.replace(' ', "_")));
    }
    if cut_follow && snap_follow {
        causes.push("snap_after_cut".into());
    }
    if g.cam.turn_back {
        causes.push("turn_back".into());
    }
    match shake_step {
        Some(kq8_core::camera::ShakeStep::Active { pitch, yaw }) => {
            g.cam.shaking = true;
            g.cam.tilt = kq8_core::camera::DEFAULT_TILT + pitch;
            g.cam.shake_yaw = yaw;
            causes.push("shake".into());
        }
        Some(kq8_core::camera::ShakeStep::Ended) => {
            g.cam.shaking = false;
            g.cam.tilt = kq8_core::camera::DEFAULT_TILT;
            g.cam.shake_yaw = 0.0;
            causes.push("shake_end".into());
        }
        None => {}
    }
    // Item 5: a mouse movement during a drag runs an update at once (one
    // per game update here, with the movement since the last); holding the
    // button still is no cause by itself.
    let mouse_moved = input.mouse_held && (input.mouse_x != 0.0 || input.mouse_forward != 0.0);
    // Pressing or letting go of the button also runs one (M3 3o-7: holding
    // it locks the view at Connor's present spot on screen, letting go
    // lets him drift; the user's check).
    let pressed_or_released = std::mem::replace(&mut g.mouse_was_held, input.mouse_held) != input.mouse_held;
    if mouse_moved || pressed_or_released || input.tilt_keys != 0 || input.reset_tilt || input.change_mode {
        causes.push("player".into());
    }
    if input.mouse_scroll != 0.0 {
        causes.push("scroll".into());
    }
    if g.cam.enhanced_3p_needs_update() {
        causes.push("enhanced_3p".into());
    }
    if causes.is_empty() {
        return;
    }
    // The view blockers as they stand now (doors move).
    let view = view_blockers(&lookup.0, buildings.as_deref(), blockers.as_deref(), doors.as_deref());
    let report = g.cam.update_with(Followed { base, facing: sim.walker.heading }, moved, &input, &lookup.0, Some(&view));
    // Check from the numbers: is the camera inside a building's solid?
    let inside: Vec<&str> = view.buildings.iter().filter(|b| b.solid_at(g.cam.position)).map(|b| b.name.as_str()).collect();
    g.current = (g.cam.position, g.cam.view_tilt, g.cam.heading);
    if snap_follow {
        // Draw the adjusted view on frame 0 after a cut (Q197) or FP exit.
        g.previous = g.current;
    }
    let p = g.cam.position;
    let line = format!(
        "{} {:.1} {:.1} {:.1} {:.1} {} {} {:.3} {} {} {} | {} {} {} {} {} {} {} | {} | {} | {} {:.3} {:+.3} | {}",
        g.updates,
        p[0],
        p[1],
        p[2],
        report.distance,
        report.terrain_below.map_or("none".into(), |t| format!("{t:.1}")),
        report.terrain_below.map_or("none".into(), |t| format!("{:.1}", p[2] - t)),
        g.cam.tilt,
        match g.cam.mode {
            Mode::Normal => "normal".to_string(),
            Mode::Fixed { distance } => format!("fixed({distance:.0})"),
        },
        g.cam.range.0,
        g.cam.range.1,
        report.moving,
        report.blocked.as_ref().map_or("-".to_string(), |(_, w)| w.replace(' ', "_")),
        report.blocked.as_ref().map_or("-".to_string(), |(h, _)| format!("({:.0},{:.0},{:.0})", h[0], h[1], h[2])),
        report.swing.map_or("-".to_string(), |(s, _)| format!("{s:.3}")),
        report.swing.map_or("-".to_string(), |(_, l)| format!("{l:.3}")),
        report.pulled_in.map_or("-".to_string(), |d| format!("{d:.1}")),
        if inside.is_empty() { "-".to_string() } else { inside.join(",") },
        causes.join(","),
        report.height.map_or("-".to_string(), |h| format!("{} {:.1} {:.1} {:.1} {:.1}", h.words(), h.sum, h.wanted, h.start, h.before)),
        report.heading.map_or("-".to_string(), |h| h.words()),
        g.cam.heading,
        g.cam.view_tilt,
        kq8_core::camera::centre_line_height(p, g.cam.view_tilt, g.cam.heading, base).map_or("-".to_string(), |h| format!("{h:.0}"))
    );
    g.log.detail(line);
    if !report.events.is_empty() {
        let mut main = shared.log.lock().unwrap();
        for e in report.events {
            main.detail(format!("camera update {}: {e}", g.updates));
        }
    }
}

/// Draws the view from the game camera, blended between its last two
/// updates: from its position, along its view heading and tilt.
pub fn camera_draw(
    game: Option<ResMut<GameCam>>,
    sim: Option<Res<ConnorSim>>,
    lookup: Option<Res<GroundLookup>>,
    buildings: Option<Res<Buildings>>,
    blockers: Option<Res<ViewBlockerSet>>,
    doors: Option<Res<DoorSim>>,
    time: Res<Time>,
    choice: Res<CameraChoice>,
    fixed: Res<Time<Fixed>>,
    mut camera: Query<&mut Transform, With<Camera3d>>,
) {
    let Some(mut game) = game else { return };
    let game = &mut *game;
    if !choice.game {
        game.frame_camera = Some(false);
        game.blend_from = None;
        return;
    }
    let Ok(mut t) = camera.single_mut() else { return };
    let a = fixed.overstep_fraction();
    let modern = game.modern_active()
        && sim.as_deref().is_some_and(|s| !s.hands_off) && lookup.is_some();
    let previous = game.frame_camera.replace(modern);
    if game.camera_style() == CameraStyle::Modern && previous != Some(modern) {
        game.log.detail(format!("Modern driving={modern} tick={} hold={} following={} hands_off={}",
            game.updates, game.cam.hold, game.following, sim.as_deref().is_some_and(|s| s.hands_off)));
    }
    if modern {
        // Adapted from ksavila/KQ8-REA 03bd0512. Start a world directly at
        // its saved view, but glide back from a different active camera.
        if previous == Some(false) { game.blend_from = Some((*t, 0.0)); }
        let sim = sim.as_deref().unwrap();
        let terrain = &lookup.as_deref().unwrap().0;
        let view = view_blockers(terrain, buildings.as_deref(), blockers.as_deref(), doors.as_deref());
        let input = Input {
            mouse_held: true, mouse_x: -game.mouse.x, mouse_forward: game.mouse.y,
            mouse_scroll: std::mem::take(&mut game.scroll_zoom),
            reset_tilt: std::mem::take(&mut game.pressed_reset), ..Default::default()
        };
        game.mouse = Vec2::ZERO;
        game.stick_look = false;
        let followed = Followed { base: sim.drawn_position(a), facing: sim.walker.heading };
        let dt = time.delta_secs();
        game.cam.modern_frame(followed, false, &input, terrain, Some(&view), dt);
        game.current = (game.cam.position, game.cam.view_tilt, game.cam.heading);
        game.view.tilt = game.cam.view_tilt;
        game.view.heading = game.cam.heading;
        let (tilt, heading) = game.cam.modern_draw_angles();
        let dir = view_direction(tilt, heading);
        let eye = Vec3::from(to_bevy(game.cam.position, [0.0; 3]));
        let mut now = Transform::from_translation(eye).looking_to(Vec3::from(to_bevy(dir, [0.0; 3])), Vec3::Y);
        if let Some((from, elapsed)) = game.blend_from.take() {
            let spent = elapsed + dt;
            if spent < 0.35 {
                let x = spent / 0.35;
                let x = x * x * (3.0 - 2.0 * x);
                now.translation = from.translation.lerp(now.translation, x);
                now.rotation = from.rotation.slerp(now.rotation, x);
                game.blend_from = Some((from, spent));
            }
        }
        *t = now;
        game.frame_count += 1;
        game.frame_log_time += dt;
        if game.frame_log_time >= 1.0 {
            game.log.detail(format!("Modern camera: {} frames in {:.3}s at tick {}, heading {:.3}",
                game.frame_count, game.frame_log_time, game.updates, game.cam.heading));
            game.frame_count = 0;
            game.frame_log_time = 0.0;
        }
        return;
    }
    game.blend_from = None;
    let (p0, t0, h0) = game.previous;
    let (p1, t1, h1) = game.current;
    let p: [f32; 3] = std::array::from_fn(|i| p0[i] + (p1[i] - p0[i]) * a);
    // In enhanced 1P FPS mode, render rotation directly from live per-frame
    // fps_yaw / fps_pitch for zero-latency mouse look and glitch-free fast flicks.
    let dir = if game.is_enhanced_1p_active() && !game.cam.shaking {
        let tilt = game.fps_pitch
            .clamp(kq8_core::camera::ENHANCED_FP_PITCH_MIN, kq8_core::camera::ENHANCED_FP_PITCH_MAX);
        let heading = wrap(game.fps_yaw + kq8_core::camera::FP_YAW_OFFSET);
        view_direction(tilt, heading)
    } else {
        // The heading the short way round.
        view_direction(t0 + (t1 - t0) * a, h0 + wrap(h1 - h0) * a)
    };
    let eye = Vec3::from(to_bevy(p, [0.0; 3]));
    let aim = Vec3::from(to_bevy(std::array::from_fn(|i| p[i] + dir[i] * 1000.0), [0.0; 3]));
    if (aim - eye).length() * UNITS_PER_METRE < 1.0 {
        return;
    }
    *t = Transform::from_translation(eye).looking_at(aim, Vec3::Y);
    // camera.md rules 3-4 (G-2): the roll, about the line of sight. Which
    // way: the user's check in the original (`azrieltp.cs` `flyToCamLoc …
    // -.6`), G-5: G-2's sign turned it the wrong way, so the roll is
    // turned the other way round here.
    let roll = game.roll_before + (game.view.roll - game.roll_before) * a;
    if roll != 0.0 {
        t.rotate_local_z(-roll);
    }
}

fn onoff(on: bool) -> &'static str {
    if on {
        "on"
    } else {
        "off"
    }
}

/// Converts a Bevy camera's horizontal forward direction into Connor's game
/// heading (radians, where `0` faces game `-Y`, `+pi/2` faces `+X`, `pi` faces `+Y`).
pub fn heading_from_camera_transform(t: &Transform) -> f32 {
    let fwd = t.rotation * Vec3::NEG_Z;
    let gx = fwd.x;
    let gy = -fwd.z;
    if gx * gx + gy * gy < 1e-6 {
        0.0
    } else {
        gx.atan2(-gy)
    }
}

/// Debug key **F6** (ours, not in the original): teleports Connor to the
/// camera's current position and horizontal facing via `move Connor 0 ...`,
/// switching back from the free flying camera if it was active.
pub fn teleport_to_camera(
    keys: Res<ButtonInput<KeyCode>>,
    mut choice: ResMut<CameraChoice>,
    camera: Query<&Transform, With<Camera3d>>,
    sim: Option<ResMut<crate::door_view::DoorSim>>,
    connor: Option<Res<ConnorSim>>,
    shared: Res<Shared>,
) {
    if !keys.just_pressed(KeyCode::F6) {
        return;
    }
    let (Some(mut sim), Some(_connor)) = (sim, connor) else { return };
    let Ok(t) = camera.single() else { return };
    let p = crate::terrain_view::game_position(t.translation);
    let h = heading_from_camera_transform(t);
    let cmd = format!("move Connor 0 {:.1} {:.1} {:.1} 0 0 {:.4}", p[0], p[1], p[2], h);
    let from_free = !choice.game;
    if from_free {
        choice.game = true;
    }
    let _ = sim.active.test_command(&cmd, "key F6");
    shared.log.lock().unwrap().summary(format!(
        "key F6: teleported Connor to camera ({:.0}, {:.0}, {:.0}) heading {:.3}{}",
        p[0],
        p[1],
        p[2],
        h,
        if from_free { " (switched back to game camera)" } else { "" }
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_2, PI};

    #[test]
    fn heading_from_camera_transform_matches_game_axes() {
        // Looking south (Bevy +Z == game -Y) -> heading 0
        let south = Transform::IDENTITY.looking_to(Vec3::Z, Vec3::Y);
        assert!(heading_from_camera_transform(&south).abs() < 1e-4);

        // Looking east (Bevy +X == game +X) -> heading +pi/2
        let east = Transform::IDENTITY.looking_to(Vec3::X, Vec3::Y);
        assert!((heading_from_camera_transform(&east) - FRAC_PI_2).abs() < 1e-4);

        // Looking west (Bevy -X == game -X) -> heading -pi/2
        let west = Transform::IDENTITY.looking_to(Vec3::NEG_X, Vec3::Y);
        assert!((heading_from_camera_transform(&west) + FRAC_PI_2).abs() < 1e-4);

        // Looking north (Bevy -Z == game +Y) -> heading +-pi
        let north = Transform::IDENTITY.looking_to(Vec3::NEG_Z, Vec3::Y);
        assert!((heading_from_camera_transform(&north).abs() - PI).abs() < 1e-4);
    }
}
