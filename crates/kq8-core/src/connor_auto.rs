//! Connor turned or walked by a script (M3 step 3l-2): `KQConner::walkTo`,
//! `KQConner::runTo`, `pointAndCue` and `walkExit`.
//!
//! Rules from `anim-scripts.md` rules 24–26 and `connor-movement.md`
//! "Turning" rule 2: he first turns to face the spot with the automatic
//! turn (3.5 rad/s, the shorter way, exactly onto the heading once the
//! rest is under one update's turn; only a turn key press cancels it,
//! Q104 a, `crate::turn_keys`); a walk then
//! goes **straight ahead** in Move, with no more steering, until he has
//! gone the flat distance measured when the walk started. At the end (or
//! at once for a turn already done) the script's object gets
//! `KQCueEvent <c> <d>`. Nothing times out (rule 26).
//!
//! What plays during the turn (rule 24, corrected 2026-10-18, Q94 c): the
//! automatic turn counts as a held turn key for his standing state: the
//! turn's first update `Stop`, the second `Left`/`Right` (Move), from the
//! third `Walk` (`Run`) while the turn finishes; when the turn ends Move
//! starts afresh and the distance is measured again (M3 3m-3).
//!
//! Ours, not traced: a spot inside the circle he walks while turning can
//! never come in front of him, so he would circle it for ever with the
//! keys off (Dead City's paddle pedestals, `scary.cs`). He then turns on
//! the spot, and walks as soon as the circle no longer holds the spot
//! ([`AutoMove::circles`]).

use crate::connor::Intent;

/// The automatic turn, radians per second (double the key turn).
pub const AUTO_TURN_RATE: f32 = 3.5;

/// The longest step of `walk` in one update, in any weapon's bank (81.4 in
/// our logs, `connor.log` `step_forward`), rounded up.
const LONGEST_WALK_STEP: f32 = 82.0;
/// The same for `run` (208.2).
const LONGEST_RUN_STEP: f32 = 209.0;

/// The cue a scripted turn or walk sends when it is done: `KQCueEvent
/// <c> <d>` to `who`.
#[derive(Debug, Clone, PartialEq)]
pub struct Cue {
    pub who: String,
    pub c: String,
    pub d: String,
}

/// What was asked.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AutoKind {
    /// `pointAndCue`: only the turn.
    Point,
    /// `walkTo` (`run` false) or `runTo` (`run` true).
    Walk { run: bool },
}

/// Where it stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AutoPhase {
    Turning,
    /// Walking straight ahead from `from` until `distance` (flat) is gone.
    Walking { from: [f32; 2], distance: f32 },
}

/// A scripted turn or walk in progress.
#[derive(Debug, Clone, PartialEq)]
pub struct AutoMove {
    pub target: [f32; 2],
    pub kind: AutoKind,
    pub phase: AutoPhase,
    pub cue: Option<Cue>,
    /// Updates of the automatic turn so far (rule 24: what plays).
    pub turn_updates: u32,
}

/// How a scripted turn or walk ended, for the caller (the cue) and the log.
#[derive(Debug, Clone, PartialEq)]
pub struct AutoEnd {
    pub cue: Option<Cue>,
    pub why: String,
}

/// What the scripted movement does this update, before the walker's own
/// update.
#[derive(Debug, Clone, PartialEq)]
pub enum Before {
    /// Nothing scripted is going on: the player's intent.
    Keys,
    /// Turning (update `n` of the turn): the walker gets `intent`.
    Turned { by: f32, left: f32, n: u32, intent: Intent },
    /// The turn is over in update `n` (and the walk, if any, starts now
    /// afresh): the walker gets `intent` this update.
    TurnDone { n: u32, intent: Intent },
    /// A player turn key cancelled the automatic turn: no cue ever comes.
    Cancelled,
    /// Walking: the walker gets this intent.
    Walk(Intent),
}

/// The heading that faces (x, y) from `from` (heading 0 faces −Y,
/// positive turns left, as `Walker::heading`).
pub fn heading_towards(from: [f32; 3], to: [f32; 2]) -> f32 {
    (to[0] - from[0]).atan2(-(to[1] - from[1]))
}

/// An angle brought into −π..π.
pub fn wrap(a: f32) -> f32 {
    let t = std::f32::consts::TAU;
    let a = a.rem_euclid(t);
    if a > std::f32::consts::PI { a - t } else { a }
}

fn flat_distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

