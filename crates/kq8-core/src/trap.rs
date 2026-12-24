//! Traps (`KQTrap`): invisible boxes that run their script when Connor
//! walks into them or out of them (M3 step 3d-1).
//!
//! Rules from `docs/behaviour/traps.md` (traced):
//!
//! - The box is `BBMin`/`BBMax` added to the trap's position, never turned
//!   (rule 1). A trap is never solid (rule 5).
//! - Who can come in: the trap's mask (`colliderMask`) has a bit of the
//!   object's type; only the trap's side counts (rule 4, Q58). The mask is
//!   not looked at for staying or leaving: removing a bit lets nobody new
//!   in, but whoever is inside still gets the `Off` when they leave (rule
//!   16).
//! - Entering: the object's collision shape touches the box during its
//!   move: each ball's path from the old to the new position is tested
//!   against the box widened by the ball's radius, so a move straight
//!   through a thin trap counts, and so does a ball that starts inside
//!   (rule 6). The first one in gives `On <name>`, any later one `Cue 301
//!   <name>`.
//! - Staying: the centre of the object's box is in the trap's box (edges
//!   count), or its shape still touches it (rule 7). Leaving: both fail;
//!   the last one out gives `Off <name>`, others `Cue 302 <name>` (rule 8).
//!   A move that enters is not also tested for leaving: a move straight
//!   through gives `On`, the next one `Off` (rule 6).
//! - Sticky (`trapType` bit 2): the box is shrunk to `innerPercent` (all
//!   six numbers, so towards the trap's position) while nobody is inside,
//!   full size while someone is (rule 10). One-shot (bit 1): gone after
//!   its `On` (rule 11).
//!
//! Stand-ins (docs/DESIGN.md M3 3d-1, 3d-4): "still touching" for staying
//! uses the same swept test along the move (rule 7 doesn't say; at most
//! one update's difference); a trap without `colliderMask` has mask 0; a
//! trap without `innerPercent` keeps its full box. The object's box
//! centre is not turned with the object (Connor's box is the same all
//! round).

use crate::collide::BallStack;

/// A trap's own collision type (rule 4).
pub const TRAP_TYPE: u32 = 0x10;
/// `trapType` bits (rules 10 and 11).
pub const ONE_SHOT: u32 = 1;
pub const STICKY: u32 = 2;
/// Cue numbers for a second object coming in or going out (rules 6, 8).
pub const CUE_ENTER: &str = "301";
pub const CUE_LEAVE: &str = "302";

/// Identity 3×3 rotation matrix (default for unrotated `.kq` traps).
pub const IDENTITY_ROTATION: [[f32; 3]; 3] = [
    [1.0, 0.0, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, 0.0, 1.0],
];
/// Minimum committed position change (units) for a mover to notify watching
/// traps (`temple4-flames.md` rule 9, `traps.md` rule 7, Q216).
pub const COMMIT_MOVE_EPS: f32 = 0.1;
/// Minimum committed heading change (radians) for a mover to notify watching
/// traps (`temple4-flames.md` rule 9, `traps.md` rule 7, Q216).
pub const COMMIT_TURN_EPS: f32 = 0.0001;

/// A trap as read from its `.kq` section.
#[derive(Debug, Clone, PartialEq)]
pub struct TrapSettings {
    pub name: String,
    /// `loc`, with a `locZ` of −1 already replaced by the floor height.
    pub position: [f32; 3],
    /// Full 3×3 rotation matrix (`loadKQ` with angles or script `move`;
    /// `traps.md` rule 1, `temple4-flames.md` rules 5–7, Q216).
    pub rotation: [[f32; 3]; 3],
    /// `BBMinX/Y/Z`, `BBMaxX/Y/Z` (missing ones 0), in the trap's own space.
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub script: Option<String>,
    pub mask: u32,
    pub trap_type: u32,
    /// `innerPercent` (a share, e.g. 0.9), `None` if not given.
    pub inner_percent: Option<f32>,
    /// `lookupCall=1`: the script gets `Lookup` after the trap enters the
    /// world (traps.md rule 15a).
    pub lookup_call: bool,
    /// A spirit trap (`KQSpiriTrap`, traps.md "Spirit traps"): its
    /// `damage`, a share of Connor's maximum health.
    pub spirit_damage: Option<f32>,
}

