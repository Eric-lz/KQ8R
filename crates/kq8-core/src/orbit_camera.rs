//! Adapted from ksavila/KQ8-REA at a6bc30c0. See docs/DESIGN.md.
//! The Modern third-person camera (M8, ours; not in the original): an
//! over-the-shoulder view the mouse turns freely. Only the maths; the
//! viewer decides when it draws. Angles are those of
//! [`crate::camera::view_direction`]: heading 0 looks along +Y,
//! anticlockwise positive; tilt positive looks up.

use crate::camera::{view_direction, wrap, ViewBlockers};

type V3 = [f32; 3];

/// The point the view turns round, above Connor's feet (his box is 1,300).
pub const PIVOT_HEIGHT: f32 = 1450.0;
/// Sideways offset, so Connor does not stand behind the crosshair.
pub const SHOULDER: f32 = 450.0;
pub const DEFAULT_DISTANCE: f32 = 3000.0;
pub const DISTANCE: (f32, f32) = (1200.0, 5000.0);
pub const TILT: (f32, f32) = (-1.2, 0.9);
pub const START_TILT: f32 = -0.2;
/// Radians for a mouse movement of one window height.
pub const LOOK_PER_WINDOW: f32 = 1.8;
/// Distance kept from whatever blocks the view.
const MARGIN: f32 = 150.0;
/// Half the size of the small window of test lines round the camera.
const PROBE: f32 = 110.0;
/// Easing speeds, per second.
const EASE_OUT: f32 = 5.0;
const EASE_HEIGHT: f32 = 16.0;
const EASE_CENTRE: f32 = 10.0;
/// A jump longer than this in one frame is a teleport: no easing.
const TELEPORT: f32 = 1500.0;
/// Clicks start this far in front of the camera's side of Connor.
const PICK_BEFORE_PIVOT: f32 = 300.0;

#[derive(Debug, Clone)]
pub struct Rig {
    pub yaw: f32,
    pub tilt: f32,
    /// The distance the player chose.
    pub zoom: f32,
    distance: f32,
    shoulder: f32,
    pivot: Option<V3>,
    centre_on: Option<f32>,
}

/// Where the camera is this frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Pose {
    pub eye: V3,
    pub tilt: f32,
    pub heading: f32,
    /// How far along the view line a click starts testing.
    pub pick_start: f32,
    /// Distance behind the shoulder point, and what shortened it.
    pub distance: f32,
    pub blocked: Option<String>,
}

fn add(a: V3, b: V3, t: f32) -> V3 {
    std::array::from_fn(|k| a[k] + b[k] * t)
}

fn distance(a: V3, b: V3) -> f32 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt()
}

fn ease(rate: f32, dt: f32) -> f32 {
    1.0 - (-rate * dt.max(0.0)).exp()
}

impl Default for Rig {
    fn default() -> Self {
        Rig { yaw: 0.0, tilt: START_TILT, zoom: DEFAULT_DISTANCE, distance: DEFAULT_DISTANCE, shoulder: SHOULDER, pivot: None, centre_on: None }
    }
}

impl Rig {
    /// Takes over from another camera looking along these angles.
    pub fn take_over(&mut self, heading: f32, tilt: f32) {
        self.yaw = wrap(heading);
        self.tilt = tilt.clamp(-0.6, 0.3);
        self.distance = self.zoom;
        self.shoulder = SHOULDER;
        self.pivot = None;
        self.centre_on = None;
    }

    /// Mouse movement in window heights: right turns right, down looks down.
    pub fn look(&mut self, right: f32, down: f32) {
        self.turn(right * LOOK_PER_WINDOW, down * LOOK_PER_WINDOW);
    }

    /// The same in radians.
    pub fn turn(&mut self, right: f32, down: f32) {
        if !(right.is_finite() && down.is_finite()) || (right == 0.0 && down == 0.0) {
            return;
        }
        self.centre_on = None;
        self.yaw = wrap(self.yaw - right);
        self.tilt = (self.tilt - down).clamp(TILT.0, TILT.1);
    }

    /// Wheel steps: positive comes closer.
    pub fn zoom_by(&mut self, steps: f32) {
        self.zoom = (self.zoom * 0.9f32.powf(steps)).clamp(DISTANCE.0, DISTANCE.1);
    }

    /// Swings behind Connor, who faces `facing` (forward (sin, -cos)).
    pub fn centre_behind(&mut self, facing: f32) {
        self.centre_on = Some(wrap(facing + std::f32::consts::PI));
    }