impl AutoMove {
    pub fn new(kind: AutoKind, target: [f32; 2], cue: Option<Cue>) -> Self {
        AutoMove { target, kind, phase: AutoPhase::Turning, cue, turn_updates: 0 }
    }

    /// What the walker is asked for in update `n` of the turn, turning
    /// toward `dir` (+1 left, −1 right; rules 24–25): update 1 nothing
    /// (`Stop`, Wait); update 2 the turn direction as a turn key (`Left` /
    /// `Right`, Move); from update 3 a walk (`Walk`, `Run`) with the turn
    /// still going, or for `pointAndCue` `Left` / `Right` to the end. A
    /// wall block keeps him standing (the walker's own rule).
    pub fn turn_intent(&self, n: u32, dir: i8) -> Intent {
        match (n, self.kind) {
            (0 | 1, _) => Intent::default(),
            (2, _) | (_, AutoKind::Point) => Intent { forward: 0, turn: dir, run: false },
            (_, AutoKind::Walk { run }) => Intent { forward: 1, turn: dir, run },
        }
    }

    /// The walker's intent in update `n` of a turn toward `dir`, with the
    /// player's own intent `player` (`connor-movement.md` "Turning" rule
    /// 2, Q104 a): forward/back and the run switch are not touched by a
    /// turn without a walk, so with forward held he walks or runs through
    /// it (and leans); standing, [`AutoMove::turn_intent`].
    pub fn intent_for(&self, n: u32, dir: i8, player: Intent) -> Intent {
        match self.kind {
            AutoKind::Point if player.forward != 0 => Intent { forward: player.forward, turn: dir, run: player.run },
            _ => self.turn_intent(n, dir),
        }
    }

    /// Whether walking on while he turns could only circle the target:
    /// `distance` away and still `left` radians to the side, it lies inside
    /// the circle his steps make with the automatic turn. The longest step
    /// gives the largest circle, so a real walk always gets round to it.
    fn circles(&self, distance: f32, left: f32, turn: f32) -> bool {
        let AutoKind::Walk { run } = self.kind else { return false };
        let step = if run { LONGEST_RUN_STEP } else { LONGEST_WALK_STEP };
        let across = step / (turn / 2.0).sin();
        distance < across * left.abs().sin()
    }

    /// A walk or run is under way: after the turn, or during its third
    /// update on (rule 24: he walks the rest of the turn).
    pub fn walking(&self) -> bool {
        match (self.phase, self.kind) {
            (AutoPhase::Walking { .. }, _) => true,
            (AutoPhase::Turning, AutoKind::Walk { .. }) => self.turn_updates >= 3,
            _ => false,
        }
    }

    /// Before the walker's update: one update's automatic turn (changing
    /// `heading`), or the walk's intent. `player`: the player's intent
    /// (zero while `handsOff` is on); `pressed`: a turn key went **down**
    /// since the last update (Q104 a: only that cancels the turn; a held
    /// key does nothing, its direction is overwritten).
    pub fn before(&mut self, position: [f32; 3], heading: &mut f32, player: Intent, pressed: bool, dt: f32) -> Before {
        match self.phase {
            AutoPhase::Turning => {
                if pressed {
                    return Before::Cancelled;
                }
                let left = wrap(heading_towards(position, self.target) - *heading);
                let step = AUTO_TURN_RATE * dt;
                self.turn_updates += 1;
                let n = self.turn_updates;
                let dir = if left >= 0.0 { 1 } else { -1 };
                if left.abs() < step {
                    *heading += left;
                    let intent = match self.kind {
                        AutoKind::Walk { run } => {
                            // Move starts afresh: the distance is measured
                            // again from here.
                            let from = [position[0], position[1]];
                            self.phase = AutoPhase::Walking { from, distance: flat_distance(from, self.target) };
                            Intent { forward: 1, turn: 0, run }
                        }
                        AutoKind::Point => self.intent_for(n, dir, player),
                    };
                    return Before::TurnDone { n, intent };
                }
                let by = step * left.signum();
                *heading += by;
                let left = left - by;
                let mut intent = self.intent_for(n, dir, player);
                if self.circles(flat_distance([position[0], position[1]], self.target), left, step) {
                    intent = Intent { forward: 0, run: false, ..intent };
                }
                Before::Turned { by, left, n, intent }
            }
            AutoPhase::Walking { .. } => {
                let run = matches!(self.kind, AutoKind::Walk { run: true });
                Before::Walk(Intent { forward: 1, turn: 0, run })
            }
        }
    }