/// A trap in the world.
#[derive(Debug, Clone, PartialEq)]
pub struct Trap {
    pub settings: TrapSettings,
    /// Original `colliderMask` when the trap entered the world, so delta saves
    /// persist masks modified by `KQObject::collision` (`savefile.md` rule 30).
    pub initial_mask: u32,
    /// Who is inside now, in the order they came in.
    pub inside: Vec<String>,
    /// The box is shrunk to `innerPercent` (sticky traps with nobody in).
    pub shrunk: bool,
    /// A one-shot trap that has fired: it no longer exists.
    pub gone: bool,
    /// A spirit trap: a spirit is passing now (Cue 1; cleared by Cue 0,
    /// and by Cue 2, the user's choice: traps.md "Spirit traps").
    pub spirit_here: bool,
    /// Saved/pending `trappedObject` visitor names loaded from a save or
    /// kept-world snapshot (`traps.md` rule 8c, Q213). While non-empty,
    /// normal `On`/`Cue 301` entry is blocked; a matching visitor touching
    /// the trap silently rehydrates into `inside`.
    pub pending_trapped: Vec<String>,
}

/// An object that has just moved, as a trap sees it.
#[derive(Debug, Clone)]
pub struct Visitor<'a> {
    pub name: &'a str,
    pub collision_type: u32,
    /// Where its move started and ended.
    pub from: [f32; 3],
    pub position: [f32; 3],
    /// Its `BOUNDS.KQ` box, own space.
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub balls: &'a BallStack,
}

/// What one check found, for the log, and the script call it leads to.
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    /// The trap's mask lets this object come in.
    pub counts: bool,
    pub touching: bool,
    pub centre_inside: bool,
    /// The box tested (world space), before any change this check made.
    pub min: [f32; 3],
    pub max: [f32; 3],
    /// The script's arguments after `$1` (the trap's name): `On <who>`,
    /// `Off <who>`, `Cue 301|302 <who>`; `None` = no call.
    pub call: Option<Vec<String>>,
    /// Diagnostic notes (e.g. silent rehydration or pending-blocked entry).
    pub notes: Vec<String>,
}

/// Rotates an axis-aligned box `(min, max)` by a `Placement` rotation matrix
/// and returns the enclosing world-aligned box (stand-in pending `Q216` for
/// rotated traps such as `temple4`'s `firetrap.0..3` at `dirZ = 1.57`).
pub fn rotate_bounds(min: [f32; 3], max: [f32; 3], rotation: &[[f32; 3]; 3]) -> ([f32; 3], [f32; 3]) {
    let p = crate::collide::Placement { rotation: *rotation, position: [0.0; 3] };
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for ix in 0..2 {
        let x = if ix == 0 { min[0] } else { max[0] };
        for iy in 0..2 {
            let y = if iy == 0 { min[1] } else { max[1] };
            for iz in 0..2 {
                let z = if iz == 0 { min[2] } else { max[2] };
                let w = p.direction_to_world([x, y, z]);
                for k in 0..3 {
                    lo[k] = lo[k].min(w[k]);
                    hi[k] = hi[k].max(w[k]);
                }
            }
        }
    }
    (lo, hi)
}

impl Trap {
    /// The trap as it enters the world: sticky ones start shrunk (rule 10).
    pub fn new(settings: TrapSettings) -> Self {
        let shrunk = settings.trap_type & STICKY != 0 && settings.inner_percent.is_some();
        let initial_mask = settings.mask;
        Trap {
            settings,
            initial_mask,
            inside: Vec::new(),
            shrunk,
            gone: false,
            spirit_here: false,
            pending_trapped: Vec::new(),
        }
    }

    /// Replaces the saved/pending `trappedObject` visitor list, filtering
    /// out empty strings (`traps.md` rule 8c, Q213).
    pub fn set_pending(&mut self, names: Vec<String>) {
        self.pending_trapped = names.into_iter().filter(|n| !n.is_empty()).collect();
    }

    /// Whether `name` is currently in the live visitor list (`inside`),
    /// ignoring ASCII case (`traps.md` rule 8c, Q213).
    pub fn has_visitor(&self, name: &str) -> bool {
        self.inside.iter().any(|n| n.eq_ignore_ascii_case(name))
    }

