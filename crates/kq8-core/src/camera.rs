//! The third-person camera that follows Connor.
//!
//! Rules from the behaviour note `docs/behaviour/camera.md` ("What the camera
//! looks at", "Distance", "Height above the ground", "Swinging and zooming
//! with the mouse", "Tilt", "Obstacles", "When the camera updates at
//! all", "Turning the view toward Connor"). [`Camera::tick`] runs once per
//! game update (15 per second); a camera update ([`Camera::update_with`])
//! runs only when the caller has a cause for one (M3 3n-1), and ends by
//! aiming the view: its heading by four states (M3 3o-1). Not here yet:
//! first person, shake.
//!
//! The view's tilt is the player's tilt (−0.2 by default, negative looks
//! down) plus the angle up to the aim point (M3 3o-2). Stand-in: in fixed
//! mode Page Up = closer.
//! `mouse_forward` positive = zoom in; the viewer sends mouse-down as
//! positive (the user's check of the original).

use crate::connor_mover::GroundLookup;
use crate::kq8r_settings::CameraStyle;

struct ClearView;
impl ViewBlockers for ClearView {
    fn first_block(&self, _: [f32; 3], _: [f32; 3]) -> Option<([f32; 3], String)> { None }
}

/// The camera aims this far above the followed object's base (camera.md
/// "What the camera looks at" rule 2; the 800 hand-set before M3 3o-2
/// made up for our view looking straight at it).
pub const AIM_HEIGHT: f32 = 1400.0;
/// The camera stays at least this far above the terrain under it and above
/// the followed object's base.
pub const MIN_HEIGHT: f32 = 1400.0;
/// Default alternate follow-camera height (`camHeight2`, Q212, `camera.md`
/// "Height above the ground" rule 1, `script-commands.md` rule 12j).
pub const DEFAULT_ALT_HEIGHT: f32 = 2800.0;
/// Within this of its wanted height the camera jumps to it...
pub const HEIGHT_SNAP: f32 = 100.0;
/// ...otherwise, if the aim point moved more than this (|Δx| + |Δy| +
/// |Δz|) since the camera's previous record of it...
pub const HEIGHT_MOVED: f32 = 20.0;
/// ...it eases this share of the gap per update at 15 updates per second
/// (`height_share`; replaces the hand-tuned 0.5 of before M3 3n-2).
pub const HEIGHT_EASE: f32 = 0.1;
/// One game update (15 per second).
pub const UPDATE_SECONDS: f32 = 1.0 / 15.0;

/// The share of the height gap eased in `seconds` ("Do not reproduce":
/// per second, not per update): 1 − 0.9^(15 × seconds), 10% for one
/// update at 15 per second.
pub fn height_share(seconds: f32) -> f32 {
    1.0 - (1.0 - HEIGHT_EASE).powf(15.0 * seconds)
}

/// Step 1 of the height rule: how the camera was lifted off the ground.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Lift {
    /// Not under the ground + 1,400.
    No,
    /// Put straight at ground + 1,400 (under it by at most the maximum).
    ToGround,
    /// Deeper: put on the point where the line from the update's start to
    /// the new spot meets the drawn surface.
    AlongLine,
    /// Deeper, and that line meets no ground: it stays at its deep spot.
    AlongLineMissed,
}

/// Steps 2–3 of the height rule.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HeightThen {
    /// Within 100 of the wanted height: put on it.
    Snapped,
    /// The aim point moved: the start height + the share of the gap.
    Eased,
    /// Not moved: the height stays as step 1 left it.
    Kept,
    /// Not moved, but the mouse swings and it was lifted earlier: snapped.
    SnappedMouse,
}

/// What the height rule did in one update, for the log.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeightStep {
    pub lift: Lift,
    pub then: HeightThen,
    /// The aim point's movement since the previous record, |Δx| + |Δy| +
    /// |Δz| (moved if more than 20).
    pub sum: f32,
    pub wanted: f32,
    /// The height at the start of the update and before the height rule.
    pub start: f32,
    pub before: f32,
}

impl HeightStep {
    /// One word or two for the log, e.g. `lifted+kept`.
    pub fn words(&self) -> String {
        let lift = match self.lift {
            Lift::No => "",
            Lift::ToGround => "lifted+",
            Lift::AlongLine => "lifted_along_line+",
            Lift::AlongLineMissed => "deep_line_missed(stays)+",
        };
        let then = match self.then {
            HeightThen::Snapped => "snapped",
            HeightThen::Eased => "eased",
            HeightThen::Kept => "kept",
            HeightThen::SnappedMouse => "snapped(mouse)",
        };
        format!("{lift}{then}")
    }
}

/// camera.md "Height above the ground" rule 2, after the leash: the camera
/// went from `start` (where the update began) to `now`; `floor` is the
/// floor grid's height; the wanted height is the higher of the ground
/// under the camera + 1,400 and `base_z` + 1,400.
/// 1. Under the ground + 1,400 by at most `max`: put there at once; deeper:
///    on the point where the line from `start` to `now` meets the drawn
///    surface (`surface_line`, the view test's exact ground test; Q100 b),
///    the wanted height taken again there from the floor grid; if the line
///    meets nothing, it stays at `now` ("lifted" all the same).
/// 2. Within 100 of the wanted height: put on it.
/// 3. Otherwise, if `sum` (the aim point's movement) is more than 20: the
///    height at the start of the update + `share` × (wanted − the height
///    after 1–2); if not, kept (snapped only if `mouse_swing` and
///    `lifted_before`).
/// - `use_alt` switches [`Camera::follow_height`] via `KQCamera::setHeight` (`script-commands.md` 12j).
#[allow(clippy::too_many_arguments)]
pub fn height_rule_with_height(
    start: [f32; 3],
    now: [f32; 3],
    base_z: f32,
    follow_height: f32,
    max: f32,
    sum: f32,
    share: f32,
    mouse_swing: bool,
    lifted_before: bool,
    floor: &dyn Fn(f32, f32) -> Option<f32>,
    surface_line: &dyn Fn([f32; 3], [f32; 3]) -> Option<[f32; 3]>,
) -> ([f32; 3], HeightStep) {
    let mut p = now;
    let mut lift = Lift::No;
    if let Some(g) = floor(p[0], p[1]) {
        let gap = g + follow_height - p[2];
        if gap > 0.0 && gap <= max {
            p[2] = g + follow_height;
            lift = Lift::ToGround;
        } else if gap > max {
            match surface_line(start, now) {
                Some(hit) => {
                    p = hit;
                    lift = Lift::AlongLine;
                }
                None => lift = Lift::AlongLineMissed,
            }
        }
    }
    let wanted = floor(p[0], p[1]).map_or(base_z, |g| g.max(base_z)) + follow_height;
    let before = now[2];
    let then = if (wanted - p[2]).abs() <= HEIGHT_SNAP {
        p[2] = wanted;
        HeightThen::Snapped
    } else if sum > HEIGHT_MOVED {
        p[2] = start[2] + share * (wanted - p[2]);
        HeightThen::Eased
    } else if mouse_swing && lifted_before {
        p[2] = wanted;
        HeightThen::SnappedMouse
    } else {
        HeightThen::Kept
    };
    (p, HeightStep { lift, then, sum, wanted, start: start[2], before })
}

#[allow(clippy::too_many_arguments)]
pub fn height_rule(
    start: [f32; 3],
    now: [f32; 3],
    base_z: f32,
    max: f32,
    sum: f32,
    share: f32,
    mouse_swing: bool,
    lifted_before: bool,
    floor: &dyn Fn(f32, f32) -> Option<f32>,
    surface_line: &dyn Fn([f32; 3], [f32; 3]) -> Option<[f32; 3]>,
) -> ([f32; 3], HeightStep) {
    height_rule_with_height(start, now, base_z, MIN_HEIGHT, max, sum, share, mouse_swing, lifted_before, floor, surface_line)
}
/// Swing per mouse unit (radians).
pub const SWING_PER_UNIT: f32 = 3.0 * std::f32::consts::FRAC_PI_4;
/// Zoom per mouse unit (normal mode).
pub const ZOOM_PER_UNIT: f32 = 5000.0;
/// Tilt per mouse unit (fixed mode, or normal mode with Shift).
pub const TILT_PER_UNIT: f32 = 0.1 * 7.5;
/// Tilt per update while Page Up/Down is held (0.1 × 3 × 0.05).
pub const TILT_PER_UPDATE: f32 = 0.015;
/// Fixed-mode zoom per update while Page Up/Down is held (0.05 × 2,500).
pub const FIXED_ZOOM_PER_UPDATE: f32 = 125.0;
/// Third-person tilt limits.
pub const TILT_LIMIT: f32 = 1.57;
/// The player's tilt by default: 0.2 rad down (camera.md "Tilt" rule 1).
pub const DEFAULT_TILT: f32 = -0.2;
/// First-person local offset behind/above Connor (`first-person.md` 1.1).
pub const FP_OFFSET: [f32; 3] = [0.0, 50.0, 1200.0];
/// First-person entry tilt (`first-person.md` 2.1).
pub const FP_ENTRY_TILT: f32 = -0.175;
/// Default return distance when a first-person save has no third-person pose.
const THIRD_PERSON_RETURN_DISTANCE: f32 = 2500.0;
/// First-person tilt clamp limits (`first-person.md` 2.2).
pub const FP_TILT_MIN: f32 = -0.54;
pub const FP_TILT_MAX: f32 = 1.57;
/// First-person base yaw offset (`first-person.md` 2.1): rotates the
/// camera's +Y look axis round to match Connor's −Y forward axis.
pub const FP_YAW_OFFSET: f32 = std::f32::consts::PI;
/// First-person right-mouse vertical tilt factor (`0.1 × 10.0`, `first-person.md` 4.1).
pub const FP_MOUSE_TILT_PER_UNIT: f32 = 1.0;
/// Airborne updates that hold the previous slope tilt before resetting to 0 (`first-person.md` 2.4).
pub const FP_AIR_GRACE: u32 = 3;
/// Enhanced 1st-person FPS camera constants (M7 Step 3).
pub const ENHANCED_FP_PITCH_MIN: f32 = -1.25;
pub const ENHANCED_FP_PITCH_MAX: f32 = 1.35;
pub const ENHANCED_FP_MOUSE_SENS: f32 = 0.0025;
/// Enhanced 3rd-person orbit camera constants (M7 Step 2).
pub const ENHANCED_YAW_PER_UNIT: f32 = std::f32::consts::PI * 1.25;
pub const ENHANCED_PITCH_PER_UNIT: f32 = std::f32::consts::FRAC_PI_2 * 1.5;
pub const ENHANCED_PITCH_MIN: f32 = -1.15;
pub const ENHANCED_PITCH_MAX: f32 = 1.15;
pub const ENHANCED_DEFAULT_PITCH: f32 = -0.05;
/// Matches the original camera's downward framing offset (`DEFAULT_TILT = -0.2`)
/// so the camera pivots/zooms around Connor's head while keeping him centered
/// in frame when zoomed out.
pub const ENHANCED_VIEW_TILT_OFFSET: f32 = DEFAULT_TILT;
pub const ENHANCED_TILT_PER_UPDATE: f32 = 0.04;
pub const ENHANCED_ZOOM_PER_NOTCH: f32 = 350.0;
pub const ENHANCED_MIN_DISTANCE: f32 = 900.0;
pub const ENHANCED_WALL_PROBE_RADIUS: f32 = 120.0;
pub const ENHANCED_WALL_MARGIN: f32 = 140.0;
pub const ENHANCED_MIN_WALL_DISTANCE: f32 = 250.0;
pub const ENHANCED_GROUND_CLEARANCE: f32 = 180.0;
pub const ENHANCED_RECOVER_RATE: f32 = 0.25;
/// Share of the yaw gap to close per update, limited to about 39 degrees per second at 15 Hz.
const ENHANCED_TRAIL_SHARE: f32 = 0.08;
const ENHANCED_TRAIL_MAX_STEP: f32 = 0.045;
const ENHANCED_TRAIL_SETTLE_ANGLE: f32 = 0.01;
/// Tilt snaps back once the followed object moved more than this
/// (|Δx| + |Δy|) in one update, in normal mode.
pub const MOVE_RESETS_TILT: f32 = 10.0;
/// Range before any script sets one.
pub const DEFAULT_RANGE: (f32, f32) = (1500.0, 5000.0);
/// A blocked camera is pulled in to this far short of the hit
/// (camera.md "Obstacle numbers").
pub const PULL_IN_MARGIN: f32 = 100.0;
/// ...but never closer than this to the aim point ("Do not reproduce":
/// the original can end up behind Connor).
pub const PULL_IN_MIN: f32 = 1.0;
/// The new direction aims halfway between Connor's last aim point and
/// the hit.
pub const AVOID_MIX: f32 = 0.5;
/// Swing step per update = this × the first turn.
pub const SWING_SHARE: f32 = 0.66;
/// Dragging into a wall: the previous offset shortened to this.
pub const DRAG_SHORTEN: f32 = 0.95;
/// Connor counts as still after this many updates without movement.
pub const STILL_UPDATES: u32 = 3;
/// A move sends "Connor moved" when his position changes by more than
/// this on an axis... (camera.md "When the camera updates at all")
pub const MOVED_POSITION: f32 = 0.1;
/// ...or an entry of his turn matrix by more than this.
pub const MOVED_FACING: f32 = 0.0001;

/// Whether going from `before` to `now` (base, heading) sends a "Connor
/// moved" message: a position change of more than 0.1 on any axis, or a
/// facing change (cos or sin of the heading, the entries of a turn round
/// the vertical, by more than 0.0001).
pub fn connor_moved(before: ([f32; 3], f32), now: ([f32; 3], f32)) -> bool {
    let (sb, cb) = before.1.sin_cos();
    let (sn, cn) = now.1.sin_cos();
    (0..3).any(|k| (now.0[k] - before.0[k]).abs() > MOVED_POSITION) || (sn - sb).abs() > MOVED_FACING || (cn - cb).abs() > MOVED_FACING
}

/// What blocks the view line (camera.md "Obstacles"): the drawn ground,
/// buildings, objects with collision bit 0x8 or 0x1000.
pub trait ViewBlockers {
    /// The nearest point where the line from `from` to `to` is blocked,
    /// and what blocked it (for the log).
    fn first_block(&self, from: [f32; 3], to: [f32; 3]) -> Option<([f32; 3], String)>;
    /// Where the line meets the drawn ground alone ([`ground_line_hit`]),
    /// for the height rule's deep lift; none by default.
    fn surface_hit(&self, _from: [f32; 3], _to: [f32; 3]) -> Option<[f32; 3]> {
        None
    }
}

/// Where the line from `from` to `to` meets the ground (camera.md
/// "Obstacles" item 1, Q53 a), exactly, triangle by triangle. `height` is
/// the ground's height at (x, y) (`None` outside the grid), made of two
/// flat triangles per square of side `square` with the diagonals
/// alternating like a chessboard (terrain.md): every such diagonal lies on
/// a line x − y or x + y = an even number of squares. The line is cut at
/// every square edge and diagonal it crosses and at its end; the first cut
/// where it is on the other side of the ground than at its start (above →
/// below, **or** below → above: a line starting under the surface is
/// blocked where it comes up out of it) gives the triangle, and the hit is
/// the exact crossing with that triangle's plane (between two cuts the
/// line stays in one triangle, so its height over the ground changes
/// linearly). Holes would be passed through; none are known in our data
/// (terrain.md open question 3), so there are none here.
pub fn ground_line_hit(height: &dyn Fn(f32, f32) -> Option<f32>, square: f32, from: [f32; 3], to: [f32; 3]) -> Option<[f32; 3]> {
    let d = sub(to, from);
    let at = |t: f32| -> [f32; 3] { std::array::from_fn(|k| from[k] + d[k] * t) };
    let mut cuts: Vec<f32> = Vec::new();
    // Crossings of p0 + t × dp with every multiple of `step`, 0 < t < 1.
    let mut crossings = |p0: f32, dp: f32, step: f32| {
        if dp.abs() < 1e-6 {
            return;
        }
        let (a, b) = (p0 / step, (p0 + dp) / step);
        let (lo, hi) = (a.min(b).ceil() as i64, a.max(b).floor() as i64);
        for k in lo..=hi.min(lo + 10_000) {
            let t = (k as f32 * step - p0) / dp;
            if t > 0.0 && t < 1.0 {
                cuts.push(t);
            }
        }
    };
    crossings(from[0], d[0], square);
    crossings(from[1], d[1], square);
    crossings(from[0] - from[1], d[0] - d[1], 2.0 * square);
    crossings(from[0] + from[1], d[0] + d[1], 2.0 * square);
    cuts.sort_by(f32::total_cmp);
    cuts.push(1.0);
    // The line's height over the ground at t (`None` outside the grid).
    let over = |t: f32| {
        let p = at(t);
        height(p[0], p[1]).map(|h| p[2] - h)
    };
    let mut prev: Option<(f32, f32)> = over(0.0).map(|f| (0.0, f));
    let mut above = prev.map(|(_, f)| f >= 0.0);
    for t in cuts {
        let Some(f) = over(t) else { continue };
        match (above, prev) {
            (Some(a), Some((t0, f0))) if (f >= 0.0) != a => {
                let share = if f0 == f { 0.0 } else { f0 / (f0 - f) };
                return Some(at(t0 + share * (t - t0)));
            }
            (None, _) => above = Some(f >= 0.0),
            _ => {}
        }
        prev = Some((t, f));
    }
    None
}