    /// After the move: whether the walk has gone its distance (measured
    /// from where it started, so a push off the line counts too).
    pub fn walk_done(&self, position: [f32; 3]) -> Option<(f32, f32)> {
        match self.phase {
            AutoPhase::Walking { from, distance } => {
                let gone = flat_distance(from, [position[0], position[1]]);
                (gone >= distance).then_some((gone, distance))
            }
            AutoPhase::Turning => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 15.0;

    #[test]
    fn heading_towards_follows_the_walkers_axes() {
        // Heading 0 faces −Y; π/2 faces +X (sin h, −cos h).
        assert!(heading_towards([0.0; 3], [0.0, -10.0]).abs() < 1e-6);
        assert!((heading_towards([0.0; 3], [10.0, 0.0]) - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
    }

    #[test]
    fn the_automatic_turn_is_3_5_per_second_the_short_way_and_lands_exactly() {
        let mut a = AutoMove::new(AutoKind::Point, [0.0, -10.0], None);
        // Facing +X (π/2): the target is 1.5708 to the right.
        let mut h = std::f32::consts::FRAC_PI_2;
        let mut turns = 0;
        loop {
            match a.before([0.0; 3], &mut h, Intent::default(), false, DT) {
                Before::Turned { by, .. } => {
                    assert!((by + AUTO_TURN_RATE * DT).abs() < 1e-6);
                    turns += 1;
                }
                Before::TurnDone { .. } => break,
                other => panic!("{other:?}"),
            }
        }
        // 1.5708 / 0.2333 = 6.7: 6 full steps, then the rest.
        assert_eq!(turns, 6);
        assert!(h.abs() < 1e-6, "{h}");
    }

    #[test]
    fn a_turn_already_done_ends_at_once_and_a_player_turn_cancels() {
        let mut a = AutoMove::new(AutoKind::Point, [0.0, -10.0], None);
        let mut h = 0.0;
        assert_eq!(a.before([0.0; 3], &mut h, Intent::default(), false, DT), Before::TurnDone { n: 1, intent: Intent::default() });
        let mut b = AutoMove::new(AutoKind::Point, [10.0, 0.0], None);
        assert_eq!(b.before([0.0; 3], &mut h, Intent { forward: 0, turn: 1, run: false }, true, DT), Before::Cancelled);
    }

    #[test]
    fn a_held_key_neither_cancels_nor_changes_the_turn_and_forward_is_kept() {
        // Q104 a: the right key held (no new press) while the turn goes
        // left: the same 3.5 rad/s, turn direction +1; forward and the run
        // switch stay the player's.
        let mut a = AutoMove::new(AutoKind::Point, [10.0, 0.0], None);
        let mut h = 0.0;
        let player = Intent { forward: 1, turn: -1, run: true };
        match a.before([0.0; 3], &mut h, player, false, DT) {
            Before::Turned { by, n: 1, intent, .. } => {
                assert!((by - AUTO_TURN_RATE * DT).abs() < 1e-6);
                assert_eq!(intent, Intent { forward: 1, turn: 1, run: true });
            }
            other => panic!("{other:?}"),
        }
        // Standing: Stop, then Left as before.
        assert!(matches!(a.before([0.0; 3], &mut h, Intent { turn: -1, ..Intent::default() }, false, DT), Before::Turned { n: 2, intent: Intent { forward: 0, turn: 1, run: false }, .. }));
    }

    #[test]
    fn the_walk_goes_straight_until_the_distance_is_gone() {
        let mut a = AutoMove::new(AutoKind::Walk { run: false }, [0.0, -2740.0], None);
        let mut h = 0.0;
        assert_eq!(a.before([0.0; 3], &mut h, Intent::default(), false, DT), Before::TurnDone { n: 1, intent: Intent { forward: 1, turn: 0, run: false } });
        assert_eq!(a.phase, AutoPhase::Walking { from: [0.0, 0.0], distance: 2740.0 });
        assert_eq!(a.before([0.0; 3], &mut h, Intent::default(), false, DT), Before::Walk(Intent { forward: 1, turn: 0, run: false }));
        assert_eq!(a.walk_done([0.0, -2700.0, 0.0]), None);
        // Pushed off the line: the distance from the start counts.
        assert!(a.walk_done([300.0, -2730.0, 0.0]).is_some());
    }

    /// Plays a whole scripted walk with steps of `step` and returns its
    /// updates and where he ends; `None` if it never ends.
    fn play(kind: AutoKind, from: [f32; 2], mut heading: f32, step: f32) -> Option<(u32, [f32; 3])> {
        let mut a = AutoMove::new(kind, [0.0, 0.0], None);
        let mut p = [from[0], from[1], 0.0];
        for n in 1..=200 {
            let forward = match a.before(p, &mut heading, Intent::default(), false, DT) {
                Before::Turned { intent, .. } | Before::TurnDone { intent, .. } | Before::Walk(intent) => intent.forward,
                other => panic!("{other:?}"),
            };
            if forward == 1 {
                p[0] += step * heading.sin();
                p[1] -= step * heading.cos();
            }
            if a.walk_done(p).is_some() {
                return Some((n, p));
            }
        }
        None
    }

    #[test]
    fn a_scripted_walk_to_a_near_spot_never_circles_it() {
        // Dead City's west pedestal: from (175300, 65100), facing north, to
        // (175000, 65000) he walked round and round, 335 from the spot.
        let (n, end) = play(AutoKind::Walk { run: false }, [300.0, 100.0], 3.14, 75.0).expect("he circles the spot");
        assert!(n < 30 && flat_distance([end[0], end[1]], [0.0; 2]) < 80.0, "{n} updates, {end:?}");
        // From every side, at every heading, with the shortest to the longest steps.
        for (run, steps) in [(false, [40.0, 70.0, LONGEST_WALK_STEP]), (true, [120.0, 170.0, LONGEST_RUN_STEP])] {
            for step in steps {
                for distance in (10..=2500).step_by(30) {
                    for h in 0..48 {
                        let heading = h as f32 * std::f32::consts::TAU / 48.0;
                        let end = play(AutoKind::Walk { run }, [0.0, distance as f32], heading, step);
                        let Some((_, p)) = end else { panic!("run {run}, step {step}: circles from {distance} at heading {heading}") };
                        assert!(flat_distance([p[0], p[1]], [0.0; 2]) <= step + 1.0, "run {run}, step {step}, {distance}, {heading}: {p:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_far_spot_is_still_walked_to_while_turning() {
        // Rule 24 unchanged where the walk gets there: the third update walks.
        let mut a = AutoMove::new(AutoKind::Walk { run: false }, [0.0, -2740.0], None);
        let mut h = 2.0f32;
        for n in 1..=3 {
            let Before::Turned { intent, .. } = a.before([0.0; 3], &mut h, Intent::default(), false, DT) else { panic!() };
            assert_eq!(intent, a.turn_intent(n, -1));
        }
    }

    #[test]
    fn during_the_turn_stop_then_left_then_walk_and_the_distance_is_measured_again() {
        // Rule 24 (Q94 c): the watermill's 0.576 rad turn takes 3 updates
        // (0.233, 0.233, 0.110): Stop, Left, then Walk while it finishes.
        let mut a = AutoMove::new(AutoKind::Walk { run: false }, [0.0, -1000.0], None);
        let mut h = -0.576f32;
        let walk = |turn| Intent { forward: 1, turn, run: false };
        assert!(matches!(a.before([0.0; 3], &mut h, Intent::default(), false, DT), Before::Turned { n: 1, intent, .. } if intent == Intent::default()));
        assert!(!a.walking());
        assert!(matches!(a.before([0.0; 3], &mut h, Intent::default(), false, DT), Before::Turned { n: 2, intent: Intent { forward: 0, turn: 1, run: false }, .. }));
        // He has walked a little during the turn; measured again at its end.
        assert_eq!(a.before([0.0, 50.0, 0.0], &mut h, Intent::default(), false, DT), Before::TurnDone { n: 3, intent: walk(0) });
        assert_eq!(a.phase, AutoPhase::Walking { from: [0.0, 50.0], distance: 1050.0 });
        // A longer turn walks from its third update, still turning.
        let mut b = AutoMove::new(AutoKind::Walk { run: true }, [0.0, -1000.0], None);
        let mut h = 1.2f32;
        for n in 1..=3 {
            if let Before::Turned { intent, .. } = b.before([0.0; 3], &mut h, Intent::default(), false, DT) {
                assert_eq!(intent, b.turn_intent(n, -1));
            }
        }
        assert_eq!(b.turn_intent(3, -1), Intent { forward: 1, turn: -1, run: true });
        assert!(b.walking());
        // pointAndCue: Left/Right to the end of the turn.
        let p = AutoMove::new(AutoKind::Point, [0.0, -1000.0], None);
        assert_eq!(p.turn_intent(5, 1), Intent { forward: 0, turn: 1, run: false });
    }
}