    /// Removes the first matching entry (ignoring ASCII case) from
    /// `pending_trapped` only. Does not touch `inside`, `shrunk`, or emit
    /// any script call (`traps.md` rule 8c, Q213).
    pub fn remove_pending(&mut self, name: &str) -> bool {
        if let Some(pos) = self.pending_trapped.iter().position(|n| n.eq_ignore_ascii_case(name)) {
            self.pending_trapped.remove(pos);
            true
        } else {
            false
        }
    }

    /// The world-aligned bounding box in use now (for logging / diagnostics).
    pub fn current_box(&self) -> ([f32; 3], [f32; 3]) {
        let s = &self.settings;
        let k = if self.shrunk { s.inner_percent.unwrap_or(1.0) } else { 1.0 };
        let (lo, hi) = rotate_bounds(s.min.map(|m| m * k), s.max.map(|m| m * k), &s.rotation);
        let p = s.position;
        (std::array::from_fn(|i| p[i] + lo[i]), std::array::from_fn(|i| p[i] + hi[i]))
    }

    /// The full (never shrunk) world-aligned bounding box.
    pub fn full_box(&self) -> ([f32; 3], [f32; 3]) {
        let s = &self.settings;
        let (lo, hi) = rotate_bounds(s.min, s.max, &s.rotation);
        let p = s.position;
        (std::array::from_fn(|i| p[i] + lo[i]), std::array::from_fn(|i| p[i] + hi[i]))
    }

    /// Whether this trap sees an object of that type: its mask has a bit
    /// of the type (stand-in, Q58; the object's own mask is not used).
    pub fn counts(&self, collision_type: u32) -> bool {
        self.settings.mask & collision_type != 0
    }

    /// `v` has moved: does it come in, stay, or leave (rules 6–11)?
    pub fn check(&mut self, v: &Visitor) -> Check {
        self.check_with(v, true, true)
    }

    /// Entry-only swept test (e.g. Connor's intended across-pass sweep before
    /// solid-wall pull-back; `temple4-flames.md` rule 8, Q216).
    pub fn enter_check(&mut self, v: &Visitor) -> Check {
        self.check_with(v, true, false)
    }

    /// `v` was put at a new spot by a script's `move` (rule 5 "Placed by a
    /// script", Q102) or committed a move while already inside: only the stay
    /// test of rule 7; nothing comes in.
    pub fn stay_check(&mut self, v: &Visitor) -> Check {
        self.check_with(v, false, true)
    }

    fn check_with(&mut self, v: &Visitor, may_enter: bool, may_leave: bool) -> Check {
        let s = &self.settings;
        let k = if self.shrunk { s.inner_percent.unwrap_or(1.0) } else { 1.0 };
        let local_min = s.min.map(|m| m * k);
        let local_max = s.max.map(|m| m * k);
        let (min, max) = self.current_box();
        let placement = crate::collide::Placement { rotation: s.rotation, position: s.position };
        let counts = !self.gone && self.counts(v.collision_type);
        // Rules 6–7 & temple4-flames.md rule 7 (Q216): transform visitor balls
        // and box centre into the trap's rotated local space (avoiding the
        // original's unrotated centre-in-box bug).
        let r = v.balls.radius;
        let (wide_min, wide_max) = (local_min.map(|m| m - r), local_max.map(|m| m + r));
        let touching = v.balls.heights.iter().any(|h| {
            let a = placement.to_own([v.from[0], v.from[1], v.from[2] + h]);
            let b = placement.to_own([v.position[0], v.position[1], v.position[2] + h]);
            segment_meets_box(a, b, wide_min, wide_max)
        });
        let centre: [f32; 3] = std::array::from_fn(|i| v.position[i] + (v.min[i] + v.max[i]) / 2.0);
        let local_centre = placement.to_own(centre);
        let centre_inside = (0..3).all(|i| local_centre[i] >= local_min[i] && local_centre[i] <= local_max[i]);
        let mut out = Check { counts, touching, centre_inside, min, max, call: None, notes: Vec::new() };
        let was_inside = self.inside.iter().any(|n| n.eq_ignore_ascii_case(v.name));
        // Only coming in needs the mask (rule 16); a deleted trap does nothing.
        if self.gone || (!was_inside && !counts) {
            return out;
        }
        let sticky = self.settings.trap_type & STICKY != 0 && self.settings.inner_percent.is_some();
        if may_enter && !was_inside && touching {
            if !self.pending_trapped.is_empty() {
                if self.remove_pending(v.name) {
                    self.inside.push(v.name.to_string());
                    out.notes.push(format!(
                        "rehydrated saved visitor {} silently (no On/Cue 301; {} pending left; traps.md rule 8c)",
                        v.name,
                        self.pending_trapped.len()
                    ));
                } else {
                    out.notes.push(format!(
                        "blocked entry for {} while {} saved visitor(s) pending: [{}] (traps.md rule 8c)",
                        v.name,
                        self.pending_trapped.len(),
                        self.pending_trapped.join(", ")
                    ));
                }
            } else {
                self.inside.push(v.name.to_string());
                out.call = Some(if self.inside.len() == 1 {
                    vec!["On".into(), v.name.into()]
                } else {
                    vec!["Cue".into(), CUE_ENTER.into(), v.name.into()]
                });
                if sticky {
                    self.shrunk = false;
                }
                if self.settings.trap_type & ONE_SHOT != 0 && self.inside.len() == 1 {
                    self.gone = true;
                }
            }
        } else if may_leave && was_inside && !centre_inside && !touching {
            self.inside.retain(|n| !n.eq_ignore_ascii_case(v.name));
            out.call = Some(if self.inside.is_empty() {
                vec!["Off".into(), v.name.into()]
            } else {
                vec!["Cue".into(), CUE_LEAVE.into(), v.name.into()]
            });
            if sticky && self.inside.is_empty() {
                self.shrunk = true;
            }
        }
        out
    }