/// The followed object, for the obstacle rules and the view heading.
#[derive(Debug, Clone, Copy)]
pub struct Followed {
    /// Its base (Connor's feet).
    pub base: [f32; 3],
    /// The way it faces (Connor's heading: forward is (sin, −cos)).
    pub facing: f32,
}

/// camera.md "Turning the view toward Connor": the view heading's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeadingState {
    /// The heading is not changed.
    Idle,
    /// Gaining on Connor while he drifts off the middle.
    CatchingUp,
    /// Exactly on the aim point (+ the mouse offset), every update.
    Locked,
    /// The "turn back" switch: a third of the rest per update.
    TurningBack,
}

/// Start catching up when the error is over this while Connor moves...
pub const CATCH_UP_MOVING: f32 = 0.25;
/// ...or over this whatever he does; while catching up, an error over it
/// is cut to [`CATCH_UP_MOVING`] at once.
pub const CATCH_UP_ANY: f32 = 0.5;
/// Under this error the heading locks on.
pub const HEADING_LOCK: f32 = 0.02;
/// Catching up turns by this × the growth of the error.
pub const CATCH_UP_GAIN: f32 = 1.25;
/// A move more than this share of its length along Connor's back counts
/// as going backward.
pub const BACKWARD_SHARE: f32 = 0.1;

/// What the view heading did in one update, for the log.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeadingStep {
    pub before: HeadingState,
    pub after: HeadingState,
    /// The error when the update began (radians, positive = the aim point
    /// is to the left), with the mouse offset.
    pub error: f32,
    /// The turn made this update (radians, anticlockwise positive).
    pub turn: f32,
    /// The error left after the turn.
    pub left: f32,
    pub offset: f32,
    /// "Switched between going forward and going backward", when it was
    /// measured this update.
    pub switched: Option<bool>,
}

impl HeadingStep {
    /// For the log, e.g. `idle->catching_up error +0.262 turn +0.015 left +0.247`.
    pub fn words(&self) -> String {
        let name = |s: HeadingState| match s {
            HeadingState::Idle => "idle",
            HeadingState::CatchingUp => "catching_up",
            HeadingState::Locked => "locked",
            HeadingState::TurningBack => "turning_back",
        };
        format!(
            "{}->{} error {:+.3} turn {:+.3} left {:+.3}{}{}",
            name(self.before),
            name(self.after),
            self.error,
            self.turn,
            self.left,
            if self.offset != 0.0 { format!(" mouse_offset {:+.3}", self.offset) } else { String::new() },
            match self.switched {
                Some(true) => " switched_fwd_back",
                Some(false) => " not_switched",
                None => "",
            }
        )
    }
}

/// An avoidance swing: turn `step` radians round the aim point every
/// update until the direction `target` (an angle round the vertical) is
/// reached or passed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Swing {
    pub step: f32,
    pub target: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    /// Stays put unless outside the min/max range.
    Normal,
    /// Keeps this distance to the aim point (F11).
    Fixed { distance: f32 },
}

/// This update's input. Mouse values are in the game's mouse units.
#[derive(Debug, Clone, Copy, Default)]
pub struct Input {
    /// Right mouse button held (`MoveCamera`).
    pub mouse_held: bool,
    /// Sideways mouse movement since the last update.
    pub mouse_x: f32,
    /// Forward (positive) / back mouse movement since the last update.
    pub mouse_forward: f32,
    /// Mouse wheel scroll notches since the last update (positive = zoom in).
    pub mouse_scroll: f32,
    /// Free mouse vertical look delta (radians, positive = look up) in enhanced 1P FPS mode.
    pub fps_pitch_delta: f32,
    /// Shift held (`ModifyDn`).
    pub shift: bool,
    /// Page Up (+1) / Page Down (−1) held (`RotateX`).
    pub tilt_keys: i8,
    /// Home pressed (`ResetX`).
    pub reset_tilt: bool,
    /// F11 pressed (`CameraChangeMode`).
    pub change_mode: bool,
    /// The player is in the free camera or Connor is under script control.
    pub suspend_orbit_trailing: bool,
}

/// `KQCamera::shake <seconds> <xMax> <xPeriod> <zMax> <zPeriod>` (`camera.md`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraShake {
    pub seconds: f32,
    pub x_max: f32,
    pub x_period: f32,
    pub z_max: f32,
    pub z_period: f32,
    pub tick: u32,
    pub cur_x: f32,
    pub cur_z: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ShakeStep {
    Active { pitch: f32, yaw: f32 },
    Ended,
}

impl CameraShake {
    pub fn new(seconds: f32, x_max: f32, x_period: f32, z_max: f32, z_period: f32) -> Self {
        CameraShake { seconds, x_max, x_period, z_max, z_period, tick: 0, cur_x: 0.0, cur_z: 0.0 }
    }

    /// Advances one 15 Hz update: triangular envelope (`seconds × 7.5` up,
    /// then down) and sine wave with `0.293` frequency scale (`camera.md`).
    pub fn step(&mut self) -> ShakeStep {
        if self.seconds <= 0.0 || (self.tick as f32) >= self.seconds * 15.0 {
            self.tick = 0;
            self.cur_x = 0.0;
            self.cur_z = 0.0;
            return ShakeStep::Ended;
        }
        let half = self.seconds * 7.5;
        if (self.tick as f32) < half {
            self.cur_x += self.x_max / half;
            self.cur_z += self.z_max / half;
        } else {
            self.cur_x -= self.x_max / half;
            self.cur_z -= self.z_max / half;
        }
        self.tick += 1;
        let t = self.tick as f32;
        let pitch = (self.x_period * t * 0.293).sin() * self.cur_x;
        let yaw = (self.z_period * t * 0.293).sin() * self.cur_z;
        ShakeStep::Active { pitch, yaw }
    }