    /// One drawn frame. `base`: Connor's feet as drawn; `farthest`: the
    /// region's own distance limit (`setRange`).
    pub fn place(&mut self, base: V3, farthest: f32, dt: f32, view: &dyn ViewBlockers) -> Pose {
        if let Some(target) = self.centre_on {
            let t = ease(EASE_CENTRE, dt);
            let left = wrap(target - self.yaw);
            self.yaw = wrap(self.yaw + left * t);
            self.tilt += (START_TILT - self.tilt) * t;
            if left.abs() < 0.005 {
                self.yaw = target;
                self.centre_on = None;
            }
        }
        // Steps and slopes are smoothed in height only.
        let mut pivot = [base[0], base[1], base[2] + PIVOT_HEIGHT];
        let jumped = self.pivot.is_none_or(|p| distance(p, pivot) > TELEPORT);
        if let Some(before) = self.pivot.filter(|_| !jumped) {
            pivot[2] = before[2] + (pivot[2] - before[2]) * ease(EASE_HEIGHT, dt);
        }
        self.pivot = Some(pivot);

        let ahead = view_direction(self.tilt, self.yaw);
        let (sin, cos) = self.yaw.sin_cos();
        let right = [cos, sin, 0.0];
        let up = [sin * self.tilt.sin(), -cos * self.tilt.sin(), self.tilt.cos()];

        // The shoulder point first, so it never lies inside a wall.
        let side = view.first_block(pivot, add(pivot, right, SHOULDER + MARGIN))
            .map_or(SHOULDER, |(hit, _)| (distance(pivot, hit) - MARGIN).clamp(0.0, SHOULDER));
        self.shoulder = settle(self.shoulder, side, jumped, dt);
        let anchor = add(pivot, right, self.shoulder);

        let wanted = self.zoom.min(farthest.max(DISTANCE.0));
        let mut clear = wanted;
        let mut blocked = None;
        let end = add(anchor, ahead, -(wanted + MARGIN));
        for (x, y) in [(0.0, 0.0), (1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
            let to = add(add(end, right, x * PROBE), up, y * PROBE);
            if let Some((hit, what)) = view.first_block(anchor, to) {
                let share = distance(anchor, hit) / distance(anchor, to).max(1.0);
                let free = ((wanted + MARGIN) * share - MARGIN).clamp(0.0, wanted);
                if free < clear {
                    clear = free;
                    blocked = Some(what);
                }
            }
        }
        self.distance = settle(self.distance, clear, jumped, dt);
        let eye = add(anchor, ahead, -self.distance);
        let to_pivot: f32 = (0..3).map(|k| (pivot[k] - eye[k]) * ahead[k]).sum();
        Pose {
            eye,
            tilt: self.tilt,
            heading: self.yaw,
            pick_start: (to_pivot - PICK_BEFORE_PIVOT).max(0.0),
            distance: self.distance,
            blocked,
        }
    }
}

/// In at once, out gently.
fn settle(now: f32, clear: f32, jumped: bool, dt: f32) -> f32 {
    if jumped || clear <= now { clear } else { now + (clear - now) * ease(EASE_OUT, dt) }
}

/// Movement relative to the view. `forward` and `left` are the keys held
/// (-1, 0, 1). Gives the way Connor should face and whether he then walks
/// forward (1) or backward (-1); `None` when no key is held.
pub fn steer(yaw: f32, forward: i8, left: i8) -> Option<(f32, i8)> {
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
    let left = f32::from(left.signum());
    let (offset, walk) = match forward.signum() {
        1 => (left * FRAC_PI_4, 1),
        -1 => (-left * FRAC_PI_4, -1),
        _ if left != 0.0 => (left * FRAC_PI_2, 1),
        _ => return None,
    };
    Some((wrap(yaw + PI + offset), walk))
}

/// The same for a stick, at any angle: 0 is away from the player, left
/// positive; `back`: he walks backward, so he faces the other way.
pub fn steer_to(yaw: f32, angle: f32, back: bool) -> (f32, i8) {
    use std::f32::consts::PI;
    if back { (wrap(yaw + angle), -1) } else { (wrap(yaw + PI + angle), 1) }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Open;
    impl ViewBlockers for Open {
        fn first_block(&self, _: V3, _: V3) -> Option<(V3, String)> { None }
    }
    /// Solid where `axis` is below `at`.
    struct Wall { axis: usize, at: f32 }
    impl ViewBlockers for Wall {
        fn first_block(&self, from: V3, to: V3) -> Option<(V3, String)> {
            let (a, b) = (from[self.axis] - self.at, to[self.axis] - self.at);
            (a > 0.0 && b <= 0.0).then(|| (std::array::from_fn(|k| from[k] + (to[k] - from[k]) * a / (a - b)), "wall".into()))
        }
    }

    const DT: f32 = 1.0 / 60.0;

    #[test]
    fn sits_behind_the_right_shoulder_at_the_chosen_distance() {
        let mut rig = Rig { tilt: 0.0, ..Rig::default() };
        let pose = rig.place([0.0; 3], 5000.0, DT, &Open);
        assert_eq!(pose.eye, [SHOULDER, -DEFAULT_DISTANCE, PIVOT_HEIGHT]);
        assert!((pose.pick_start - (DEFAULT_DISTANCE - 300.0)).abs() < 0.1);
        // A region's smaller limit wins.
        rig.take_over(0.0, 0.0);
        assert_eq!(rig.place([0.0; 3], 2500.0, DT, &Open).distance, 2500.0);
    }

    #[test]
    fn mouse_turns_right_and_down_within_limits() {
        let mut rig = Rig::default();
        rig.look(0.1, 0.1);
        assert!(rig.yaw < 0.0 && rig.tilt < START_TILT);
        rig.look(0.0, 100.0);
        assert_eq!(rig.tilt, TILT.0);
        rig.look(0.0, -100.0);
        assert_eq!(rig.tilt, TILT.1);
        rig.look(f32::NAN, 0.0);
        assert!(rig.yaw.is_finite());
        rig.zoom_by(100.0);
        assert_eq!(rig.zoom, DISTANCE.0);
        rig.zoom_by(-100.0);
        assert_eq!(rig.zoom, DISTANCE.1);
    }

    #[test]
    fn a_wall_behind_pulls_in_at_once_and_releases_gently() {
        let mut rig = Rig { tilt: 0.0, ..Rig::default() };
        rig.place([0.0; 3], 5000.0, DT, &Open);
        let near = rig.place([0.0; 3], 5000.0, DT, &Wall { axis: 1, at: -1000.0 });
        assert!((near.distance - 850.0).abs() < 1.0, "{near:?}");
        assert!(near.eye[1] > -1000.0);
        assert_eq!(near.blocked.as_deref(), Some("wall"));
        let after = rig.place([0.0; 3], 5000.0, DT, &Open).distance;
        assert!(after > near.distance && after < 1200.0);
        for _ in 0..300 { rig.place([0.0; 3], 5000.0, DT, &Open); }
        assert!((rig.distance - DEFAULT_DISTANCE).abs() < 1.0);
    }

    #[test]
    fn looking_up_keeps_the_camera_above_the_ground() {
        let mut rig = Rig { tilt: 0.8, ..Rig::default() };
        let pose = rig.place([0.0; 3], 5000.0, DT, &Wall { axis: 2, at: 0.0 });
        assert!(pose.eye[2] > 0.0, "{pose:?}");
    }

    #[test]
    fn a_wall_at_the_shoulder_moves_the_view_over_connor() {
        let mut rig = Rig { yaw: std::f32::consts::PI, tilt: 0.0, ..Rig::default() };
        let pose = rig.place([0.0; 3], 5000.0, DT, &Wall { axis: 0, at: -200.0 });
        assert!(pose.eye[0] > -200.0, "{pose:?}");
    }

    #[test]
    fn easing_does_not_depend_on_the_frame_rate() {
        let run = |fps: usize| {
            let mut rig = Rig::default();
            rig.place([0.0; 3], 5000.0, 0.0, &Wall { axis: 1, at: -1000.0 });
            rig.centre_behind(0.0);
            for _ in 0..fps / 5 { rig.place([0.0, 0.0, 300.0], 5000.0, 1.0 / fps as f32, &Open); }
            (rig.distance, rig.pivot.unwrap()[2], rig.yaw)
        };
        let (a, b) = (run(30), run(120));
        assert!((a.0 - b.0).abs() < 1.0 && (a.1 - b.1).abs() < 1.0 && (a.2 - b.2).abs() < 0.01, "{a:?} {b:?}");
    }

    #[test]
    fn a_teleport_is_not_eased() {
        let mut rig = Rig { tilt: 0.0, ..Rig::default() };
        rig.place([0.0; 3], 5000.0, DT, &Open);
        assert_eq!(rig.place([9000.0, 0.0, 700.0], 5000.0, DT, &Open).eye, [9000.0 + SHOULDER, -DEFAULT_DISTANCE, 700.0 + PIVOT_HEIGHT]);
    }

    #[test]
    fn keys_move_relative_to_the_view() {
        // The way Connor goes for each pair of keys, looking along +Y.
        for (forward, left, want) in [(1, 0, [0.0, 1.0]), (0, 1, [-1.0, 0.0]), (0, -1, [1.0, 0.0]), (-1, 0, [0.0, -1.0]),
            (1, 1, [-0.7071, 0.7071]), (-1, 1, [-0.7071, -0.7071]), (-1, -1, [0.7071, -0.7071])] {
            let (h, walk) = steer(0.0, forward, left).unwrap();
            let went = [h.sin() * f32::from(walk), -h.cos() * f32::from(walk)];
            assert!((went[0] - want[0]).abs() < 0.001 && (went[1] - want[1]).abs() < 0.001, "{forward} {left}: {went:?}");
        }
        assert_eq!(steer(1.0, 0, 0), None);
        // A stick at the keys' angles does what the keys do.
        use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
        for (forward, left, angle) in [(1, 0, 0.0), (1, 1, FRAC_PI_4), (0, -1, -FRAC_PI_2), (-1, 0, PI), (-1, 1, PI - FRAC_PI_4)] {
            let (keys, walk) = steer(0.7, forward, left).unwrap();
            let (stick, back) = steer_to(0.7, angle, forward < 0);
            assert!(wrap(keys - stick).abs() < 1e-5 && walk == back, "{forward} {left}: {keys} {stick}");
        }
        // Back alone keeps facing where the view looks.
        assert_eq!(steer(0.3, -1, 0).unwrap().0, steer(0.3, 1, 0).unwrap().0);
    }
}