    /// Removes a deleted or picked-up visitor from this trap (`traps.md` rules 8a–8b).
    /// Returns the script arguments after `$1` (`Off <name>` or `Cue 302 <name>`), or `None`
    /// if the trap is gone or `name` was not inside.
    pub fn remove_visitor(&mut self, name: &str) -> Option<Vec<String>> {
        if self.gone || !self.inside.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            return None;
        }
        self.inside.retain(|n| !n.eq_ignore_ascii_case(name));
        let sticky = self.settings.trap_type & STICKY != 0 && self.settings.inner_percent.is_some();
        if sticky && self.inside.is_empty() {
            self.shrunk = true;
        }
        Some(if self.inside.is_empty() {
            vec!["Off".into(), name.into()]
        } else {
            vec!["Cue".into(), CUE_LEAVE.into(), name.into()]
        })
    }
}

/// Whether the segment from `a` to `b` meets the box (edges count; a
/// segment starting inside meets it). Slab test.
fn segment_meets_box(a: [f32; 3], b: [f32; 3], min: [f32; 3], max: [f32; 3]) -> bool {
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    for i in 0..3 {
        let d = b[i] - a[i];
        if d == 0.0 {
            if a[i] < min[i] || a[i] > max[i] {
                return false;
            }
            continue;
        }
        let (mut lo, mut hi) = ((min[i] - a[i]) / d, (max[i] - a[i]) / d);
        if lo > hi {
            std::mem::swap(&mut lo, &mut hi);
        }
        t0 = t0.max(lo);
        t1 = t1.min(hi);
        if t0 > t1 {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collide::CONNOR_TYPE;

    /// Connor's box and balls (`BOUNDS.KQ` `Connor`: ±200, 0–1,300;
    /// balls of 200 at 200, 600, 1,000 and 1,100).
    const MIN: [f32; 3] = [-200.0, -200.0, 0.0];
    const MAX: [f32; 3] = [200.0, 200.0, 1300.0];

    fn trap(trap_type: u32, inner: Option<f32>) -> Trap {
        Trap::new(TrapSettings {
            name: "walktp1".into(),
            position: [10_000.0, 20_000.0, 500.0],
            rotation: IDENTITY_ROTATION,
            min: [-300.0, -300.0, 0.0],
            max: [300.0, 300.0, 1000.0],
            script: Some("walk_la.cs".into()),
            mask: 4,
            trap_type,
            inner_percent: inner,
            lookup_call: false,
            spirit_damage: None,
        })
    }

    /// Connor at x (y and z level with the trap), as if he had just
    /// stepped there from a spot right by it.
    fn at<'a>(name: &'a str, x: f32, balls: &'a BallStack) -> Visitor<'a> {
        let p = [x, 20_000.0, 500.0];
        Visitor { name, collision_type: CONNOR_TYPE, from: p, position: p, min: MIN, max: MAX, balls }
    }

    /// Connor moving from x0 to x1 in one update.
    fn moving<'a>(x0: f32, x1: f32, balls: &'a BallStack) -> Visitor<'a> {
        Visitor { name: "Connor", collision_type: CONNOR_TYPE, from: [x0, 20_000.0, 500.0], position: [x1, 20_000.0, 500.0], min: MIN, max: MAX, balls }
    }

    fn call(c: &Check) -> Option<String> {
        c.call.as_ref().map(|v| v.join(" "))
    }

    #[test]
    fn on_when_touching_off_only_when_out_of_touch_and_centre_outside() {
        let balls = BallStack::from_box(MIN, MAX);
        let mut t = trap(0, None);
        // Box x 9,700–10,300; his balls (radius 200) touch from x 9,500.
        assert_eq!(call(&t.check(&at("Connor", 9_400.0, &balls))), None);
        let c = t.check(&at("Connor", 9_500.0, &balls));
        assert!(c.touching && !c.centre_inside);
        assert_eq!(call(&c).as_deref(), Some("On Connor"));
        // Touching again while inside: nothing.
        assert_eq!(call(&t.check(&at("Connor", 9_800.0, &balls))), None);
        // Centre in or touching: still inside.
        assert_eq!(call(&t.check(&at("Connor", 10_450.0, &balls))), None);
        // Out of touch (centre outside): Off.
        assert_eq!(call(&t.check(&at("Connor", 10_501.0, &balls))).as_deref(), Some("Off Connor"));
        assert!(t.inside.is_empty());
    }

    #[test]
    fn centre_inside_keeps_him_in_without_touching() {
        // A shape that doesn't reach its box centre: one small ball (r 10)
        // 10 above his feet; his box centre is 650 above them. Trap box z
        // 500–1,500.
        let balls = BallStack { radius: 10.0, heights: vec![10.0] };
        let mut t = trap(0, None);
        let v = |z: f32| Visitor { name: "Connor", collision_type: CONNOR_TYPE, from: [10_000.0, 20_000.0, z], position: [10_000.0, 20_000.0, z], min: MIN, max: MAX, balls: &balls };
        assert_eq!(call(&t.check(&v(500.0))).as_deref(), Some("On Connor"));
        // Feet at 0: the ball (z 10) is far below the box, the centre
        // (z 650) is in it: still inside.
        let c = t.check(&v(0.0));
        assert!(!c.touching && c.centre_inside, "{c:?}");
        assert_eq!(call(&c), None);
        // Feet at −200: centre z 450, under the box: out.
        let c = t.check(&v(-200.0));
        assert!(!c.touching && !c.centre_inside, "{c:?}");
        assert_eq!(call(&c).as_deref(), Some("Off Connor"));
    }

    #[test]
    fn sticky_trap_starts_on_the_inner_box_and_ends_on_the_full_one() {
        let balls = BallStack::from_box(MIN, MAX);
        let mut t = trap(STICKY, Some(0.9));
        assert!(t.shrunk);
        // Shrunk towards its position: x ±270 (not towards the box middle).
        assert_eq!(t.current_box().0, [9_730.0, 19_730.0, 500.0]);
        assert_eq!(t.current_box().1, [10_270.0, 20_270.0, 1_400.0]);
        // Full box would be touched at 9,500, the inner only from 9,530.
        assert_eq!(call(&t.check(&at("Connor", 9_510.0, &balls))), None);
        assert_eq!(call(&t.check(&at("Connor", 9_530.0, &balls))).as_deref(), Some("On Connor"));
        assert!(!t.shrunk);
        // Back out past the inner edge but still touching the full box.
        assert_eq!(call(&t.check(&at("Connor", 9_510.0, &balls))), None);
        assert_eq!(call(&t.check(&at("Connor", 9_499.0, &balls))).as_deref(), Some("Off Connor"));
        assert!(t.shrunk);
    }

    #[test]
    fn a_second_one_in_or_out_gives_cues() {
        let balls = BallStack::from_box(MIN, MAX);
        let mut t = trap(0, None);
        assert_eq!(call(&t.check(&at("Connor", 10_000.0, &balls))).as_deref(), Some("On Connor"));
        assert_eq!(call(&t.check(&at("Other", 10_000.0, &balls))).as_deref(), Some("Cue 301 Other"));
        assert_eq!(call(&t.check(&at("Connor", 12_000.0, &balls))).as_deref(), Some("Cue 302 Connor"));
        assert_eq!(call(&t.check(&at("Other", 12_000.0, &balls))).as_deref(), Some("Off Other"));
    }

    #[test]
    fn the_pair_rule_decides_who_counts() {
        let balls = BallStack::from_box(MIN, MAX);
        let mut t = trap(0, None);
        // A monster's type (0xC021) has no bit of the trap's mask 4.
        let mut v = at("Monster", 10_000.0, &balls);
        v.collision_type = 0xC021;
        let c = t.check(&v);
        assert!(!c.counts && c.touching && c.call.is_none());
        // Mask 0 (or bit 4 removed, rule 16): not even Connor, although
        // his own mask 0x281B has the trap type 0x10 (Q58).
        t.settings.mask = 0;
        let c = t.check(&at("Connor", 10_000.0, &balls));
        assert!(!c.counts && c.call.is_none());
    }

    #[test]
    fn removing_the_mask_bit_keeps_those_inside_and_they_still_get_off() {
        let balls = BallStack::from_box(MIN, MAX);
        let mut t = trap(0, None);
        assert_eq!(call(&t.check(&at("Connor", 10_000.0, &balls))).as_deref(), Some("On Connor"));
        t.settings.mask = 0;
        assert_eq!(call(&t.check(&at("Connor", 10_100.0, &balls))), None);
        assert_eq!(call(&t.check(&at("Connor", 12_000.0, &balls))).as_deref(), Some("Off Connor"));
        // And nobody new comes in.
        assert_eq!(call(&t.check(&at("Connor", 10_000.0, &balls))), None);
    }

    #[test]
    fn a_move_straight_through_enters_and_the_next_move_leaves() {
        let balls = BallStack::from_box(MIN, MAX);
        let mut t = trap(0, None);
        // From x 9,000 to 11,000 in one update: never touching at either
        // end (box 9,700–10,300, balls of 200), but the path crosses it.
        let c = t.check(&moving(9_000.0, 11_000.0, &balls));
        assert!(c.touching && !c.centre_inside, "{c:?}");
        assert_eq!(call(&c).as_deref(), Some("On Connor"));
        assert_eq!(call(&t.check(&moving(11_000.0, 11_100.0, &balls))).as_deref(), Some("Off Connor"));
        // A path that passes beside it doesn't count.
        let mut v = moving(9_000.0, 11_000.0, &balls);
        v.from[1] = 20_600.0;
        v.position[1] = 20_600.0;
        assert_eq!(call(&t.check(&v)), None);
    }

    #[test]
    fn staying_uses_the_whole_move_too() {
        let balls = BallStack::from_box(MIN, MAX);
        let mut t = trap(0, None);
        assert_eq!(call(&t.check(&at("Connor", 10_000.0, &balls))).as_deref(), Some("On Connor"));
        // Inside to far outside in one move: the path still touches (stand-in).
        assert_eq!(call(&t.check(&moving(10_000.0, 12_000.0, &balls))), None);
        assert_eq!(call(&t.check(&moving(12_000.0, 12_100.0, &balls))).as_deref(), Some("Off Connor"));
    }

    #[test]
    fn placed_by_a_script_only_the_stay_test_runs() {
        let balls = BallStack::from_box(MIN, MAX);
        let mut t = trap(0, None);
        // Put inside by a script: not entered (that waits for his next move).
        assert_eq!(call(&t.stay_check(&at("Connor", 10_000.0, &balls))), None);
        assert!(t.inside.is_empty());
        // Walked in, then put far away by a script: Off at once.
        assert_eq!(call(&t.check(&at("Connor", 10_000.0, &balls))).as_deref(), Some("On Connor"));
        assert_eq!(call(&t.stay_check(&at("Connor", 30_000.0, &balls))).as_deref(), Some("Off Connor"));
        assert!(t.inside.is_empty());
        // Put somewhere still inside: stays in, nothing sent.
        t.check(&at("Connor", 10_000.0, &balls));
        assert_eq!(call(&t.stay_check(&at("Connor", 10_100.0, &balls))), None);
        assert_eq!(t.inside, ["Connor"]);
    }

    #[test]
    fn a_one_shot_trap_fires_once() {
        let balls = BallStack::from_box(MIN, MAX);
        let mut t = trap(ONE_SHOT, None);
        assert_eq!(call(&t.check(&at("Connor", 10_000.0, &balls))).as_deref(), Some("On Connor"));
        assert!(t.gone);
        assert_eq!(call(&t.check(&at("Connor", 12_000.0, &balls))), None);
        assert_eq!(call(&t.check(&at("Connor", 10_000.0, &balls))), None);
    }

    #[test]
    fn remove_visitor_emits_off_or_cue_302_and_reshrinks_sticky() {
        let balls = BallStack::from_box(MIN, MAX);
        let mut t = trap(STICKY, Some(0.9));
        assert!(t.shrunk);
        assert_eq!(call(&t.check(&at("Prrock", 10_000.0, &balls))).as_deref(), Some("On Prrock"));
        assert!(!t.shrunk);
        // Removing one of two visitors emits Cue 302 and keeps the trap grown.
        assert_eq!(call(&t.check(&at("NoName1", 10_000.0, &balls))).as_deref(), Some("Cue 301 NoName1"));
        assert_eq!(t.remove_visitor("Prrock").as_deref(), Some(&["Cue".into(), "302".into(), "Prrock".into()][..]));
        assert!(!t.shrunk);
        assert_eq!(t.inside, vec!["NoName1".to_string()]);
        // Removing a visitor that isn't inside does nothing.
        assert_eq!(t.remove_visitor("Prrock"), None);
        // Removing the last visitor emits Off and re-shrinks sticky trap.
        assert_eq!(t.remove_visitor("NoName1").as_deref(), Some(&["Off".into(), "NoName1".into()][..]));
        assert!(t.inside.is_empty());
        assert!(t.shrunk);
    }

    #[test]
    fn pending_visitor_rehydrates_silently_on_touch() {
        let balls = BallStack::from_box(MIN, MAX);
        let mut t = trap(ONE_SHOT | STICKY, Some(0.9));
        t.set_pending(vec!["".into(), "Connor".into(), "".into()]);
        assert_eq!(t.pending_trapped, vec!["Connor".to_string()]);
        assert!(t.shrunk);

        let c = t.check(&at("Connor", 10_000.0, &balls));
        assert!(c.touching);
        assert_eq!(c.call, None);
        assert!(!c.notes.is_empty());
        assert_eq!(t.inside, vec!["Connor".to_string()]);
        assert!(t.has_visitor("connor"));
        assert!(t.pending_trapped.is_empty());
        assert!(!t.gone, "silent rehydration must not trigger one-shot deletion");
        assert!(t.shrunk, "silent rehydration must not change shrunk state");
    }

    #[test]
    fn non_matching_visitor_is_blocked_while_pending_non_empty() {
        let balls = BallStack::from_box(MIN, MAX);
        let mut t = trap(0, None);
        t.set_pending(vec!["Connor".into()]);

        let c = t.check(&at("Other", 10_000.0, &balls));
        assert!(c.touching);
        assert_eq!(c.call, None);
        assert!(!c.notes.is_empty());
        assert!(t.inside.is_empty());
        assert_eq!(t.pending_trapped, vec!["Connor".to_string()]);
    }

    #[test]
    fn clearing_pending_by_match_or_remove_allows_normal_entry() {
        let balls = BallStack::from_box(MIN, MAX);
        let mut t = trap(0, None);
        t.set_pending(vec!["Connor".into()]);
        // Match clears pending silently; next visitor fires Cue 301 (second in).
        assert_eq!(call(&t.check(&at("Connor", 10_000.0, &balls))), None);
        assert!(t.pending_trapped.is_empty());
        assert_eq!(call(&t.check(&at("Other", 10_000.0, &balls))).as_deref(), Some("Cue 301 Other"));

        // Or clear via remove_pending; subsequent touch fires On.
        let mut t2 = trap(0, None);
        t2.set_pending(vec!["Connor".into()]);
        assert!(t2.remove_pending("connor"));
        assert!(t2.pending_trapped.is_empty());
        assert_eq!(call(&t2.check(&at("Connor", 10_000.0, &balls))).as_deref(), Some("On Connor"));
    }

    #[test]
    fn pending_names_match_case_insensitively() {
        let balls = BallStack::from_box(MIN, MAX);
        let mut t = trap(0, None);
        t.set_pending(vec!["connor".into()]);

        let c = t.check(&at("Connor", 10_000.0, &balls));
        assert_eq!(c.call, None);
        assert!(t.pending_trapped.is_empty());
        assert_eq!(t.inside, vec!["Connor".to_string()]);
        assert!(t.has_visitor("CONNOR"));
    }

    #[test]
    fn remove_pending_leaves_live_visitors_and_shrunk_untouched() {
        let balls = BallStack::from_box(MIN, MAX);
        let mut t = trap(STICKY, Some(0.9));
        assert!(t.shrunk);
        assert_eq!(call(&t.check(&at("Other", 10_000.0, &balls))).as_deref(), Some("On Other"));
        assert!(!t.shrunk);

        t.set_pending(vec!["connor".into(), "Connor".into()]);
        assert!(t.remove_pending("CONNOR"));
        assert_eq!(t.pending_trapped, vec!["Connor".to_string()], "removes only first match");
        assert_eq!(t.inside, vec!["Other".to_string()], "live inside list untouched");
        assert!(!t.shrunk, "shrunk state untouched");

        assert!(t.remove_pending("Connor"));
        assert!(t.pending_trapped.is_empty());
        assert!(!t.remove_pending("Connor"));
        assert_eq!(t.inside, vec!["Other".to_string()]);
        assert!(!t.shrunk);
    }

    #[test]
    fn rotate_bounds_preserves_identity_and_rotates_firetrap_by_dir_z() {
        let min = [-2080.0, -340.0, 0.0];
        let max = [2020.0, 250.0, 4410.0];
        let id = kq8_data::objects::rotation([0.0, 0.0, 0.0]);
        assert_eq!(rotate_bounds(min, max, &id), (min, max));

        let rz = kq8_data::objects::rotation([0.0, 0.0, 1.57]);
        let (lo, hi) = rotate_bounds(min, max, &rz);
        assert!((lo[0] - (-252.0)).abs() < 3.0, "lo.x={}", lo[0]);
        assert!((hi[0] - 342.0).abs() < 3.0, "hi.x={}", hi[0]);
        assert!((lo[1] - (-2080.0)).abs() < 3.0, "lo.y={}", lo[1]);
        assert!((hi[1] - 2020.0).abs() < 3.0, "hi.y={}", hi[1]);
        assert_eq!(lo[2], 0.0);
        assert_eq!(hi[2], 4410.0);
    }

    #[test]
    fn rotated_trap_tests_entry_and_centre_in_local_space() {
        let balls = BallStack::from_box(MIN, MAX);
        let mut t = Trap::new(TrapSettings {
            name: "firetrap.0".into(),
            position: [97_300.0, 95_800.0, 5_950.0],
            rotation: kq8_data::objects::rotation([0.0, 0.0, 1.57]),
            min: [-2080.0, -340.0, 0.0],
            max: [2020.0, 250.0, 4410.0],
            script: Some("firetrap.cs".into()),
            mask: 4,
            trap_type: 0,
            inner_percent: None,
            lookup_call: false,
            spirit_damage: None,
        });
        // Intended sweep from X=97973 into X=97765 enters the rotated trap even before pull-back.
        let sweep = Visitor {
            name: "Connor",
            collision_type: CONNOR_TYPE,
            from: [97_973.0, 95_800.0, 5_950.0],
            position: [97_765.0, 95_800.0, 5_950.0],
            min: MIN,
            max: MAX,
            balls: &balls,
        };
        assert_eq!(call(&t.enter_check(&sweep)).as_deref(), Some("On Connor"));
        // Position X=98500, Y=95800 lies in the original's buggy unrotated X band (+1200 from trap),
        // but is well outside the rotated local box (X width ~[-252..+342]). Must leave!
        let outside = Visitor {
            name: "Connor",
            collision_type: CONNOR_TYPE,
            from: [98_500.0, 95_800.0, 5_950.0],
            position: [98_500.0, 95_800.0, 5_950.0],
            min: MIN,
            max: MAX,
            balls: &balls,
        };
        let leave = t.stay_check(&outside);
        assert!(!leave.centre_inside, "rotated centre check must reject phantom unrotated X band");
        assert_eq!(call(&leave).as_deref(), Some("Off Connor"));
    }
}