    /// First-person angles (`rx`, `ry`, `rz`) during or at end of shake (`camera.md`).
    pub fn first_person_angles(step: ShakeStep) -> (f32, f32, f32) {
        match step {
            ShakeStep::Active { pitch, yaw } => (pitch - 0.175, 0.0, yaw + 3.14),
            ShakeStep::Ended => (-0.175, 0.0, 3.14),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Camera {
    pub position: [f32; 3],
    pub tilt: f32,
    pub mode: Mode,
    /// (min, max) distance, set by `KQCamera::setRange`.
    pub range: (f32, f32),
    /// Aim-point height above the followed object's base (`conHeadHeight`,
    /// default `1,400`; unchanged by `KQCamera::setHeight`, Q212).
    pub aim_height: f32,
    /// Active, default (`camHeight1`, `1,400`), and alternate (`camHeight2`,
    /// default `2,800`) follow-camera heights (`script-commands.md` rule 12j, Q212).
    pub follow_height: f32,
    pub default_height: f32,
    pub alt_height: f32,
    /// Connor's base at the previous camera update (the tilt reset).
    last_base: Option<[f32; 3]>,
    mouse_was_held: bool,
    /// Obstacle avoidance on (it is by default; nothing found switches it
    /// off).
    pub avoid: bool,
    pub swing: Option<Swing>,
    /// The previous update's offset (camera − aim), and the camera's
    /// previous record of the aim point (reset by `tick` after 3 still
    /// updates and by `not_moved`).
    prev_offset: Option<[f32; 3]>,
    prev_aim: Option<[f32; 3]>,
    /// The height rule lifted the camera off the ground and has not eased
    /// since (camera.md "Height above the ground" rule 2).
    lifted: bool,
    /// "Connor is moving" (see `tick`), and game updates without a "Connor
    /// moved" message.
    moving: bool,
    still: u32,
    /// The view drawn: heading (0 looks along +Y, anticlockwise positive,
    /// as `view_direction`) and tilt (positive looks up).
    pub heading: f32,
    pub view_tilt: f32,
    /// camera.md "Turning the view toward Connor": the heading's state,
    /// the "turn back" switch ("When the camera updates at all" item 3),
    /// the mouse offset, the error at the end of the previous update, a
    /// drag in the previous update, and the last "backward" measured.
    pub heading_state: HeadingState,
    pub turn_back: bool,
    /// The hold switch (`tile-puzzle.md` rule 7a, Q178; I-4): while on,
    /// the follow update keeps the camera's height (no height rule) and
    /// the view's tilt is only the player's, not aimed at Connor.
    pub hold: bool,
    mouse_offset: f32,
    pub shake_yaw: f32,
    last_shake_yaw: f32,
    pub shaking: bool,
    last_error: f32,
    dragging: bool,
    backward: Option<bool>,
    /// First-person state (`first-person.md`).
    first_person: bool,
    fp_tilt: f32,
    fp_slope_tilt: f32,
    fp_off_ground: u32,
    saved_3p: Option<Saved3p>,
    /// Check obstacles on the first follow update after positioning a missing third-person pose.
    check_return_clearance: bool,
    /// Enhanced 3rd-person orbit camera state (M7 Step 2).
    style: CameraStyle,
    modern: crate::orbit_camera::Rig,
    modern_started: bool,
    modern_shake: [f32; 2],
    pub modern_pick_start: f32,
    /// Enhanced 1st-person FPS camera flag (M7 Step 3).
    enhanced_1p: bool,
    orbit_yaw: f32,
    orbit_pitch: f32,
    orbit_distance: f32,
    actual_distance: f32,
    orbit_synced: bool,
    /// Connor's facing at the previous camera update.
    last_facing: Option<f32>,
}

/// Saved third-person camera state kept while in first person (`first-person.md` 1.1, 1.5).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Saved3p {
    position: [f32; 3],
    offset: Option<[f32; 3]>,
    heading: f32,
    tilt: f32,
    view_tilt: f32,
}

/// Output of one first-person camera update, for logging (`first-person.md`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FpStep {
    pub eye_pos: [f32; 3],
    pub player_tilt: f32,
    pub slope_tilt: f32,
    pub effective_pitch: f32,
    pub off_ground: u32,
}

/// Rotates [`FP_OFFSET`] by Connor's yaw-only orientation matrix and adds
/// `connor_pos` (`first-person.md` 1.2–1.3).
pub fn fp_eye_position(connor_pos: [f32; 3], connor_yaw: f32) -> [f32; 3] {
    let r = kq8_data::objects::rotation([0.0, 0.0, connor_yaw]);
    let [ox, oy, oz] = FP_OFFSET;
    [
        connor_pos[0] + ox * r[0][0] + oy * r[1][0] + oz * r[2][0],
        connor_pos[1] + ox * r[0][1] + oy * r[1][1] + oz * r[2][1],
        connor_pos[2] + ox * r[0][2] + oy * r[1][2] + oz * r[2][2],
    ]
}

/// Ground slope tilt angle `s` (`first-person.md` 2.4).
/// Effective pitch is `(player_tilt - s).clamp(FP_TILT_MIN, FP_TILT_MAX)`.
pub fn compute_slope_tilt(
    on_ground: bool,
    ground_normal: [f32; 3],
    connor_yaw: f32,
    prev_slope: f32,
    off_ground_updates: &mut u32,
) -> f32 {
    if !on_ground {
        *off_ground_updates += 1;
        return if *off_ground_updates <= FP_AIR_GRACE { prev_slope } else { 0.0 };
    }
    *off_ground_updates = 0;
    let [nx, ny, nz] = ground_normal;
    let horiz_sq = nx * nx + ny * ny;
    if nz <= 0.0 || horiz_sq <= 1e-12 {
        return 0.0;
    }
    let horiz_len = horiz_sq.sqrt();
    let v = [nx / horiz_len, ny / horiz_len];
    let r = kq8_data::objects::rotation([0.0, 0.0, connor_yaw]);
    // Local backward vector (0, +1, 0) rotated by yaw only = second row of R.
    let f = [r[1][0], r[1][1]];
    let dot = (f[0] * v[0] + f[1] * v[1]).clamp(-1.0, 1.0);
    let alpha = dot.acos();
    let w = (std::f32::consts::FRAC_PI_2 - alpha) * (2.0 / std::f32::consts::PI);
    let m = (-horiz_sq / nz).clamp(-1.0, 1.0).asin();
    w * m
}

/// What one update did, for the log.
#[derive(Debug, Clone, Default)]
pub struct Report {
    pub aim: [f32; 3],
    pub distance: f32,
    pub terrain_below: Option<f32>,
    pub events: Vec<String>,
    /// The view test: where and by what the view line was blocked.
    pub blocked: Option<([f32; 3], String)>,
    /// Connor counted as moving for the obstacle rules this update.
    pub moving: bool,
    /// The swing after this update: (step, angle still to go).
    pub swing: Option<(f32, f32)>,
    /// Pulled in to this distance from the aim point.
    pub pulled_in: Option<f32>,
    /// What the height rule did.
    pub height: Option<HeightStep>,
    /// What the view heading did.
    pub heading: Option<HeadingStep>,
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn length(v: [f32; 3]) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(v: [f32; 3], s: f32) -> [f32; 3] {
    [v[0] * s, v[1] * s, v[2] * s]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalize_or(v: [f32; 3], fallback: [f32; 3]) -> [f32; 3] {
    let len = length(v);
    if len < 1e-4 { fallback } else { scale(v, 1.0 / len) }
}

/// `follow Connor` after a cutscene (camera.md "Shake and cutscene
/// cameras"): a view more than this far (radians) off Connor switches the
/// "turn back" switch on.
pub const FOLLOW_TURN_FROM: f32 = 0.4;
/// The turn back snaps onto Connor once the rest is under this (one snap
/// angle on both sides, the note's "Do not reproduce").
pub const FOLLOW_TURN_SNAP: f32 = 0.063;

/// The view direction of `move KQCamera … rx ry rz` (camera.md "Shake and
/// cutscene cameras"): rx = tilt (positive looks up), rz = heading (0 looks
/// along +Y, positive anticlockwise seen from above):
/// (−sin rz × cos rx, cos rz × cos rx, sin rx).
pub fn view_direction(rx: f32, rz: f32) -> [f32; 3] {
    let (sx, cx) = rx.sin_cos();
    let (sz, cz) = rz.sin_cos();
    [-sz * cx, cz * cx, sx]
}

/// The (tilt, heading) of a view direction, the reverse of
/// [`view_direction`].
pub fn view_angles(d: [f32; 3]) -> (f32, f32) {
    let flat = (d[0] * d[0] + d[1] * d[1]).sqrt();
    (d[2].atan2(flat), (-d[0]).atan2(d[1]))
}

/// The "turn back" switch after `follow <object>` (camera.md "When the
/// camera updates at all" item 3, Q100 c): switched on when the view is
/// more than 0.4 rad off the object, then switched off when the camera is
/// farther than the range's maximum, in that order (one `follow` finding
/// both leaves it off); otherwise left as it was.
pub fn follow_switch(was: bool, off: f32, distance: f32, max: f32) -> bool {
    let mut on = was;
    if wrap(off).abs() > FOLLOW_TURN_FROM {
        on = true;
    }
    if distance > max {
        on = false;
    }
    on
}

/// One update of the turn back: a third of what is left, then the snap.
pub fn follow_turn_step(offset: f32) -> f32 {
    let left = offset * (2.0 / 3.0);
    if left.abs() < FOLLOW_TURN_SNAP { 0.0 } else { left }
}

/// The angle of `v` round the vertical (atan2 of y, x).
fn azimuth(v: [f32; 3]) -> f32 {
    v[1].atan2(v[0])
}

/// Where the view's centre line (from `position`, along `tilt` and
/// `heading`) passes the vertical line through `base`: its height above
/// `base` there (at the point of the line nearest to it seen from above).
/// `None` when the view looks straight up or down.
pub fn centre_line_height(position: [f32; 3], tilt: f32, heading: f32, base: [f32; 3]) -> Option<f32> {
    let d = view_direction(tilt, heading);
    let flat = d[0] * d[0] + d[1] * d[1];
    if flat < 1e-9 {
        return None;
    }
    let t = ((base[0] - position[0]) * d[0] + (base[1] - position[1]) * d[1]) / flat;
    Some(position[2] + t * d[2] - base[2])
}

/// An angle brought into −π..π.
pub fn wrap(a: f32) -> f32 {
    let t = std::f32::consts::TAU;
    let a = a.rem_euclid(t);
    if a > std::f32::consts::PI { a - t } else { a }
}

/// `v` turned by `a` round the vertical.
fn turn_z(v: [f32; 3], a: f32) -> [f32; 3] {
    let (s, c) = a.sin_cos();
    [v[0] * c - v[1] * s, v[0] * s + v[1] * c, v[2]]
}

/// `aim + direction(from aim towards camera) × distance`.
fn at_distance(aim: [f32; 3], camera: [f32; 3], distance: f32) -> [f32; 3] {
    let d = sub(camera, aim);
    let len = length(d);
    let dir = if len < 1e-3 { [0.0, 1.0, 0.0] } else { d.map(|v| v / len) };
    std::array::from_fn(|i| aim[i] + dir[i] * distance)
}

impl Camera {
    pub fn new(position: [f32; 3]) -> Self {
        Camera {
            position,
            tilt: DEFAULT_TILT,
            mode: Mode::Normal,
            range: DEFAULT_RANGE,
            aim_height: AIM_HEIGHT,
            follow_height: MIN_HEIGHT,
            default_height: MIN_HEIGHT,
            alt_height: DEFAULT_ALT_HEIGHT,
            last_base: None,
            mouse_was_held: false,
            avoid: true,
            swing: None,
            prev_offset: None,
            prev_aim: None,
            lifted: false,
            moving: false,
            still: 0,
            heading: 0.0,
            view_tilt: 0.0,
            heading_state: HeadingState::Idle,
            turn_back: false,
            hold: false,
            mouse_offset: 0.0,
            shake_yaw: 0.0,
            last_shake_yaw: 0.0,
            shaking: false,
            last_error: 0.0,
            dragging: false,
            backward: None,
            first_person: false,
            fp_tilt: FP_ENTRY_TILT,
            fp_slope_tilt: 0.0,
            fp_off_ground: 0,
            saved_3p: None,
            check_return_clearance: false,
            style: CameraStyle::Original,
            modern: Default::default(),
            modern_started: false,
            modern_shake: [0.0; 2],
            modern_pick_start: 0.0,
            enhanced_1p: false,
            orbit_yaw: 0.0,
            orbit_pitch: ENHANCED_DEFAULT_PITCH,
            orbit_distance: 3000.0,
            actual_distance: 3000.0,
            orbit_synced: false,
            last_facing: None,
        }
    }

    pub fn is_first_person(&self) -> bool {
        self.first_person
    }

    pub fn camera_style(&self) -> CameraStyle {
        self.style
    }

    pub fn is_enhanced_1p(&self) -> bool {
        self.enhanced_1p
    }

    /// Enables or disables the M7 enhanced 1st-person FPS camera.
    pub fn set_enhanced_1p(&mut self, on: bool) {
        self.enhanced_1p = on;
    }

    /// Enables or disables the M7 enhanced 3rd-person orbit camera.
    pub fn set_enhanced_3p(&mut self, on: bool) {
        self.set_camera_style(if on { CameraStyle::Enhanced } else { CameraStyle::Original });
    }

    pub fn set_camera_style(&mut self, style: CameraStyle) {
        self.style = style;
        self.modern_pick_start = 0.0;
        self.modern_started = false;
        self.modern_shake = [0.0; 2];
        if style != CameraStyle::Original {
            self.orbit_synced = false;
        } else {
            self.tilt = DEFAULT_TILT;
            self.prev_offset = None;
            self.swing = None;
            self.heading_state = HeadingState::Idle;
        }
    }

    /// Marks the enhanced orbit camera out of sync so its next update derives
    /// yaw, pitch, and distance from the current pose without snapping.
    pub fn reset_loaded_view(&mut self) {
        self.modern_started = false;
        self.modern_pick_start = 0.0;
        self.reset_enhanced_sync();
    }

    pub fn reset_enhanced_sync(&mut self) {
        self.modern_shake = [0.0; 2];
        self.orbit_synced = false;
    }

    fn enhanced_distance_bounds(&self) -> (f32, f32) {
        let min_d = self.range.0.min(ENHANCED_MIN_DISTANCE).max(ENHANCED_MIN_WALL_DISTANCE);
        let max_d = self.range.1.max(min_d + 1.0);
        (min_d, max_d)
    }

    /// Derives enhanced orbit angles and distance from the current camera pose
    /// relative to Connor's aim point at `base`.
    pub fn sync_enhanced_from_current(&mut self, base: [f32; 3]) {
        let aim = self.aim_point(base);
        let to_aim = sub(aim, self.position);
        let dist = length(to_aim);
        let (min_d, max_d) = self.enhanced_distance_bounds();
        if dist > 1.0 {
            let (pitch, yaw) = view_angles(to_aim);
            self.orbit_yaw = wrap(yaw);
            self.orbit_pitch = pitch.clamp(ENHANCED_PITCH_MIN, ENHANCED_PITCH_MAX);
            self.orbit_distance = dist.clamp(min_d, max_d);
            self.actual_distance = dist.clamp(ENHANCED_MIN_WALL_DISTANCE, max_d);
        } else {
            self.orbit_yaw = wrap(self.heading);
            self.orbit_pitch = ENHANCED_DEFAULT_PITCH;
            self.orbit_distance = 3000.0f32.clamp(min_d, max_d);
            self.actual_distance = self.orbit_distance;
        }
        self.orbit_synced = true;
    }

    /// True while the enhanced 3P camera needs an update (initial sync or
    /// easing back out after wall pull-in / zoom).
    pub fn enhanced_3p_needs_update(&self) -> bool {
        self.style == CameraStyle::Modern || self.style == CameraStyle::Enhanced && (!self.orbit_synced || (self.actual_distance - self.orbit_distance).abs() > 1.0)
    }

    pub fn fp_tilt(&self) -> f32 {
        self.fp_tilt
    }

    /// Sets first-person player pitch directly (clamped for enhanced 1P FPS mode).
    pub fn set_fp_tilt(&mut self, tilt: f32) {
        self.fp_tilt = tilt.clamp(ENHANCED_FP_PITCH_MIN, ENHANCED_FP_PITCH_MAX);
    }

    pub fn fp_slope_tilt(&self) -> f32 {
        self.fp_slope_tilt
    }

    pub fn fp_off_ground(&self) -> u32 {
        self.fp_off_ground
    }

    /// Sets the first-person flag directly (for save restore).
    pub fn set_first_person_flag(&mut self, on: bool) {
        self.first_person = on;
        self.saved_3p = None;
    }

    /// Enters first-person mode, saving the current third-person state
    /// (`first-person.md` 1.1, 2.1).
    pub fn enter_first_person(&mut self, connor_pos: [f32; 3], connor_yaw: f32) {
        if self.first_person {
            return;
        }
        self.saved_3p = Some(Saved3p {
            position: self.position,
            offset: self.prev_offset,
            heading: self.heading,
            tilt: self.tilt,
            view_tilt: self.view_tilt,
        });
        self.first_person = true;
        self.fp_tilt = FP_ENTRY_TILT;
        self.fp_slope_tilt = 0.0;
        self.fp_off_ground = 0;
        self.position = fp_eye_position(connor_pos, connor_yaw);
        self.heading = wrap(connor_yaw + FP_YAW_OFFSET);
        self.view_tilt = FP_ENTRY_TILT;
    }

    /// Restores the third-person pose (`first-person.md` 1.5). Returns true
    /// if a missing pose after loading had to be rebuilt behind Connor.
    pub fn exit_first_person(&mut self, connor_pos: [f32; 3], connor_yaw: f32) -> bool {
        if !self.first_person {
            return false;
        }
        self.first_person = false;
        self.fp_slope_tilt = 0.0;
        self.fp_off_ground = 0;
        if let Some(s) = self.saved_3p.take() {
            self.position = match s.offset {
                Some(off) => add(self.aim_point(connor_pos), off),
                None => s.position,
            };
            self.prev_offset = s.offset;
            self.heading = s.heading;
            self.tilt = s.tilt;
            self.view_tilt = s.view_tilt;
            return false;
        }

        // A first-person save restores the eye position. Seed the follow
        // camera before it uses that position to infer its angle or zoom.
        let aim = self.aim_point(connor_pos);
        let heading = wrap(connor_yaw + FP_YAW_OFFSET);
        let (min, max, pitch) = if self.style != CameraStyle::Original {
            let (min, max) = self.enhanced_distance_bounds();
            (min, max, ENHANCED_DEFAULT_PITCH)
        } else {
            (self.range.0, self.range.1, 0.0)
        };
        let distance = THIRD_PERSON_RETURN_DISTANCE.clamp(min, max);
        let offset = scale(view_direction(pitch, heading), -distance);
        self.position = add(aim, offset);
        self.prev_offset = Some(offset);
        if matches!(self.mode, Mode::Fixed { .. }) {
            self.mode = Mode::Fixed { distance };
        }
        self.tilt = DEFAULT_TILT;
        self.look_at(aim);
        self.check_return_clearance = true;
        true
    }

    /// One first-person camera update (`first-person.md` sections 1, 2, 4).
    pub fn update_first_person(
        &mut self,
        connor_pos: [f32; 3],
        connor_yaw: f32,
        on_ground: bool,
        ground_normal: [f32; 3],
        input: &Input,
        moved_xy: f32,
    ) -> FpStep {
        if self.enhanced_1p {
            self.mouse_was_held = input.mouse_held;
            if input.fps_pitch_delta != 0.0 {
                self.fp_tilt += input.fps_pitch_delta;
            }
            if input.tilt_keys != 0 {
                self.fp_tilt += TILT_PER_UPDATE * f32::from(input.tilt_keys);
            }
            if input.reset_tilt {
                self.fp_tilt = DEFAULT_TILT;
            }
            self.fp_tilt = self.fp_tilt.clamp(ENHANCED_FP_PITCH_MIN, ENHANCED_FP_PITCH_MAX);
            self.fp_slope_tilt = 0.0;
            self.fp_off_ground = if on_ground { 0 } else { self.fp_off_ground.saturating_add(1) };
            let eye_pos = fp_eye_position(connor_pos, connor_yaw);
            self.position = eye_pos;
            self.heading = wrap(connor_yaw + FP_YAW_OFFSET);
            self.view_tilt = self.fp_tilt;
            return FpStep {
                eye_pos,
                player_tilt: self.fp_tilt,
                slope_tilt: 0.0,
                effective_pitch: self.fp_tilt,
                off_ground: self.fp_off_ground,
            };
        }
        let mf = if input.mouse_held && self.mouse_was_held { input.mouse_forward } else { 0.0 };
        self.mouse_was_held = input.mouse_held;
        if mf != 0.0 {
            self.fp_tilt -= FP_MOUSE_TILT_PER_UNIT * mf;
        }
        // Page Up / Page Down always tilt in FP, even in Mode::Fixed.
        if input.tilt_keys != 0 {
            self.fp_tilt += TILT_PER_UPDATE * f32::from(input.tilt_keys);
        }
        if input.reset_tilt {
            self.fp_tilt = DEFAULT_TILT;
        }
        if moved_xy > MOVE_RESETS_TILT && mf == 0.0 && input.tilt_keys == 0 && !self.shaking {
            self.fp_tilt = DEFAULT_TILT;
        }
        self.fp_tilt = self.fp_tilt.clamp(FP_TILT_MIN, FP_TILT_MAX);
        let slope_tilt = compute_slope_tilt(
            on_ground,
            ground_normal,
            connor_yaw,
            self.fp_slope_tilt,
            &mut self.fp_off_ground,
        );
        self.fp_slope_tilt = slope_tilt;
        let effective_pitch = (self.fp_tilt - slope_tilt).clamp(FP_TILT_MIN, FP_TILT_MAX);
        let eye_pos = fp_eye_position(connor_pos, connor_yaw);
        self.position = eye_pos;
        self.heading = wrap(connor_yaw + FP_YAW_OFFSET);
        self.view_tilt = effective_pitch;
        FpStep {
            eye_pos,
            player_tilt: self.fp_tilt,
            slope_tilt,
            effective_pitch,
            off_ground: self.fp_off_ground,
        }
    }

    /// Points the view's heading straight at `aim` (the start), the tilt
    /// as every update sets it.
    pub fn look_at(&mut self, aim: [f32; 3]) {
        let (up, towards) = view_angles(sub(aim, self.position));
        self.heading = towards;
        self.view_tilt = self.tilt + up;
        self.last_error = 0.0;
    }

    /// `KQCamera::setRange <min> <max>`: refused unless min < max.
    pub fn set_range(&mut self, min: f32, max: f32) -> bool {
        if min < max {
            self.range = (min, max);
            true
        } else {
            false
        }
    }

    /// `KQCamera::setHeight2 <height>` (`script-commands.md` rule 12j, Q212):
    /// stores `<height>` as `camHeight2` without changing the active follow
    /// height or moving the camera.
    pub fn set_height2(&mut self, height: f32) {
        self.alt_height = height;
    }

    /// `KQCamera::setHeight <0|1>` (`script-commands.md` rule 12j, Q212):
    /// switches active follow height between `default_height` (`camHeight1`)
    /// and `alt_height` (`camHeight2`), leaving `aim_height` and `range`/zoom
    /// untouched, and returns `(old_height, new_height)`.
    pub fn set_height(&mut self, use_alt: bool) -> (f32, f32) {
        let old = self.follow_height;
        self.follow_height = if use_alt { self.alt_height } else { self.default_height };
        (old, self.follow_height)
    }

    /// One game update (tick) and one camera update following an object
    /// whose base is at `base`, without obstacles; "Connor moved" if the
    /// base changed since the last call (tests).
    pub fn update(&mut self, base: [f32; 3], input: &Input, ground: &dyn GroundLookup) -> Report {
        let moved = self.last_base.is_some_and(|l| connor_moved((l, 0.0), (base, 0.0)));
        self.tick(moved, base, input.mouse_held);
        self.update_with(Followed { base, facing: 0.0 }, moved, input, ground, None)
    }

    /// The aim point for an object whose base is at `base` using the default
    /// `AIM_HEIGHT`.
    pub fn aim_for(base: [f32; 3]) -> [f32; 3] {
        [base[0], base[1], base[2] + AIM_HEIGHT]
    }

    /// The aim point for an object whose base is at `base` using this camera's
    /// `aim_height` (`conHeadHeight`, Q212).
    pub fn aim_point(&self, base: [f32; 3]) -> [f32; 3] {
        [base[0], base[1], base[2] + self.aim_height]
    }

    /// Once per game update, before any camera update (camera.md "Connor
    /// is moving"): `moved` = a "Connor moved" message came this update.
    /// After 3 updates without one he counts as still and the camera's
    /// previous record of the aim point is reset to where he stands. Also
    /// forgets the mouse button once it is let go (the first update after
    /// pressing uses no movement). Returns true when he has just become
    /// still (for the log).
    pub fn tick(&mut self, moved: bool, base: [f32; 3], mouse_held: bool) -> bool {
        if !mouse_held {
            self.mouse_was_held = false;
        }
        if moved {
            self.still = 0;
            return false;
        }
        self.still += 1;
        if self.still == STILL_UPDATES {
            self.moving = false;
            self.prev_aim = Some(self.aim_point(base));
            return true;
        }
        false
    }

    /// The camera was put somewhere by a script, a flight or a cut: the
    /// previous update's offset no longer describes it (it is not used to
    /// hold the camera in place or to back out of a wall).
    pub fn placed(&mut self) {
        self.prev_offset = None;
        self.orbit_synced = false;
        self.check_return_clearance = false;
    }

    /// `follow` (and a flight or cut): the previous record of the aim point
    /// becomes the present one, so this update counts as "not moved".
    pub fn not_moved(&mut self, base: [f32; 3]) {
        self.prev_aim = Some(self.aim_point(base));
    }

    /// Update the shoulder view from Connor's interpolated position.
    pub fn modern_frame(&mut self, followed: Followed, moved: bool, input: &Input,
        ground: &dyn GroundLookup, view: Option<&dyn ViewBlockers>, dt: f32) -> Report {
        if !self.orbit_synced {
            // A classic view points at Connor instead of over his shoulder.
            // Reusing its angles on every return gradually shifts the camera.
            let mut heading = self.heading;
            let mut tilt = self.view_tilt;
            if self.modern_started {
                tilt = self.modern.tilt;
                if wrap(heading - self.modern.yaw).abs() < 0.3 {
                    heading = self.modern.yaw;
                }
            }
            self.modern.take_over(heading, tilt);
            self.modern_started = true;
            self.orbit_synced = true;
        }
        if input.mouse_held {
            self.modern.look(-input.mouse_x, input.mouse_forward);
        }
        self.modern.zoom_by(input.mouse_scroll);
        if input.reset_tilt { self.modern.centre_behind(followed.facing); }
        let pose = self.modern.place(followed.base, self.range.1, dt, view.unwrap_or(&ClearView));
        self.modern_pick_start = pose.pick_start;
        self.position = pose.eye;
        let floor = ground.ground(pose.eye[0], pose.eye[1]).map(|g| g.0);
        if let Some(z) = floor {
            self.position[2] = self.position[2].max(z + ENHANCED_GROUND_CLEARANCE);
        }
        // Keep steering, scripts and saved poses independent of transient shake.
        self.heading = pose.heading;
        self.view_tilt = pose.tilt;
        let target = if self.shaking { [self.tilt - DEFAULT_TILT, self.shake_yaw] } else { [0.0; 2] };
        let weight = 1.0 - (-30.0 * dt.max(0.0)).exp();
        for (drawn, wanted) in self.modern_shake.iter_mut().zip(target) {
            *drawn += (wanted - *drawn) * weight;
        }
        self.last_base = Some(followed.base);
        self.last_facing = Some(followed.facing);
        let aim = self.aim_point(followed.base);
        self.prev_aim = Some(aim);
        self.prev_offset = Some(sub(self.position, aim));
        Report { aim, distance: pose.distance, moving: moved, terrain_below: floor, ..Default::default() }
    }

    pub fn modern_draw_angles(&self) -> (f32, f32) {
        (self.view_tilt + self.modern_shake[0], wrap(self.heading + self.modern_shake[1]))
    }

    /// One camera update, with the obstacle rules (camera.md "Obstacles",
    /// steps 6–9) when `view` is given. `moved`: a "Connor moved" message is
    /// among this update's causes.
    pub fn update_with(&mut self, followed: Followed, moved: bool, input: &Input, ground: &dyn GroundLookup, view: Option<&dyn ViewBlockers>) -> Report {
        let check_return_clearance = std::mem::take(&mut self.check_return_clearance);
        if self.style == CameraStyle::Modern && !self.hold && !input.suspend_orbit_trailing {
            // Frame drawing advances the easing clock. A fixed update only
            // synchronizes gameplay, so it cannot apply that time twice.
            return self.modern_frame(followed, moved, input, ground, view, 0.0);
        }
        if self.style == CameraStyle::Modern { self.orbit_synced = false; }
        if self.style == CameraStyle::Enhanced {
            return self.update_enhanced_3p(followed, moved, input, ground, view);
        }
        let base = followed.base;
        let start = self.position;
        // The direction to the aim point before this update's swing (a
        // drag keeps Connor's angle on screen from here, M3 3o-7).
        let aim = self.aim_point(base);
        let towards_start = view_angles(sub(aim, start)).1;
        let mut report = Report::default();
        // "Connor is moving": from the update after his first "moved"
        // message until 3 updates have passed without one (`tick`).
        let moving_now = self.moving;
        if moved {
            self.moving = true;
        }
        report.moving = moving_now;
        let (min, max) = self.range;

        if input.change_mode {
            self.mode = match self.mode {
                Mode::Normal => Mode::Fixed { distance: length(sub(self.position, aim)).clamp(min + 1.0, max - 1.0) },
                Mode::Fixed { .. } => Mode::Normal,
            };
            report.events.push(format!("camera mode -> {:?}", self.mode));
        }
        if input.reset_tilt {
            self.tilt = DEFAULT_TILT;
        }
        // Page Up/Down: tilt in normal mode, zoom in fixed mode.
        if input.tilt_keys != 0 {
            match &mut self.mode {
                Mode::Normal => self.tilt += f32::from(input.tilt_keys) * TILT_PER_UPDATE,
                Mode::Fixed { distance } => {
                    *distance = (*distance - f32::from(input.tilt_keys) * FIXED_ZOOM_PER_UPDATE).clamp(min + 1.0, max - 1.0)
                }
            }
        }

        // Mouse, only while the button is held; the first update after
        // pressing uses no movement.
        let (mx, mf) = if input.mouse_held && self.mouse_was_held { (input.mouse_x, input.mouse_forward) } else { (0.0, 0.0) };
        self.mouse_was_held = input.mouse_held;
        // Held without a change (rule 6): the offset from the aim point goes
        // back to the previous update's, so the camera keeps its place
        // relative to Connor; the range and the other rules still follow.
        if input.mouse_held && mx == 0.0 && mf == 0.0 {
            if let Some(off) = self.prev_offset {
                self.position = add(aim, off);
                report.events.push("mouse button held still: the offset to the aim point kept".into());
            }
        }
        if mx != 0.0 {
            // Swing round the aim point about the vertical axis.
            let a = mx * SWING_PER_UNIT;
            let (s, c) = a.sin_cos();
            let [dx, dy, _] = sub(self.position, aim);
            self.position[0] = aim[0] + dx * c - dy * s;
            self.position[1] = aim[1] + dx * s + dy * c;
        }
        if mf != 0.0 {
            let zooms = matches!(self.mode, Mode::Normal) != input.shift;
            if !zooms {
                // Opposite sign to the zoom: mouse down (positive) tilts
                // the way Page Down does (checked by eye by the user
                // against the original, 2026-10-11).
                self.tilt -= mf * TILT_PER_UNIT;
            } else {
                match &mut self.mode {
                    Mode::Normal => {
                        let before = sub(self.position, aim);
                        let new = length(before) - mf * ZOOM_PER_UNIT;
                        // Never past the aim point: then the minimum, same side.
                        let new = if new <= 0.0 { min + 1.0 } else { new };
                        self.position = at_distance(aim, self.position, new);
                    }
                    Mode::Fixed { distance } => {
                        *distance = (*distance - mf * ZOOM_PER_UNIT).clamp(min + 1.0, max - 1.0);
                    }
                }
            }
        }

        // Step 3: the leash (maximum), or the fixed distance.
        let d = length(sub(self.position, aim));
        match self.mode {
            Mode::Normal if d > max => self.position = at_distance(aim, self.position, max - 1.0),
            Mode::Normal => {}
            Mode::Fixed { distance } => self.position = at_distance(aim, self.position, distance),
        }

        // Step 4: the height (camera.md "Height above the ground" rule 2).
        // "Moved" by the sum of sizes, not the original's signed sum ("Do
        // not reproduce").
        let sum = self.prev_aim.map_or(0.0, |p| (0..3).map(|k| (aim[k] - p[k]).abs()).sum());
        let floor = |x: f32, y: f32| ground.ground(x, y).map(|g| g.0);
        let surface = |a: [f32; 3], b: [f32; 3]| view.and_then(|v| v.surface_hit(a, b));
        if self.hold {
            // tile-puzzle.md rule 7a: the hold switch keeps its height.
            self.position[2] = start[2];
            report.events.push("hold: height kept (tile-puzzle.md rule 7a)".into());
        } else {
            let (p, h) = height_rule_with_height(start, self.position, base[2], self.follow_height, max, sum, height_share(UPDATE_SECONDS), mx != 0.0, self.lifted, &floor, &surface);
            self.position = p;
            if h.lift != Lift::No {
                self.lifted = true;
            }
            if h.then == HeightThen::Eased {
                self.lifted = false;
            }
            report.height = Some(h);
        }

        // Step 5: pushed out to the minimum.
        if matches!(self.mode, Mode::Normal) && length(sub(self.position, aim)) < min {
            self.position = at_distance(aim, self.position, min + 1.0);
        }
        report.terrain_below = floor(self.position[0], self.position[1]);

        if let Some(view) = view {
            self.avoid_obstacles(aim, base, mx != 0.0 || mf != 0.0, moving_now || check_return_clearance, ground, view, &mut report);
        }
        self.prev_offset = Some(sub(self.position, aim));
        self.prev_aim = Some(aim);
        report.swing = self.swing.map(|s| (s.step, wrap(s.target - azimuth(sub(self.position, aim)))));

        // Tilt snaps back once the followed object moves (normal mode).
        if let (Mode::Normal, Some(last)) = (self.mode, self.last_base) {
            let moved = (base[0] - last[0]).abs() + (base[1] - last[1]).abs();
            if moved > MOVE_RESETS_TILT && self.tilt != DEFAULT_TILT && mf == 0.0 && !self.shaking {
                self.tilt = DEFAULT_TILT;
                report.events.push("tilt back to default (Connor moved)".into());
            }
        }
        self.tilt = self.tilt.clamp(-TILT_LIMIT, TILT_LIMIT);
        report.heading = Some(self.aim_view(aim, followed, input.mouse_held, moving_now, towards_start));
        self.last_base = Some(base);
        self.last_facing = Some(followed.facing);
        report.aim = aim;
        report.distance = length(sub(self.position, aim));
        report
    }

    /// M7 Step 2: modern 3D orbit third-person camera with right-click yaw/pitch
    /// orbit, scroll zoom, padded 5-ray spring-arm wall avoidance, asymmetric
    /// damping (instant pull-in, smooth ease-out), and ground clearance.
    fn update_enhanced_3p(
        &mut self,
        followed: Followed,
        moved: bool,
        input: &Input,
        ground: &dyn GroundLookup,
        view: Option<&dyn ViewBlockers>,
    ) -> Report {
        let base = followed.base;
        let aim = self.aim_point(base);
        // On the first update after a cut or load, use the restored pose as
        // the starting orbit before applying any automatic turn.
        let moved_horizontally = self.orbit_synced && moved && self.last_base.is_some_and(|last| {
            (base[0] - last[0]).abs() > MOVED_POSITION || (base[1] - last[1]).abs() > MOVED_POSITION
        });
        if !self.orbit_synced {
            self.sync_enhanced_from_current(base);
        }
        let mut report = Report::default();
        let moving_now = self.moving;
        if moved {
            self.moving = true;
        }
        report.moving = moving_now;

        let (mx, mf) = if input.mouse_held && self.mouse_was_held {
            (input.mouse_x, input.mouse_forward)
        } else {
            (0.0, 0.0)
        };
        self.mouse_was_held = input.mouse_held;

        if mx != 0.0 {
            self.orbit_yaw = wrap(self.orbit_yaw + mx * ENHANCED_YAW_PER_UNIT);
        }
        if mf != 0.0 {
            self.orbit_pitch = (self.orbit_pitch - mf * ENHANCED_PITCH_PER_UNIT)
                .clamp(ENHANCED_PITCH_MIN, ENHANCED_PITCH_MAX);
        }
        if input.tilt_keys != 0 {
            self.orbit_pitch = (self.orbit_pitch + f32::from(input.tilt_keys) * ENHANCED_TILT_PER_UPDATE)
                .clamp(ENHANCED_PITCH_MIN, ENHANCED_PITCH_MAX);
        }
        let behind = wrap(followed.facing + std::f32::consts::PI);
        if input.reset_tilt {
            self.orbit_pitch = ENHANCED_DEFAULT_PITCH;
            self.orbit_yaw = behind;
            report.events.push("enhanced 3P camera centered behind Connor".into());
        } else if moved_horizontally
            && !input.suspend_orbit_trailing
            && !input.mouse_held
            && input.mouse_scroll == 0.0
            && input.tilt_keys == 0
        {
            let error = wrap(behind - self.orbit_yaw);
            let step = if error.abs() <= ENHANCED_TRAIL_SETTLE_ANGLE {
                error
            } else {
                (error * ENHANCED_TRAIL_SHARE).clamp(-ENHANCED_TRAIL_MAX_STEP, ENHANCED_TRAIL_MAX_STEP)
            };
            if step != 0.0 {
                self.orbit_yaw = wrap(self.orbit_yaw + step);
                report.events.push(format!(
                    "enhanced 3P trail: yaw {:+.3} rad, target {behind:+.3}, step {step:+.3}",
                    self.orbit_yaw
                ));
            }
        }

        let (min_d, max_d) = self.enhanced_distance_bounds();
        self.orbit_distance =
            (self.orbit_distance - input.mouse_scroll * ENHANCED_ZOOM_PER_NOTCH).clamp(min_d, max_d);

        let look_dir = view_direction(self.orbit_pitch, self.orbit_yaw);
        let dir_from_aim = [-look_dir[0], -look_dir[1], -look_dir[2]];

        let mut safe_dist = self.orbit_distance;
        if self.avoid {
            if let Some(v) = view {
                let world_up = [0.0, 0.0, 1.0];
                let right = normalize_or(cross(world_up, dir_from_aim), [1.0, 0.0, 0.0]);
                let up = normalize_or(cross(dir_from_aim, right), world_up);
                let r = ENHANCED_WALL_PROBE_RADIUS;
                let offsets = [
                    [0.0, 0.0, 0.0],
                    scale(right, r),
                    scale(right, -r),
                    scale(up, r),
                    scale(up, -r),
                ];
                let mut closest_hit: Option<(f32, [f32; 3], String)> = None;
                let end_center = add(aim, scale(dir_from_aim, self.orbit_distance));
                for off in offsets {
                    let target = add(end_center, off);
                    if let Some((hit, what)) = v.first_block(aim, target) {
                        let along = dot(sub(hit, aim), dir_from_aim);
                        let cand = (along - ENHANCED_WALL_MARGIN)
                            .clamp(ENHANCED_MIN_WALL_DISTANCE, self.orbit_distance);
                        if cand < safe_dist {
                            safe_dist = cand;
                            closest_hit = Some((cand, hit, what));
                        }
                    }
                }
                if let Some((d, hit, what)) = closest_hit {
                    report.blocked = Some((hit, what));
                    report.pulled_in = Some(d);
                }
            }
        }

        if safe_dist <= self.actual_distance {
            self.actual_distance = safe_dist;
        } else {
            let gap = safe_dist - self.actual_distance;
            if gap <= 1.0 {
                self.actual_distance = safe_dist;
            } else {
                self.actual_distance += gap * ENHANCED_RECOVER_RATE;
            }
        }

        let mut pos = add(aim, scale(dir_from_aim, self.actual_distance));
        let floor_z = ground.ground(pos[0], pos[1]).map(|g| g.0);
        report.terrain_below = floor_z;
        if let Some(g) = floor_z {
            if pos[2] < g + ENHANCED_GROUND_CLEARANCE {
                pos[2] = g + ENHANCED_GROUND_CLEARANCE;
            }
        }
        self.position = pos;

        let (mut vt, mut hd) = view_angles(sub(aim, self.position));
        vt = (vt + ENHANCED_VIEW_TILT_OFFSET).clamp(-TILT_LIMIT, TILT_LIMIT);
        if self.shaking {
            vt = (vt + (self.tilt - DEFAULT_TILT)).clamp(-TILT_LIMIT, TILT_LIMIT);
            hd = wrap(hd + self.shake_yaw);
        }
        self.view_tilt = vt;
        self.heading = wrap(hd);
        self.last_shake_yaw = self.shake_yaw;

        self.prev_offset = Some(sub(self.position, aim));
        self.prev_aim = Some(aim);
        self.last_base = Some(base);
        self.last_facing = Some(followed.facing);
        report.aim = aim;
        report.distance = length(sub(self.position, aim));
        report
    }

    /// Aims the view from where the camera now is (camera.md "What the
    /// camera looks at" rule 3, "Turning the view toward Connor").
    /// `dragging`: the right button is held, moving or not (the user's
    /// check in the original, M3 3o-7: the note's mouse value is the
    /// cursor's place, not 0 while held); `moving`: "Connor is moving";
    /// `towards_start`: the direction to the aim point before this
    /// update's swing. The tilt is set exactly: the player's tilt + the
    /// angle up from the camera to the aim point (rule 3, Q27 b).
    fn aim_view(&mut self, aim: [f32; 3], followed: Followed, dragging: bool, moving: bool, towards_start: f32) -> HeadingStep {
        let (up, towards) = view_angles(sub(aim, self.position));
        // tile-puzzle.md rule 7a: with the hold switch on, the player's
        // tilt only, not aimed up or down at Connor.
        self.view_tilt = if self.hold { self.tilt } else { self.tilt + up };
        let error = |c: &Camera| wrap(towards + c.mouse_offset + c.shake_yaw - c.heading);
        let before = self.heading_state;
        let start = error(self);
        let mut switched = None;
        // 1. Start catching up. STAND-IN (Q113 a): only from idle; the
        // note's mill wheel example has a locked view stay locked.
        if before == HeadingState::Idle && (start.abs() > CATCH_UP_ANY || (start.abs() > CATCH_UP_MOVING && moving)) {
            self.heading_state = HeadingState::CatchingUp;
        }
        // 2. The mouse wins: locked, keeping the present angle, measured
        // before the swing (the user's check: a fast drag only rotates
        // round Connor, wherever he is on screen).
        if dragging {
            if !self.dragging {
                self.mouse_offset = -wrap(towards_start - self.heading);
            }
            self.heading_state = HeadingState::Locked;
        } else if self.dragging {
            self.mouse_offset = 0.0;
            self.heading_state = HeadingState::Idle;
        }
        self.dragging = dragging;
        // 3. The "turn back" switch.
        if self.turn_back {
            self.mouse_offset = 0.0;
            if before != HeadingState::Locked {
                self.heading_state = HeadingState::TurningBack;
            }
        }
        // 4. By state.
        let e = error(self);
        let old = self.heading;
        match self.heading_state {
            HeadingState::Idle => {
                let delta = self.shake_yaw - self.last_shake_yaw;
                if delta != 0.0 {
                    self.heading += delta;
                }
            }
            HeadingState::CatchingUp => {
                if !((moving || e.abs() >= CATCH_UP_ANY) && !self.measure_switch(followed, &mut switched)) {
                    self.heading_state = HeadingState::Idle;
                } else if e.abs() < HEADING_LOCK {
                    self.heading_state = HeadingState::Locked;
                } else if e.abs() > CATCH_UP_ANY {
                    self.heading = towards + self.mouse_offset + self.shake_yaw - e.signum() * CATCH_UP_MOVING;
                } else if e * self.last_error >= 0.0 && e.abs() > self.last_error.abs() {
                    self.heading += e.signum() * CATCH_UP_GAIN * (e.abs() - self.last_error.abs());
                }
            }
            HeadingState::Locked => {
                self.heading = towards + self.mouse_offset + self.shake_yaw;
                // Unlocked after this exact aim (STAND-IN for the order, Q113 b).
                if !dragging && !self.turn_back && (!moving || self.measure_switch(followed, &mut switched)) {
                    self.heading_state = HeadingState::Idle;
                }
            }
            HeadingState::TurningBack => {
                if e.abs() < HEADING_LOCK {
                    self.heading_state = HeadingState::Locked;
                } else {
                    // A third of the rest, one snap angle ("Do not reproduce").
                    self.heading = towards + self.mouse_offset + self.shake_yaw - follow_turn_step(e);
                }
            }
        }
        self.heading = wrap(self.heading);
        self.last_shake_yaw = self.shake_yaw;
        self.last_error = error(self);
        HeadingStep { before, after: self.heading_state, error: start, turn: wrap(self.heading - old), left: self.last_error, offset: self.mouse_offset, switched }
    }

    /// "Switched between going forward and going backward": Connor's last
    /// move (since the previous camera update) against the way he faced
    /// then; more than 0.1 of its length along his back is backward. True
    /// when that differs from the previous time it was measured.
    fn measure_switch(&mut self, followed: Followed, switched: &mut Option<bool>) -> bool {
        let backward = match (self.last_base, self.last_facing) {
            (Some(l), Some(f)) => {
                let m = sub(followed.base, l);
                let behind = [-f.sin(), f.cos()];
                m[0] * behind[0] + m[1] * behind[1] > BACKWARD_SHARE * length(m)
            }
            _ => false,
        };
        let s = self.backward.is_some_and(|b| b != backward);
        self.backward = Some(backward);
        *switched = Some(s);
        s
    }

    /// camera.md "Obstacles", steps 6–9.
    #[allow(clippy::too_many_arguments)]
    fn avoid_obstacles(
        &mut self,
        aim: [f32; 3],
        base: [f32; 3],
        mouse_used: bool,
        moving: bool,
        ground: &dyn GroundLookup,
        view: &dyn ViewBlockers,
        report: &mut Report,
    ) {
        let (min, _) = self.range;
        // 6. A running swing turns the camera round the aim point, or is
        // cancelled by the mouse.
        if let Some(sw) = self.swing {
            if mouse_used {
                self.swing = None;
                report.events.push("avoidance swing cancelled (mouse)".into());
            } else {
                let offset = turn_z(sub(self.position, aim), sw.step);
                self.position = add(aim, offset);
                let left = wrap(sw.target - azimuth(offset));
                if left == 0.0 || left.signum() != sw.step.signum() {
                    self.swing = None;
                    report.events.push(format!("avoidance swing ended ({:.3} rad past the path he came by)", -left));
                }
            }
        }
        // 7. The view test.
        let Some((hit, what)) = view.first_block(aim, self.position) else { return };
        report.blocked = Some((hit, what));
        // 8.1 Dragged into a wall: back to the previous offset, 5% shorter
        // unless that is under the minimum.
        if mouse_used {
            if let Some(prev) = self.prev_offset {
                let short = prev.map(|v| v * DRAG_SHORTEN);
                self.position = add(aim, if length(short) < min { prev } else { short });
                report.events.push("dragged into a wall: previous offset kept, shortened 5%".into());
            }
        }
        // 8.2 Only when avoidance is on, Connor is moving and his feet are
        // not under the ground (floor grid).
        let feet_ok = ground.ground(base[0], base[1]).is_none_or(|g| base[2] >= g.0);
        if !(self.avoid && moving && feet_ok) {
            return;
        }
        let a = self.prev_aim.unwrap_or(aim);
        let m: [f32; 3] = std::array::from_fn(|k| a[k] + (hit[k] - a[k]) * AVOID_MIX);
        let old = sub(self.position, aim);
        let len = length(old);
        let towards = sub(m, aim);
        if length(towards) < 1e-3 || len < 1e-3 {
            return;
        }
        let new = towards.map(|v| v / length(towards) * len);
        self.position = add(aim, new);
        let first_turn = wrap(azimuth(new) - azimuth(old));
        // The swing ends looking along the path he came by (towards A).
        let back = sub(a, aim);
        self.swing = (back[0].abs() + back[1].abs() > 1e-3).then(|| Swing { step: SWING_SHARE * first_turn, target: azimuth(back) });
        report.events.push(format!("view blocked: turned {first_turn:.3} rad towards the path he came by; swing {:?}", self.swing));
        // Still blocked: pulled in to 100 short of the new hit.
        if let Some((hit2, what2)) = view.first_block(aim, self.position) {
            let d = (length(sub(hit2, aim)) - PULL_IN_MARGIN).max(PULL_IN_MIN);
            self.position = at_distance(aim, self.position, d);
            self.swing = None;
            report.pulled_in = Some(d);
            report.events.push(format!("still blocked by {what2}: pulled in to {d:.1}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Flat(f32);
    impl GroundLookup for Flat {
        fn ground(&self, _: f32, _: f32) -> Option<(f32, [f32; 3])> {
            Some((self.0, [0.0, 0.0, 1.0]))
        }
    }

    #[test]
    fn cutscene_angles_give_the_view_and_back() {
        // Heading 0 looks along +Y, π/2 along −X; negative tilt looks down.
        let d = view_direction(0.0, 0.0);
        assert!((d[1] - 1.0).abs() < 1e-6 && d[0].abs() < 1e-6);
        let d = view_direction(0.0, std::f32::consts::FRAC_PI_2);
        assert!((d[0] + 1.0).abs() < 1e-6, "{d:?}");
        assert!(view_direction(-0.2, 0.0)[2] < 0.0);
        // The watermill shot (wtrmwalk.cs): heading 2.632 points from the
        // camera at Connor's walkTo target (about 2.64).
        let (tilt, heading) = view_angles(view_direction(-0.2, 2.632));
        assert!((tilt + 0.2).abs() < 1e-5 && (heading - 2.632).abs() < 1e-5);
        let to_target = view_angles([190800.0 - 192100.0, 230100.0 - 232500.0, 0.0]).1;
        assert!((wrap(to_target - 2.632)).abs() < 0.05, "{to_target}");
    }

    #[test]
    fn follow_turns_back_by_a_third_per_update_then_snaps() {
        let mut o: f32 = -1.0;
        let mut steps = 0;
        while o != 0.0 {
            let next = follow_turn_step(o);
            assert!(next == 0.0 || (next - o * 2.0 / 3.0).abs() < 1e-6);
            o = next;
            steps += 1;
        }
        // 1.0 × (2/3)^n < 0.063 from n = 7.
        assert_eq!(steps, 7);
    }

    fn horizontal(c: &Camera, aim: [f32; 3]) -> f32 {
        ((c.position[0] - aim[0]).powi(2) + (c.position[1] - aim[1]).powi(2)).sqrt()
    }

    /// Where a camera at (0, `y`, MIN_HEIGHT) ends up horizontally when it
    /// is moved along the line to the aim point (Connor at 0, 0, 0) until
    /// it is `d` from it in 3D. The height rule afterwards changes z only.
    fn horizontal_at(y: f32, d: f32) -> f32 {
        let dz = MIN_HEIGHT - AIM_HEIGHT;
        d * y / (y * y + dz * dz).sqrt()
    }

    #[test]
    fn pulled_in_on_a_leash_and_pushed_out() {
        let (min, max) = DEFAULT_RANGE;
        let aim = [0.0, 0.0, AIM_HEIGHT];
        let mut c = Camera::new([0.0, 9000.0, MIN_HEIGHT]);
        c.update([0.0; 3], &Input::default(), &Flat(0.0));
        assert!((horizontal(&c, aim) - horizontal_at(9000.0, max - 1.0)).abs() < 1.0, "{:?}", c.position);
        let mut c = Camera::new([0.0, 300.0, MIN_HEIGHT]);
        c.update([0.0; 3], &Input::default(), &Flat(0.0));
        assert!((horizontal(&c, aim) - horizontal_at(300.0, min + 1.0)).abs() < 1.0, "{:?}", c.position);
        // Inside the range, at its wanted height: it stays where it is.
        let mut c = Camera::new([0.0, 3000.0, MIN_HEIGHT]);
        c.update([0.0; 3], &Input::default(), &Flat(0.0));
        assert_eq!(c.position, [0.0, 3000.0, MIN_HEIGHT]);
    }

    #[test]
    fn height_lifted_at_once_snapped_within_100_and_kept_while_he_stands() {
        // Under the ground + 1,400: lifted at once.
        let mut c = Camera::new([0.0, 3000.0, 400.0]);
        let r = c.update([0.0; 3], &Input::default(), &Flat(0.0));
        assert_eq!(c.position[2], MIN_HEIGHT);
        assert_eq!(r.height.unwrap().lift, Lift::ToGround);
        // Within 100: snapped.
        let mut c = Camera::new([0.0, 3000.0, MIN_HEIGHT + 90.0]);
        let r = c.update([0.0; 3], &Input::default(), &Flat(0.0));
        assert_eq!((c.position[2], r.height.unwrap().then), (MIN_HEIGHT, HeightThen::Snapped));
        // Terrain under the camera higher than Connor's base wins.
        let mut c = Camera::new([0.0, 1500.0, 4000.0 + MIN_HEIGHT + 50.0]);
        c.update([0.0; 3], &Input::default(), &Flat(4000.0));
        assert_eq!(c.position[2], 4000.0 + MIN_HEIGHT);
        // Far above it and Connor standing still: kept, however far.
        let mut c = Camera::new([0.0, 3000.0, 3000.0]);
        for _ in 0..5 {
            let r = c.update([0.0; 3], &Input::default(), &Flat(0.0));
            assert_eq!(r.height.unwrap().then, HeightThen::Kept);
        }
        assert_eq!(c.position[2], 3000.0);
    }

    #[test]
    fn height_eases_10_percent_only_when_the_aim_moved_more_than_20() {
        let mut c = Camera::new([0.0, 3000.0, 3000.0]);
        c.update([0.0; 3], &Input::default(), &Flat(0.0));
        // 15: not moved.
        let r = c.update([15.0, 0.0, 0.0], &Input::default(), &Flat(0.0));
        assert_eq!((r.height.unwrap().then, c.position[2]), (HeightThen::Kept, 3000.0));
        // 75: eased 10% of the gap.
        let r = c.update([90.0, 0.0, 0.0], &Input::default(), &Flat(0.0));
        let h = r.height.unwrap();
        assert_eq!((h.then, h.sum), (HeightThen::Eased, 75.0));
        assert!((c.position[2] - (3000.0 - 0.1 * (3000.0 - MIN_HEIGHT))).abs() < 0.01, "{}", c.position[2]);
        // +300 in x and −300 in y: the original's signed sum says 0; the
        // sum of sizes says moved ("Do not reproduce").
        let r = c.update([390.0, -300.0, 0.0], &Input::default(), &Flat(0.0));
        assert_eq!(r.height.unwrap().then, HeightThen::Eased);
        assert!((height_share(UPDATE_SECONDS) - 0.1).abs() < 1e-6);
        assert!((height_share(1.0) - (1.0 - 0.9f32.powi(15))).abs() < 1e-5);
    }

    #[test]
    fn height_eases_from_the_start_of_the_update_and_lifts_along_the_line_when_deep() {
        let flat = |_: f32, _: f32| Some(0.0);
        // The leash lowered it to 2,500 this update: eased from 3,000.
        let (p, h) = height_rule([0.0, 0.0, 3000.0], [0.0, 10.0, 2500.0], 0.0, 5000.0, 75.0, 0.1, false, false, &flat, &|_, _| None);
        assert_eq!(h.then, HeightThen::Eased);
        assert!((p[2] - (3000.0 + 0.1 * (MIN_HEIGHT - 2500.0))).abs() < 0.01, "{p:?}");
        // A cliff 10,000 high from x = 500: the new spot is 10,000 under
        // ground + 1,400, more than the maximum: put where the line meets it.
        let cliff = |x: f32, _: f32| Some(if x < 500.0 { 0.0 } else { 10_000.0 });
        // The drawn surface's line test meets the cliff face at x = 500
        // (Q100 b): the camera goes on that point itself; the wanted height
        // is then the floor grid's there (the top, 10,000) + 1,400.
        let face = |a: [f32; 3], b: [f32; 3]| (a[0] < 500.0 && b[0] >= 500.0).then_some([500.0, 0.0, MIN_HEIGHT]);
        let (p, h) = height_rule([0.0, 0.0, MIN_HEIGHT], [1000.0, 0.0, MIN_HEIGHT], 0.0, 5000.0, 0.0, 0.1, false, false, &cliff, &face);
        assert_eq!((p, h.lift, h.wanted, h.then), ([500.0, 0.0, MIN_HEIGHT], Lift::AlongLine, 10_000.0 + MIN_HEIGHT, HeightThen::Kept));
        // The line meets nothing: it stays at its deep spot, "lifted".
        let (p, h) = height_rule([0.0, 0.0, MIN_HEIGHT], [1000.0, 0.0, MIN_HEIGHT], 0.0, 5000.0, 0.0, 0.1, false, false, &cliff, &|_, _| None);
        assert_eq!((p, h.lift), ([1000.0, 0.0, MIN_HEIGHT], Lift::AlongLineMissed));
    }

    #[test]
    fn swing_keeps_the_distance() {
        let mut c = Camera::new([0.0, 3000.0, 1400.0]);
        let held = Input { mouse_held: true, mouse_x: 1.0, ..Input::default() };
        c.update([0.0; 3], &held, &Flat(0.0)); // first update: no movement
        assert_eq!(c.position, [0.0, 3000.0, 1400.0]);
        c.update([0.0; 3], &held, &Flat(0.0));
        assert!((horizontal(&c, [0.0; 3]) - 3000.0).abs() < 0.5);
        assert!(c.position[0].abs() > 1000.0, "{:?}", c.position);
    }

    #[test]
    fn holding_the_button_still_keeps_the_camera_s_place_relative_to_connor() {
        // Inside the range, so without the button the camera stays put.
        let held = Input { mouse_held: true, ..Input::default() };
        let mut c = Camera::new([0.0, -2000.0, MIN_HEIGHT]);
        c.update([0.0; 3], &Input::default(), &Flat(0.0));
        let off = sub(c.position, Camera::aim_for([0.0; 3]));
        for k in 1..=10 {
            let base = [75.0 * k as f32, 0.0, 0.0];
            c.update(base, &held, &Flat(0.0));
            let now = sub(c.position, Camera::aim_for(base));
            assert!((0..3).all(|i| (now[i] - off[i]).abs() < 1e-2), "{now:?} vs {off:?}");
        }
        // Let go: it stays where it is while he walks on.
        let p = c.position;
        c.update([825.0, 0.0, 0.0], &Input::default(), &Flat(0.0));
        assert_eq!(c.position, p);
        // After a script put it somewhere, holding doesn't pull it back.
        c.position = [5000.0, 0.0, MIN_HEIGHT];
        c.placed();
        c.update([825.0, 0.0, 0.0], &held, &Flat(0.0));
        assert_eq!(c.position, [5000.0, 0.0, MIN_HEIGHT]);
    }

    #[test]
    fn zoom_stays_in_range_and_never_passes_the_aim() {
        let (min, _) = DEFAULT_RANGE;
        let mut c = Camera::new([0.0, 3000.0, MIN_HEIGHT]);
        let zoom_in = Input { mouse_held: true, mouse_forward: 10.0, ..Input::default() };
        c.update([0.0; 3], &zoom_in, &Flat(0.0));
        c.update([0.0; 3], &zoom_in, &Flat(0.0));
        let h = horizontal(&c, [0.0, 0.0, AIM_HEIGHT]);
        assert!((h - horizontal_at(3000.0, min + 1.0)).abs() < 1.0, "{:?}", c.position);
        assert!(c.position[1] > 0.0, "same side: {:?}", c.position);
    }

    #[test]
    fn fixed_mode_keeps_its_distance() {
        // The distance kept is the 3D distance to the aim point when F11
        // is pressed.
        let d = (3000.0f32.powi(2) + (MIN_HEIGHT - AIM_HEIGHT).powi(2)).sqrt();
        let mut c = Camera::new([0.0, 3000.0, MIN_HEIGHT]);
        c.update([0.0; 3], &Input { change_mode: true, ..Input::default() }, &Flat(0.0));
        assert_eq!(c.mode, Mode::Fixed { distance: d });
        // Connor moves 2,000: the camera is put back at that distance, then
        // the height rule moves it up or down, which changes the distance
        // by less than the gap between the aim and the wanted height.
        let r = c.update([2000.0, 0.0, 0.0], &Input::default(), &Flat(0.0));
        assert!((r.distance - d).abs() <= (MIN_HEIGHT - AIM_HEIGHT).abs() + 1.0, "{}", r.distance);
        // Page Up in fixed mode: 125 closer.
        c.update([2000.0, 0.0, 0.0], &Input { tilt_keys: 1, ..Input::default() }, &Flat(0.0));
        assert_eq!(c.mode, Mode::Fixed { distance: d - FIXED_ZOOM_PER_UPDATE });
    }

    #[test]
    fn the_view_looks_0_2_below_the_aim_point_and_passes_connor_at_his_chest() {
        // Camera level with the aim point, 2,500 away (walking range).
        let mut c = Camera::new([0.0, -2500.0, AIM_HEIGHT]);
        c.update([0.0; 3], &Input::default(), &Flat(0.0));
        assert!((c.view_tilt - DEFAULT_TILT).abs() < 1e-5, "{}", c.view_tilt);
        let h = centre_line_height(c.position, c.view_tilt, c.heading, [0.0; 3]).unwrap();
        // 1,400 − 2,500 × tan 0.2 = 893.
        assert!((h - (AIM_HEIGHT - 2500.0 * 0.2f32.tan())).abs() < 1.0, "{h}");
        // Page Up: the player's tilt goes up, the rest follows the aim point.
        c.update([0.0; 3], &Input { tilt_keys: 1, ..Input::default() }, &Flat(0.0));
        assert!((c.view_tilt - (DEFAULT_TILT + TILT_PER_UPDATE)).abs() < 1e-5);
        // From higher up the view tilts further down by the angle to the aim.
        let mut c = Camera::new([0.0, -2500.0, AIM_HEIGHT + 2500.0]);
        c.update([0.0; 3], &Input::default(), &Flat(0.0));
        assert!((c.view_tilt - (DEFAULT_TILT - std::f32::consts::FRAC_PI_4)).abs() < 1e-4, "{}", c.view_tilt);
    }

    #[test]
    fn tilt_keys_and_reset() {
        let mut c = Camera::new([0.0, 3000.0, 1400.0]);
        for _ in 0..15 {
            c.update([0.0; 3], &Input { tilt_keys: 1, ..Input::default() }, &Flat(0.0));
        }
        assert!((c.tilt - (DEFAULT_TILT + 0.225)).abs() < 1e-4, "{}", c.tilt);
        // Connor moves 75 (a walking update): back to default.
        c.update([75.0, 0.0, 0.0], &Input::default(), &Flat(0.0));
        assert_eq!(c.tilt, DEFAULT_TILT);
        c.tilt = 1.0;
        c.update([75.0, 0.0, 0.0], &Input { reset_tilt: true, ..Input::default() }, &Flat(0.0));
        assert_eq!(c.tilt, DEFAULT_TILT);
    }

    /// Upright walls of any height, as 2D segments.
    struct Walls(Vec<([f32; 2], [f32; 2])>);
    impl ViewBlockers for Walls {
        fn first_block(&self, from: [f32; 3], to: [f32; 3]) -> Option<([f32; 3], String)> {
            let mut best: Option<f32> = None;
            for (p, q) in &self.0 {
                let (d, e) = ([to[0] - from[0], to[1] - from[1]], [q[0] - p[0], q[1] - p[1]]);
                let den = d[0] * e[1] - d[1] * e[0];
                if den.abs() < 1e-9 {
                    continue;
                }
                let w = [p[0] - from[0], p[1] - from[1]];
                let t = (w[0] * e[1] - w[1] * e[0]) / den;
                let u = (w[0] * d[1] - w[1] * d[0]) / den;
                if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) && best.is_none_or(|b| t < b) {
                    best = Some(t);
                }
            }
            best.map(|t| (std::array::from_fn(|k| from[k] + (to[k] - from[k]) * t), "wall".into()))
        }
    }

    /// One game update and one camera update with `view`, Connor at (x, y, 0).
    fn step(c: &mut Camera, x: f32, y: f32, input: &Input, view: &dyn ViewBlockers) -> Report {
        let base = [x, y, 0.0];
        let moved = c.last_base.is_some_and(|l| connor_moved((l, 0.0), (base, 0.0)));
        c.tick(moved, base, input.mouse_held);
        c.update_with(Followed { base, facing: 0.0 }, moved, input, &Flat(0.0), Some(view))
    }

    #[test]
    fn standing_still_behind_a_wall_nothing_moves() {
        let wall = Walls(vec![([-5000.0, -1000.0], [5000.0, -1000.0])]);
        let mut c = Camera::new([0.0, -3000.0, MIN_HEIGHT]);
        for _ in 0..5 {
            let r = step(&mut c, 0.0, 0.0, &Input::default(), &wall);
            assert!(r.blocked.is_some() && !r.moving);
        }
        assert_eq!(c.position, [0.0, -3000.0, MIN_HEIGHT]);
    }

    #[test]
    fn walking_with_a_wall_behind_pulls_the_camera_in_100_short() {
        let wall = Walls(vec![([-50000.0, -1000.0], [50000.0, -1000.0])]);
        let mut c = Camera::new([0.0, -3000.0, MIN_HEIGHT]);
        // The first update he moves in doesn't count as moving yet.
        let mut r = step(&mut c, 0.0, 0.0, &Input::default(), &wall);
        for x in [75.0, 150.0] {
            r = step(&mut c, x, 0.0, &Input::default(), &wall);
        }
        assert!(r.moving && r.blocked.is_some());
        let d = r.pulled_in.expect("pulled in");
        // In front of the wall now, 100 short of where the line met it.
        assert!(c.position[1] > -1000.0, "{:?}", c.position);
        assert!(c.swing.is_none());
        assert!((d - r.distance).abs() < 0.01);
    }

    #[test]
    fn the_camera_swings_round_to_look_along_his_path() {
        // A short wall straight between the camera and the aim at update 3.
        let wall = Walls(vec![([-500.0, -1000.0], [500.0, -1000.0])]);
        let mut c = Camera::new([0.0, -3000.0, MIN_HEIGHT]);
        c.set_range(100.0, 50000.0);
        step(&mut c, -2000.0, 0.0, &Input::default(), &wall);
        step(&mut c, -1000.0, 0.0, &Input::default(), &wall);
        let r = step(&mut c, 0.0, 0.0, &Input::default(), &wall);
        assert!(r.blocked.is_some() && r.pulled_in.is_none(), "{r:?}");
        let sw = c.swing.expect("swing started");
        // From straight behind (-90°) towards halfway to A (-1000, 0): -135°, so the
        // swing turns clockwise by 0.66 × 45° per update.
        let az = azimuth(sub(c.position, r.aim));
        assert!((az + 3.0 * std::f32::consts::FRAC_PI_4).abs() < 0.05, "{az}");
        assert!((sw.step + SWING_SHARE * std::f32::consts::FRAC_PI_4).abs() < 0.05, "{sw:?}");
        // He stops; the swing goes on and ends once it reaches or passes
        // the direction he came from (180°).
        let mut updates = 0;
        while c.swing.is_some() && updates < 20 {
            step(&mut c, 0.0, 0.0, &Input::default(), &wall);
            updates += 1;
        }
        assert!(c.swing.is_none() && updates <= 3, "{updates}");
        let az = azimuth(sub(c.position, [0.0, 0.0, AIM_HEIGHT]));
        assert!(wrap(az - std::f32::consts::PI).abs() <= sw.step.abs() + 1e-3, "{az}");
    }

    #[test]
    fn dragging_into_a_wall_creeps_in_5_percent_never_under_the_minimum() {
        let wall = Walls(vec![([-5000.0, -1000.0], [5000.0, -1000.0])]);
        let mut c = Camera::new([0.0, -900.0, MIN_HEIGHT]);
        c.set_range(100.0, 5000.0);
        let zoom_out = Input { mouse_held: true, mouse_forward: -0.2, ..Input::default() };
        step(&mut c, 0.0, 0.0, &zoom_out, &wall); // first update: no movement
        let before = sub(c.position, [0.0, 0.0, AIM_HEIGHT]);
        let r = step(&mut c, 0.0, 0.0, &zoom_out, &wall);
        assert!(r.blocked.is_some());
        let after = sub(c.position, r.aim);
        for k in 0..3 {
            assert!((after[k] - before[k] * DRAG_SHORTEN).abs() < 0.01, "{after:?} vs {before:?}");
        }
        // With the minimum just under the current distance, it stays put.
        c.set_range(length(after) - 1.0, 5000.0);
        let r = step(&mut c, 0.0, 0.0, &zoom_out, &wall);
        assert!(r.blocked.is_some());
        let kept = sub(c.position, r.aim);
        assert!((0..3).all(|k| (kept[k] - after[k]).abs() < 0.01), "{kept:?} vs {after:?}");
    }

    #[test]
    fn a_hit_closer_than_100_keeps_the_camera_in_front() {
        let wall = Walls(vec![([-50000.0, -30.0], [50000.0, -30.0])]);
        let mut c = Camera::new([0.0, -3000.0, MIN_HEIGHT]);
        for x in [0.0, 75.0, 150.0] {
            step(&mut c, x, 0.0, &Input::default(), &wall);
        }
        let d = length(sub(c.position, [150.0, 0.0, AIM_HEIGHT]));
        assert!((d - PULL_IN_MIN).abs() < 0.01, "{d}");
        assert!(c.position[1] < 0.0, "same side as before: {:?}", c.position);
    }

    /// A terrain of `w` × `h` grid points (values row by row from the
    /// bottom, heights × 10), squares 1,024 wide.
    fn terrain(w: usize, h: usize, values: Vec<u8>) -> kq8_data::Terrain {
        let settings = kq8_data::TerrainSettings {
            ground_scale: 10,
            height_scale: 10.0,
            height_image: String::new(),
            floor_image: None,
            material_image: String::new(),
            material_list: String::new(),
            material_direction: None,
            light_scale: 0,
            lightmap_name: None,
            shadowmap_name: None,
            sw_lightmap_name: None,
            sw_shadowmap_name: None,
            haze_distance: None,
            visible_distance: None,
            all: Vec::new(),
        };
        kq8_data::Terrain::new(settings, kq8_data::terrain::Grid::from_rows(w, h, values).unwrap()).unwrap()
    }

    #[test]
    fn the_ground_test_is_exact_per_triangle_and_any_change_of_side_counts() {
        // 3 × 3 squares; one raised grid point (1, 1) at 2,000: the four
        // squares round it slope up to it, each split along its diagonal.
        let mut v = vec![0u8; 16];
        v[4 + 1] = 200;
        let t = terrain(4, 4, v);
        let s = t.settings.square_size();
        let ground = |x: f32, y: f32| t.height_at(x, y).map(|g| g.height);
        // Every hit lies on the ground.
        let check = |from: [f32; 3], to: [f32; 3]| -> Option<[f32; 3]> {
            let hit = ground_line_hit(&ground, s, from, to)?;
            assert!((ground(hit[0], hit[1]).unwrap() - hit[2]).abs() < 0.5, "{hit:?} not on the ground");
            Some(hit)
        };
        // Level at 1,000 along y = 1,024 (a square edge, through the peak):
        // it goes in where the ground reaches 1,000.
        let hit = check([0.0, 1024.0, 1000.0], [3000.0, 1024.0, 1000.0]).expect("blocked");
        assert!((hit[0] - 512.0).abs() < 0.5, "{hit:?}");
        // Slanting across edges and diagonals: nothing nearer than the hit
        // (the line before it is all above the ground).
        let (a, b) = ([10.0, 300.0, 1000.0], [2500.0, 1900.0, 1000.0]);
        let hit = check(a, b).expect("blocked");
        for k in 0..100 {
            let f = k as f32 / 100.0;
            let p: [f32; 3] = std::array::from_fn(|i| a[i] + (hit[i] - a[i]) * f);
            assert!(ground(p[0], p[1]).unwrap() <= p[2] + 0.5, "{p:?} under the ground before the hit {hit:?}");
        }
        // Above the bump: clear.
        assert!(check([0.0, 1024.0, 2100.0], [3000.0, 1024.0, 2100.0]).is_none());
        // Starting under the ground and coming up out of it: blocked where
        // it comes up (Q53 a), not at once.
        let hit = check([1024.0, 1024.0, 1500.0], [1024.0, 3000.0, 1500.0]).expect("comes up");
        assert!(hit[1] > 1024.0 && (hit[2] - 1500.0).abs() < 1e-3, "{hit:?}");
        // Within one triangle, no edge on the way: the end point decides.
        let hit = check([1900.0, 1100.0, 400.0], [1300.0, 1100.0, 1000.0]).expect("end point");
        assert!(hit[0] < 1900.0 && hit[0] > 1300.0, "{hit:?}");
        // Outside the grid: no ground.
        assert!(ground_line_hit(&|_, _| None, s, [0.0, 0.0, 0.0], [3000.0, 0.0, -100.0]).is_none());
    }

    #[test]
    fn moved_needs_more_than_0_1_on_an_axis_or_a_turn() {
        assert!(!connor_moved(([0.0; 3], 0.0), ([0.1, -0.1, 0.1], 0.0)));
        assert!(connor_moved(([0.0; 3], 0.0), ([0.0, 0.0, 0.11], 0.0)));
        assert!(!connor_moved(([0.0; 3], 1.0), ([0.0; 3], 1.00005)));
        assert!(connor_moved(([0.0; 3], 1.0), ([0.0; 3], 1.001)));
    }

    #[test]
    fn still_after_3_updates_without_a_message_and_the_aim_record_reset() {
        let mut c = Camera::new([0.0, 3000.0, MIN_HEIGHT]);
        c.update([0.0; 3], &Input::default(), &Flat(0.0));
        let r = c.update([75.0, 0.0, 0.0], &Input::default(), &Flat(0.0));
        assert!(!r.moving, "the first update of a walk doesn't count as moving");
        assert!(c.moving);
        // He stops: 2 ticks still moving, the 3rd makes him still.
        assert!(!c.tick(false, [75.0, 0.0, 0.0], false));
        assert!(!c.tick(false, [75.0, 0.0, 0.0], false));
        assert!(c.moving);
        assert!(c.tick(false, [75.0, 0.0, 0.0], false));
        assert!(!c.moving);
        assert_eq!(c.prev_aim, Some(Camera::aim_for([75.0, 0.0, 0.0])));
    }

    /// One tick and camera update with Connor at `base` facing `facing`
    /// (no obstacles).
    fn aim_step(c: &mut Camera, base: [f32; 3], facing: f32, input: &Input) -> HeadingStep {
        let moved = c.last_base.is_some_and(|l| connor_moved((l, 0.0), (base, 0.0)));
        c.tick(moved, base, input.mouse_held);
        c.update_with(Followed { base, facing }, moved, input, &Flat(0.0), None).heading.unwrap()
    }

    #[test]
    fn the_view_holds_until_a_quarter_radian_then_catches_up_and_locks() {
        // Connor walks sideways (+x) 75 per update in front of a camera
        // that doesn't move (a wide range): the angle to him keeps growing.
        let mut c = Camera::new([0.0, -3000.0, MIN_HEIGHT]);
        c.set_range(100.0, 1.0e6);
        c.look_at(Camera::aim_for([0.0; 3]));
        let mut states = Vec::new();
        let mut x = 0.0;
        for _ in 0..400 {
            // Facing +x (forward is (sin, −cos) of the facing).
            let h = aim_step(&mut c, [x, 0.0, 0.0], std::f32::consts::FRAC_PI_2, &Input::default());
            states.push((h.after, h.error, h.left));
            x += 75.0;
        }
        // Idle while the error is 0.25 or less (it grows clockwise: Connor
        // goes right, so the error is negative).
        let first = states.iter().position(|s| s.0 != HeadingState::Idle).unwrap();
        assert!(states[..first].iter().all(|s| s.1.abs() <= CATCH_UP_MOVING), "{:?}", &states[..first]);
        assert!(states[first].1 < -CATCH_UP_MOVING && states[first].0 == HeadingState::CatchingUp);
        // Each update of catching up takes back 1.25 × the growth: what is
        // left shrinks, never past 0.26.
        let locked = states.iter().position(|s| s.0 == HeadingState::Locked).expect("locks on");
        assert!(states[first..locked].iter().all(|s| s.2.abs() < 0.26 && s.0 == HeadingState::CatchingUp));
        assert!(states[locked].2.abs() < HEADING_LOCK);
        // Then exactly on him while he walks.
        assert!(states[locked + 1..].iter().all(|s| s.0 == HeadingState::Locked && s.2.abs() < 1e-5), "{:?}", &states[locked..]);
        // He stops: unlocked once he counts as still (3 updates), after
        // that update's exact aim.
        let mut after = Vec::new();
        for _ in 0..4 {
            after.push(aim_step(&mut c, [x - 75.0, 0.0, 0.0], std::f32::consts::FRAC_PI_2, &Input::default()).after);
        }
        assert_eq!(after, [HeadingState::Locked, HeadingState::Locked, HeadingState::Idle, HeadingState::Idle]);
    }

    #[test]
    fn a_big_error_is_cut_to_a_quarter_radian_at_once_then_held() {
        let mut c = Camera::new([0.0, -3000.0, MIN_HEIGHT]);
        c.look_at(Camera::aim_for([0.0; 3]));
        c.heading += 0.8;
        let h = aim_step(&mut c, [0.0; 3], 0.0, &Input::default());
        assert_eq!((h.before, h.after), (HeadingState::Idle, HeadingState::CatchingUp));
        assert!((h.error + 0.8).abs() < 1e-4 && (h.left + CATCH_UP_MOVING).abs() < 1e-4, "{h:?}");
        // Standing still, 0.25 off: back to idle, nothing turns.
        let h = aim_step(&mut c, [0.0; 3], 0.0, &Input::default());
        assert_eq!((h.after, h.turn), (HeadingState::Idle, 0.0));
        assert!((h.left + CATCH_UP_MOVING).abs() < 1e-4);
    }

    #[test]
    fn a_drag_locks_the_view_at_its_angle_and_the_end_of_it_goes_idle() {
        let mut c = Camera::new([0.0, -3000.0, MIN_HEIGHT]);
        c.look_at(Camera::aim_for([0.0; 3]));
        c.heading += 0.1;
        // A fast swing: half a window width per update.
        let swing = Input { mouse_held: true, mouse_x: 0.5, ..Input::default() };
        // Pressing the button (no movement yet) already locks the view at
        // Connor's present angle on screen, 0.1 off (the user's check).
        let heading = c.heading;
        let h = aim_step(&mut c, [0.0; 3], 0.0, &swing);
        assert_eq!(h.after, HeadingState::Locked);
        assert!(h.turn.abs() < 1e-5 && (h.offset - 0.1).abs() < 1e-4, "{h:?}");
        assert!((c.heading - heading).abs() < 1e-5);
        // Each swing: the view turns with the camera by the whole swing, so
        // Connor stays 0.1 off, however fast.
        for _ in 0..2 {
            let h = aim_step(&mut c, [0.0; 3], 0.0, &swing);
            assert!((wrap(h.turn - 0.5 * SWING_PER_UNIT)).abs() < 1e-4 && h.left.abs() < 1e-5, "{h:?}");
            let towards = view_angles(sub(Camera::aim_for([0.0; 3]), c.position)).1;
            assert!((wrap(c.heading - towards) - 0.1).abs() < 1e-4);
        }
        // Held still while he walks: still locked, still 0.1 off.
        let held = Input { mouse_held: true, ..Input::default() };
        let h = aim_step(&mut c, [300.0, 0.0, 0.0], 0.0, &held);
        assert_eq!(h.after, HeadingState::Locked);
        let towards = view_angles(sub(Camera::aim_for([300.0, 0.0, 0.0]), c.position)).1;
        assert!((wrap(c.heading - towards) - 0.1).abs() < 1e-4);
        // Let go: offset 0, idle (he may drift), the heading left where it was.
        let h = aim_step(&mut c, [300.0, 0.0, 0.0], 0.0, &Input::default());
        assert_eq!((h.after, h.offset, h.turn), (HeadingState::Idle, 0.0, 0.0));
    }

    #[test]
    fn the_turn_back_switch_turns_a_third_per_update_then_locks_and_stays() {
        let mut c = Camera::new([0.0, -3000.0, MIN_HEIGHT]);
        c.look_at(Camera::aim_for([0.0; 3]));
        c.heading -= 1.0;
        c.turn_back = true;
        let mut left = Vec::new();
        for _ in 0..10 {
            let h = aim_step(&mut c, [0.0; 3], 0.0, &Input::default());
            left.push((h.after, h.left));
        }
        assert!((left[0].1 - 2.0 / 3.0).abs() < 1e-4 && left[0].0 == HeadingState::TurningBack);
        let lock = left.iter().position(|s| s.0 == HeadingState::Locked).unwrap();
        assert!(left[lock - 1].1 == 0.0, "snapped under 0.063 first: {left:?}");
        // The switch stays on: locked even though he stands still.
        assert!(left[lock..].iter().all(|s| s.0 == HeadingState::Locked));
    }

    #[test]
    fn stepping_back_while_locked_unlocks_the_view() {
        // Facing 0: forward is −Y, his back is +Y.
        let mut c = Camera::new([0.0, 3000.0, MIN_HEIGHT]);
        c.look_at(Camera::aim_for([0.0; 3]));
        let mut y = 0.0;
        for k in 0..5 {
            if k == 2 {
                // Walking (he counts as moving from his 2nd update): lock on.
                c.heading_state = HeadingState::Locked;
            }
            let h = aim_step(&mut c, [0.0, y, 0.0], 0.0, &Input::default());
            if k >= 2 {
                assert_eq!(h.after, HeadingState::Locked, "{h:?}");
            }
            y -= 75.0;
        }
        y += 75.0;
        y += 40.0;
        let h = aim_step(&mut c, [0.0, y, 0.0], 0.0, &Input::default());
        assert_eq!((h.after, h.switched), (HeadingState::Idle, Some(true)));
    }

    #[test]
    fn one_follow_finding_both_leaves_the_turn_back_switch_off() {
        // Over 0.4 rad off: on; farther than the maximum too: off (Q100 c).
        assert!(follow_switch(false, 0.5, 2000.0, 2500.0));
        assert!(!follow_switch(false, 0.5, 3000.0, 2500.0));
        assert!(!follow_switch(true, 0.1, 3000.0, 2500.0));
        // Neither: left as it was.
        assert!(follow_switch(true, 0.1, 2000.0, 2500.0));
        assert!(!follow_switch(false, -0.3, 2000.0, 2500.0));
    }

    #[test]
    fn set_range_refuses_min_not_below_max() {
        let mut c = Camera::new([0.0; 3]);
        assert!(!c.set_range(2500.0, 1000.0));
        assert_eq!(c.range, DEFAULT_RANGE);
        assert!(c.set_range(1000.0, 2500.0));
    }

    #[test]
    fn camera_shake_envelope_wave_and_reset() {
        let mut s = CameraShake::new(2.0, 0.02, 2.0, 0.03, 5.0);
        let mut peak_x = 0.0f32;
        let mut steps = Vec::new();
        for _ in 0..30 {
            let step = s.step();
            let ShakeStep::Active { pitch, yaw } = step else { panic!("expected active step") };
            peak_x = peak_x.max(s.cur_x);
            steps.push((pitch, yaw, s.cur_x, s.cur_z));
        }
        assert_eq!(s.tick, 30);
        assert!((peak_x - 0.02).abs() < 1e-6, "peak cur_x {peak_x}");
        assert!(s.cur_x.abs() < 1e-5 && s.cur_z.abs() < 1e-5, "envelope returns to zero: {}, {}", s.cur_x, s.cur_z);
        // Tick 1 uses t = 1 and frequency factor 0.293.
        let want_pitch_1 = (2.0 * 1.0 * 0.293f32).sin() * (0.02 / 15.0);
        assert!((steps[0].0 - want_pitch_1).abs() < 1e-6);
        assert_eq!(s.step(), ShakeStep::Ended);
        assert_eq!((s.tick, s.cur_x, s.cur_z), (0, 0.0, 0.0));
        assert_eq!(CameraShake::first_person_angles(ShakeStep::Ended), (-0.175, 0.0, 3.14));
    }

    #[test]
    fn camera_new_height_defaults() {
        let c = Camera::new([0.0, 3000.0, MIN_HEIGHT]);
        assert_eq!(c.aim_height, 1400.0);
        assert_eq!(c.default_height, 1400.0);
        assert_eq!(c.follow_height, 1400.0);
        assert_eq!(c.alt_height, 2800.0);
        assert_eq!(c.alt_height, DEFAULT_ALT_HEIGHT);
    }

    #[test]
    fn set_height_switches_follow_height_leaving_aim_and_range_unchanged() {
        let mut c = Camera::new([0.0, 3000.0, MIN_HEIGHT]);
        let aim_before = Camera::aim_for([100.0, 200.0, 300.0]);
        let aim_point_before = c.aim_point([100.0, 200.0, 300.0]);
        let range_before = c.range;
        assert_eq!(c.set_height(true), (1400.0, 2800.0));
        assert_eq!(c.follow_height, 2800.0);
        assert_eq!(c.aim_height, 1400.0);
        assert_eq!(Camera::aim_for([100.0, 200.0, 300.0]), aim_before);
        assert_eq!(c.aim_point([100.0, 200.0, 300.0]), aim_point_before);
        assert_eq!(c.range, range_before);
        assert_eq!(c.set_height(false), (2800.0, 1400.0));
        assert_eq!(c.follow_height, 1400.0);
        assert_eq!(c.aim_height, 1400.0);
        assert_eq!(Camera::aim_for([100.0, 200.0, 300.0]), aim_before);
        assert_eq!(c.aim_point([100.0, 200.0, 300.0]), aim_point_before);
        assert_eq!(c.range, range_before);
    }

    #[test]
    fn set_height2_only_updates_alt_height() {
        let mut c = Camera::new([10.0, 3000.0, 1450.0]);
        let pos_before = c.position;
        let follow_before = c.follow_height;
        c.set_height2(2000.0);
        assert_eq!(c.alt_height, 2000.0);
        assert_eq!(c.follow_height, follow_before);
        assert_eq!(c.position, pos_before);
    }

    #[test]
    fn follow_update_after_set_height_uses_alt_height_in_height_rule() {
        let mut c = Camera::new([0.0, 3000.0, MIN_HEIGHT]);
        assert_eq!(c.set_height(true), (1400.0, 2800.0));
        let r = c.update([0.0; 3], &Input::default(), &Flat(0.0));
        let h = r.height.expect("height rule ran");
        assert_eq!(h.wanted, DEFAULT_ALT_HEIGHT);
        assert_eq!(c.position[2], DEFAULT_ALT_HEIGHT);
    }

    #[test]
    fn fp_yaw_and_offset_match_connor_forward_at_cardinal_angles() {
        use std::f32::consts::{FRAC_PI_2, PI};
        let cases = [
            (0.0f32, [0.0, -1.0, 0.0], [0.0, 50.0, 1200.0]),
            (FRAC_PI_2, [1.0, 0.0, 0.0], [-50.0, 0.0, 1200.0]),
            (PI, [0.0, 1.0, 0.0], [0.0, -50.0, 1200.0]),
            (-FRAC_PI_2, [-1.0, 0.0, 0.0], [50.0, 0.0, 1200.0]),
        ];
        for (yaw, expected_fwd, expected_off) in cases {
            let mut c = Camera::new([0.0, 3000.0, MIN_HEIGHT]);
            c.enter_first_person([100.0, 200.0, 300.0], yaw);
            let look = view_direction(0.0, c.heading);
            for k in 0..3 {
                assert!((look[k] - expected_fwd[k]).abs() < 1e-5, "yaw {yaw}: look {look:?} vs {expected_fwd:?}");
                assert!((c.position[k] - (expected_off[k] + [100.0, 200.0, 300.0][k])).abs() < 1e-4, "yaw {yaw}: pos {:?}", c.position);
            }
        }
    }

    #[test]
    fn fp_slope_tilt_flat_uphill_downhill_sideways_and_air_grace() {
        let mut off = 5u32;
        assert_eq!(compute_slope_tilt(true, [0.0, 0.0, 1.0], 0.0, 0.25, &mut off), 0.0);
        assert_eq!(off, 0);
        // Very steep / downward normal guarded to 0.
        assert_eq!(compute_slope_tilt(true, [0.0, 1.0, 0.0], 0.0, 0.25, &mut off), 0.0);
        assert_eq!(compute_slope_tilt(true, [0.0, 0.0, -1.0], 0.0, 0.25, &mut off), 0.0);

        // Connor faces -Y (yaw 0). A hill rising in -Y has normal tilted toward +Y.
        let s = 0.3f32.sin();
        let c = 0.3f32.cos();
        let uphill = compute_slope_tilt(true, [0.0, s, c], 0.0, 0.0, &mut off);
        assert!(uphill < 0.0, "uphill slope_tilt should be negative so player_tilt - s looks up: {uphill}");
        let downhill = compute_slope_tilt(true, [0.0, -s, c], 0.0, 0.0, &mut off);
        assert!((downhill + uphill).abs() < 1e-6, "downhill should mirror uphill: {downhill} vs {uphill}");
        let sideways = compute_slope_tilt(true, [s, 0.0, c], 0.0, 0.0, &mut off);
        assert!(sideways.abs() < 1e-6, "sideways slope should be 0: {sideways}");

        // Airborne grace: holds for updates 1, 2, 3, resets on 4.
        for expected_off in 1..=3 {
            let held = compute_slope_tilt(false, [0.0, 0.0, 1.0], 0.0, uphill, &mut off);
            assert_eq!(off, expected_off);
            assert_eq!(held, uphill);
        }
        let reset = compute_slope_tilt(false, [0.0, 0.0, 1.0], 0.0, uphill, &mut off);
        assert_eq!(off, 4);
        assert_eq!(reset, 0.0);
    }

    #[test]
    fn enhanced_fp_keeps_player_pitch_on_slopes_and_in_air() {
        let mut camera = Camera::new([0.0; 3]);
        let uphill = [0.0, 0.3f32.sin(), 0.3f32.cos()];
        let downhill = [0.0, -uphill[1], uphill[2]];
        let input = Input::default();
        camera.enter_first_person([0.0; 3], 0.0);
        let classic = camera.update_first_person([0.0; 3], 0.0, true, uphill, &input, 0.0);
        assert!(classic.slope_tilt < 0.0);

        camera.set_enhanced_1p(true);
        camera.set_fp_tilt(0.25);
        for (height, on_ground, normal) in [
            (200.0, false, uphill),
            (300.0, true, uphill),
            (100.0, true, downhill),
        ] {
            let step = camera.update_first_person([0.0, -100.0, height], 0.0, on_ground, normal, &input, 100.0);
            assert_eq!(step.eye_pos[2], height + 1200.0);
            assert_eq!(camera.fp_slope_tilt(), 0.0);
            assert_eq!(step.slope_tilt, 0.0);
            assert_eq!(step.effective_pitch, 0.25);
            assert_eq!(camera.view_tilt, 0.25);
        }
    }

    #[test]
    fn fp_controls_mouse_page_keys_home_move_reset_and_fixed_mode() {
        let mut c = Camera::new([0.0, 3000.0, MIN_HEIGHT]);
        c.mode = Mode::Fixed { distance: 2500.0 };
        c.enter_first_person([0.0; 3], 0.0);
        assert_eq!(c.fp_tilt(), FP_ENTRY_TILT);

        // First frame of mouse hold produces zero delta; horizontal is always ignored.
        let m1 = Input { mouse_held: true, mouse_x: 0.5, mouse_forward: 0.2, ..Input::default() };
        c.update_first_person([0.0; 3], 0.0, true, [0.0, 0.0, 1.0], &m1, 0.0);
        assert_eq!(c.fp_tilt(), FP_ENTRY_TILT);
        assert!((c.heading - FP_YAW_OFFSET).abs() < 1e-5);

        let step = c.update_first_person([0.0; 3], 0.0, true, [0.0, 0.0, 1.0], &m1, 0.0);
        assert!((step.player_tilt - (FP_ENTRY_TILT - 0.2)).abs() < 1e-5);
        assert!((c.heading - FP_YAW_OFFSET).abs() < 1e-5, "mouse_x must be ignored in FP");

        // Releasing clears mouse_was_held.
        c.update_first_person([0.0; 3], 0.0, true, [0.0, 0.0, 1.0], &Input::default(), 0.0);

        // Page Up/Down work even in Mode::Fixed.
        let before = c.fp_tilt();
        c.update_first_person([0.0; 3], 0.0, true, [0.0, 0.0, 1.0], &Input { tilt_keys: 1, ..Input::default() }, 0.0);
        assert!((c.fp_tilt() - (before + TILT_PER_UPDATE)).abs() < 1e-5);

        // Home snaps to DEFAULT_TILT (-0.2).
        c.update_first_person([0.0; 3], 0.0, true, [0.0, 0.0, 1.0], &Input { reset_tilt: true, ..Input::default() }, 0.0);
        assert_eq!(c.fp_tilt(), DEFAULT_TILT);

        // Move > 10 snaps back to DEFAULT_TILT when not tilting.
        c.update_first_person([0.0; 3], 0.0, true, [0.0, 0.0, 1.0], &Input { tilt_keys: 1, ..Input::default() }, 0.0);
        assert!(c.fp_tilt() != DEFAULT_TILT);
        c.update_first_person([0.0; 3], 0.0, true, [0.0, 0.0, 1.0], &Input::default(), MOVE_RESETS_TILT + 1.0);
        assert_eq!(c.fp_tilt(), DEFAULT_TILT);

        // Effective pitch is clamped to [FP_TILT_MIN, FP_TILT_MAX].
        let mut c2 = Camera::new([0.0, 3000.0, MIN_HEIGHT]);
        c2.enter_first_person([0.0; 3], 0.0);
        let up = Input { tilt_keys: 1, ..Input::default() };
        for _ in 0..200 {
            c2.update_first_person([0.0; 3], 0.0, true, [0.0, 0.0, 1.0], &up, 0.0);
        }
        assert_eq!(c2.fp_tilt(), FP_TILT_MAX);
        let st = c2.update_first_person([0.0; 3], 0.0, true, [0.0, 0.5, 0.866], &Input::default(), 0.0);
        assert_eq!(st.effective_pitch, FP_TILT_MAX);
    }

    #[test]
    fn fp_enter_exit_restores_3p_and_set_height_leaves_eye_untouched() {
        let mut c = Camera::new([0.0, 3000.0, MIN_HEIGHT]);
        c.update([0.0; 3], &Input::default(), &Flat(0.0));
        let saved_pos = c.position;
        let saved_heading = c.heading;
        let saved_tilt = c.tilt;
        let saved_view_tilt = c.view_tilt;

        c.enter_first_person([0.0; 3], 0.5);
        assert!(c.is_first_person());
        let fp_pos = c.position;
        let fp_vt = c.view_tilt;
        assert_eq!(c.set_height(true), (MIN_HEIGHT, DEFAULT_ALT_HEIGHT));
        assert_eq!(c.position, fp_pos);
        assert_eq!(c.view_tilt, fp_vt);

        assert!(!c.exit_first_person([0.0; 3], 0.5));
        assert!(!c.is_first_person());
        assert_eq!(c.position, saved_pos);
        assert_eq!(c.heading, saved_heading);
        assert_eq!(c.tilt, saved_tilt);
        assert_eq!(c.view_tilt, saved_view_tilt);
        assert_eq!(c.follow_height, DEFAULT_ALT_HEIGHT);

        // If Connor walked while in FP, exit restores the saved 3P offset relative to new position.
        c.enter_first_person([0.0; 3], 0.0);
        assert!(!c.exit_first_person([1000.0, -500.0, 0.0], 0.0));
        assert_eq!(c.position, [saved_pos[0] + 1000.0, saved_pos[1] - 500.0, saved_pos[2]]);
    }

    #[test]
    fn returning_from_a_loaded_first_person_pose_seeds_a_third_person_view() {
        let base = [1200.0, 1600.0, 30.0];
        let yaw = std::f32::consts::FRAC_PI_2;
        for enhanced in [false, true] {
            let mut c = Camera::new(fp_eye_position(base, yaw));
            c.set_enhanced_3p(enhanced);
            c.set_first_person_flag(true);
            c.range = (1000.0, 2200.0);
            c.mode = Mode::Fixed { distance: 1000.0 };

            assert!(c.exit_first_person(base, yaw));
            assert!(!c.is_first_person());
            assert_eq!(c.mode, Mode::Fixed { distance: 2200.0 });
            let offset = sub(c.position, c.aim_point(base));
            assert!(offset[0] < -2100.0 && offset[1].abs() < 0.001);
            assert!((length(offset) - 2200.0).abs() < 0.001);

            let report = c.update_with(Followed { base, facing: yaw }, false, &Input::default(), &Flat(base[2]), None);
            assert!((report.distance - 2200.0).abs() < 0.001);
            assert!(c.position[0] < base[0] - 2100.0);
        }
    }

    #[test]
    fn classic_third_person_return_checks_walls_even_when_connor_stands_still() {
        let base = [0.0; 3];
        let mut c = Camera::new(fp_eye_position(base, 0.0));
        c.set_first_person_flag(true);
        assert!(c.exit_first_person(base, 0.0));
        c.not_moved(base);
        let wall = WallAtY { y: 1800.0, name: "wall behind Connor" };
        let report = c.update_with(Followed { base, facing: 0.0 }, false, &Input::default(), &Flat(0.0), Some(&wall));
        assert!(!report.moving);
        assert_eq!(report.blocked.map(|(_, name)| name), Some("wall behind Connor".into()));
        assert!((report.distance - (wall.y - PULL_IN_MARGIN)).abs() < 0.001);
        assert!(c.position[1] < wall.y);
    }

    struct WallAtY {
        y: f32,
        name: &'static str,
    }
    impl ViewBlockers for WallAtY {
        fn first_block(&self, from: [f32; 3], to: [f32; 3]) -> Option<([f32; 3], String)> {
            let dy = to[1] - from[1];
            if dy.abs() < 1e-6 {
                return None;
            }
            let t = (self.y - from[1]) / dy;
            if (0.0..=1.0).contains(&t) {
                Some((std::array::from_fn(|k| from[k] + (to[k] - from[k]) * t), self.name.into()))
            } else {
                None
            }
        }
    }

    struct GrazingWall {
        x_min: f32,
        y_hit: f32,
    }
    impl ViewBlockers for GrazingWall {
        fn first_block(&self, from: [f32; 3], to: [f32; 3]) -> Option<([f32; 3], String)> {
            let dy = to[1] - from[1];
            if dy.abs() < 1e-6 {
                return None;
            }
            let t = (self.y_hit - from[1]) / dy;
            if (0.0..=1.0).contains(&t) {
                let hit: [f32; 3] = std::array::from_fn(|k| from[k] + (to[k] - from[k]) * t);
                if hit[0] >= self.x_min {
                    return Some((hit, "grazing_wall".into()));
                }
            }
            None
        }
    }

    #[test]
    fn enhanced_3p_orbits_yaw_and_pitch_and_clamps_pitch() {
        let mut c = Camera::new([0.0, 3000.0, AIM_HEIGHT]);
        c.set_enhanced_3p(true);
        let base = [0.0; 3];
        // First tick arms mouse_was_held without moving orbit.
        let hold = Input { mouse_held: true, mouse_x: -0.2, mouse_forward: -0.1, ..Input::default() };
        c.update_with(Followed { base, facing: 0.0 }, false, &hold, &Flat(-5000.0), None);
        let yaw0 = c.heading;
        let pitch0 = c.view_tilt;

        // Second tick orbits right (negative mouse_x) and pitches up (negative mouse_forward).
        c.update_with(Followed { base, facing: 0.0 }, false, &hold, &Flat(-5000.0), None);
        assert!(wrap(c.heading - yaw0) < -0.5, "mouse right should swing yaw clockwise: {} -> {}", yaw0, c.heading);
        assert!(c.view_tilt > pitch0 + 0.1, "mouse up should look up: {} -> {}", pitch0, c.view_tilt);

        // Extreme downward/upward pitch clamps safely inside [ENHANCED_PITCH_MIN, ENHANCED_PITCH_MAX] + ENHANCED_VIEW_TILT_OFFSET.
        let up = Input { mouse_held: true, mouse_forward: -10.0, ..Input::default() };
        c.update_with(Followed { base, facing: 0.0 }, false, &up, &Flat(-5000.0), None);
        assert!((c.view_tilt - (ENHANCED_PITCH_MAX + ENHANCED_VIEW_TILT_OFFSET)).abs() < 1e-3, "pitch max clamp: {}", c.view_tilt);
        let down = Input { mouse_held: true, mouse_forward: 10.0, ..Input::default() };
        c.update_with(Followed { base, facing: 0.0 }, false, &down, &Flat(-5000.0), None);
        assert!((c.view_tilt - (ENHANCED_PITCH_MIN + ENHANCED_VIEW_TILT_OFFSET)).abs() < 1e-3, "pitch min clamp: {}", c.view_tilt);
    }

    #[test]
    fn enhanced_3p_trails_behind_only_during_unassisted_horizontal_movement() {
        let mut c = Camera::new([3000.0, 0.0, AIM_HEIGHT + 900.0]);
        c.set_enhanced_3p(true);
        let ground = Flat(-5000.0);
        let idle = Input::default();
        let mut followed = Followed { base: [0.0; 3], facing: 0.0 };
        c.update_with(followed, false, &idle, &ground, None);
        let start_yaw = c.orbit_yaw;
        let pitch = c.orbit_pitch;
        let zoom = c.orbit_distance;

        // Turning in place and rising vertically still send a move message.
        followed.facing = 0.2;
        c.update_with(followed, true, &idle, &ground, None);
        followed.base[2] = 200.0;
        c.update_with(followed, true, &idle, &ground, None);
        assert_eq!(c.orbit_yaw, start_yaw);

        // Give the player's orbit control and a scripted move priority over trailing.
        for input in [
            Input { mouse_held: true, ..idle },
            Input { suspend_orbit_trailing: true, ..idle },
        ] {
            followed.base[1] -= 75.0;
            c.update_with(followed, true, &input, &ground, None);
            assert_eq!(c.orbit_yaw, start_yaw);
        }

        let behind = wrap(followed.facing + std::f32::consts::PI);
        followed.base[1] -= 75.0;
        c.update_with(followed, true, &idle, &ground, None);
        let first_step = wrap(c.orbit_yaw - start_yaw);
        assert!(first_step.abs() > 0.0 && first_step.abs() <= ENHANCED_TRAIL_MAX_STEP + 1e-6);
        assert!(wrap(behind - c.orbit_yaw).abs() < wrap(behind - start_yaw).abs());

        let stopped_yaw = c.orbit_yaw;
        c.update_with(followed, false, &idle, &ground, None);
        assert_eq!(c.orbit_yaw, stopped_yaw);
        for _ in 0..90 {
            followed.base[1] -= 75.0;
            c.update_with(followed, true, &idle, &ground, None);
        }
        assert!(wrap(behind - c.heading).abs() < 1e-5);
        assert_eq!(c.orbit_pitch, pitch);
        assert_eq!(c.orbit_distance, zoom);
    }

    #[test]
    fn enhanced_3p_trails_across_the_yaw_wrap_by_the_shortest_route() {
        use std::f32::consts::PI;
        let mut c = Camera::new([0.0, 3000.0, AIM_HEIGHT]);
        c.set_enhanced_3p(true);
        let input = Input::default();
        let ground = Flat(-5000.0);
        c.update_with(Followed { base: [0.0; 3], facing: 0.0 }, false, &input, &ground, None);
        let start_yaw = -PI + 0.15;
        c.orbit_yaw = start_yaw;

        c.update_with(Followed { base: [0.0, -75.0, 0.0], facing: -0.15 }, true, &input, &ground, None);
        let turn = wrap(c.orbit_yaw - start_yaw);
        assert!(turn < 0.0 && turn > -ENHANCED_TRAIL_MAX_STEP);
        assert!(wrap((PI - 0.15) - c.orbit_yaw).abs() < 0.3);
    }

    #[test]
    fn enhanced_3p_scroll_zooms_in_and_out_within_range() {
        let mut c = Camera::new([0.0, 3000.0, AIM_HEIGHT]);
        c.set_enhanced_3p(true);
        let base = [0.0; 3];
        c.update_with(Followed { base, facing: 0.0 }, false, &Input::default(), &Flat(-5000.0), None);
        let d0 = length(sub(c.position, Camera::aim_for(base)));
        assert!((d0 - 3000.0).abs() < 1.0);

        // Zoom in far past min -> clamped to ENHANCED_MIN_DISTANCE (900).
        let zoom_in = Input { mouse_scroll: 20.0, ..Input::default() };
        c.update_with(Followed { base, facing: 0.0 }, false, &zoom_in, &Flat(-5000.0), None);
        assert!((length(sub(c.position, Camera::aim_for(base))) - ENHANCED_MIN_DISTANCE).abs() < 1.0);

        // Zoom out far past max -> orbit_distance clamped to range.1 (5000), easing out smoothly.
        let zoom_out = Input { mouse_scroll: -40.0, ..Input::default() };
        c.update_with(Followed { base, facing: 0.0 }, false, &zoom_out, &Flat(-5000.0), None);
        let d1 = length(sub(c.position, Camera::aim_for(base)));
        assert!(d1 > ENHANCED_MIN_DISTANCE && d1 < DEFAULT_RANGE.1, "should ease smoothly out: {d1}");
        for _ in 0..50 {
            c.update_with(Followed { base, facing: 0.0 }, false, &Input::default(), &Flat(-5000.0), None);
        }
        assert!((length(sub(c.position, Camera::aim_for(base))) - DEFAULT_RANGE.1).abs() < 2.0);
    }

    #[test]
    fn modern_hold_resumes_without_drift_and_shake_is_draw_only() {
        let mut cam = Camera::new([3000.0, 0.0, AIM_HEIGHT + 1200.0]);
        cam.set_camera_style(CameraStyle::Modern);
        let follow = Followed { base: [0.0; 3], facing: 0.0 };
        let ground = Flat(-5000.0);
        let input = Input::default();
        cam.modern_frame(follow, false, &input, &ground, None, 0.05);
        let before = (cam.view_tilt, cam.heading);
        cam.hold = true;
        let height = cam.position[2];
        let report = cam.update_with(follow, true, &input, &ground, None);
        assert!(report.events.iter().any(|e| e.contains("hold:")));
        assert_eq!(cam.position[2], height);
        cam.hold = false;
        cam.heading = before.1 + 0.1;
        cam.view_tilt = before.0 + 0.1;
        cam.shaking = true;
        cam.shake_yaw = 0.2;
        cam.modern_frame(follow, false, &input, &ground, None, 0.01);
        assert!((cam.view_tilt - before.0).abs() < 0.001);
        assert!(wrap(cam.heading - before.1).abs() < 0.001);
        let delta = wrap(cam.modern_draw_angles().1 - cam.heading);
        assert!(delta > 0.0 && delta < 0.2);
        cam.reset_loaded_view();
        cam.heading = before.1 + 0.15;
        cam.modern_frame(follow, false, &input, &ground, None, 0.0);
        assert!((wrap(cam.heading - before.1) - 0.15).abs() < 0.001);
    }

    #[test]
    fn modern_recentering_advances_on_frames_without_double_counting_ticks() {
        let mut cam = Camera::new([3000.0, 0.0, AIM_HEIGHT + 1200.0]);
        cam.set_camera_style(CameraStyle::Modern);
        let target = Followed { base: [0.0; 3], facing: cam.heading - std::f32::consts::FRAC_PI_2 };
        let flat = Flat(-5000.0);
        cam.update_with(target, false, &Input { reset_tilt: true, ..Default::default() }, &flat, None);
        let before = cam.heading;
        cam.update_with(target, false, &Input::default(), &flat, None);
        assert_eq!(before, cam.heading);
        cam.modern_frame(target, false, &Input::default(), &flat, None, 1.0 / 60.0);
        assert!(wrap(cam.heading - before) > 0.0);
        let after = cam.heading;
        cam.update_with(target, false, &Input::default(), &flat, None);
        assert_eq!(after, cam.heading);
    }

    #[test]
    fn enhanced_3p_home_centers_behind_connor_and_resets_pitch() {
        let mut c = Camera::new([3000.0, 0.0, AIM_HEIGHT + 1200.0]);
        c.set_enhanced_3p(true);
        let base = [0.0; 3];
        let facing = std::f32::consts::FRAC_PI_2;
        let r = c.update_with(
            Followed { base, facing },
            false,
            &Input { reset_tilt: true, ..Input::default() },
            &Flat(-5000.0),
            None,
        );
        assert!(r.events.iter().any(|e| e.contains("centered behind Connor")));
        assert!((c.view_tilt - (ENHANCED_DEFAULT_PITCH + ENHANCED_VIEW_TILT_OFFSET)).abs() < 1e-3);
        let expected_yaw = wrap(facing + std::f32::consts::PI);
        assert!(wrap(c.heading - expected_yaw).abs() < 1e-3, "got {} expected {}", c.heading, expected_yaw);
    }

    #[test]
    fn enhanced_3p_wall_avoidance_pulls_in_immediately_and_recovers_smoothly_without_corrupting_orbit() {
        let mut c = Camera::new([0.0, 3000.0, AIM_HEIGHT]);
        c.set_enhanced_3p(true);
        let base = [0.0; 3];
        c.update_with(Followed { base, facing: 0.0 }, false, &Input::default(), &Flat(-5000.0), None);

        // Wall at y = 1200 pulls the camera in immediately with ENHANCED_WALL_MARGIN.
        let wall = WallAtY { y: 1200.0, name: "stone_wall" };
        let r = c.update_with(Followed { base, facing: 0.0 }, false, &Input::default(), &Flat(-5000.0), Some(&wall));
        assert!(r.blocked.is_some());
        let expected = 1200.0 - ENHANCED_WALL_MARGIN;
        assert!((length(sub(c.position, Camera::aim_for(base))) - expected).abs() < 1.0);
        assert!(c.enhanced_3p_needs_update());

        // Once clear, first tick eases smoothly part-way back toward 3000 without snapping or drifting yaw/pitch.
        let r2 = c.update_with(Followed { base, facing: 0.0 }, false, &Input::default(), &Flat(-5000.0), None);
        let d_after_1 = length(sub(c.position, Camera::aim_for(base)));
        let want_after_1 = expected + (3000.0 - expected) * ENHANCED_RECOVER_RATE;
        assert!((d_after_1 - want_after_1).abs() < 1.0, "got {d_after_1} expected {want_after_1}");
        assert!(r2.blocked.is_none());

        for _ in 0..50 {
            c.update_with(Followed { base, facing: 0.0 }, false, &Input::default(), &Flat(-5000.0), None);
        }
        assert!((length(sub(c.position, Camera::aim_for(base))) - 3000.0).abs() < 2.0);
        assert!(!c.enhanced_3p_needs_update());
    }

    #[test]
    fn enhanced_3p_whisker_ray_avoids_grazing_wall_and_ground_clearance_lifts_camera() {
        let mut c = Camera::new([0.0, 3000.0, AIM_HEIGHT]);
        c.set_enhanced_3p(true);
        let base = [0.0; 3];
        c.update_with(Followed { base, facing: 0.0 }, false, &Input::default(), &Flat(-5000.0), None);

        // Center ray (x=0) misses, but +right whisker (x=120 at y=3000) grazes wall at y=1500.
        let wall = GrazingWall { x_min: 50.0, y_hit: 1500.0 };
        let r = c.update_with(Followed { base, facing: 0.0 }, false, &Input::default(), &Flat(-5000.0), Some(&wall));
        assert_eq!(r.blocked.as_ref().map(|(_, w)| w.as_str()), Some("grazing_wall"));
        assert!((r.distance - (1500.0 - ENHANCED_WALL_MARGIN)).abs() < 1.0);

        // Ground at z=2500 under camera lifts it to 2500 + ENHANCED_GROUND_CLEARANCE and aims back at aim point.
        let mut c2 = Camera::new([0.0, 3000.0, AIM_HEIGHT]);
        c2.set_enhanced_3p(true);
        c2.update_with(Followed { base, facing: 0.0 }, false, &Input::default(), &Flat(2500.0), None);
        assert!((c2.position[2] - (2500.0 + ENHANCED_GROUND_CLEARANCE)).abs() < 1e-3);
        let (expected_vt, _) = view_angles(sub(Camera::aim_for(base), c2.position));
        assert!((c2.view_tilt - (expected_vt + ENHANCED_VIEW_TILT_OFFSET).clamp(-TILT_LIMIT, TILT_LIMIT)).abs() < 1e-4);
    }

    #[test]
    fn enhanced_3p_syncs_from_saved_pose_without_snapping() {
        let pos = [1800.0, 1800.0, AIM_HEIGHT + 900.0];
        let mut c = Camera::new(pos);
        c.set_enhanced_3p(true);
        c.last_base = Some([0.0, 75.0, 0.0]);
        c.placed();
        c.update_with(Followed { base: [0.0; 3], facing: 0.0 }, true, &Input::default(), &Flat(-5000.0), None);
        assert!((c.position[0] - pos[0]).abs() < 1.0);
        assert!((c.position[1] - pos[1]).abs() < 1.0);
        assert!((c.position[2] - pos[2]).abs() < 1.0);
    }
}
