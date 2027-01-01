//! Short, world-space paths swept by Connor's feet. One sample per world
//! update, independent of the number of frames drawn between updates.
use bevy::prelude::*;

const FADE: f64 = 1.2;
const LIMIT: usize = 18; // 1.2 seconds at 15 updates/s
pub(super) const ROWS: usize = 2 + LIMIT * 2;

#[derive(Clone)]
struct Step {
    from: Vec3,
    to: Vec3,
    time: f64,
    strength: f32,
}

#[derive(Clone, Default)]
pub(crate) struct Wake {
    last: Option<(f64, Vec3, bool)>,
    steps: Vec<Step>,
}

impl Wake {
    pub(super) fn advance(&mut self, now: f64, feet: Vec3, grounded: bool) {
        let Some((time, from, was_grounded)) = self.last else {
            self.last = Some((now, feet, grounded));
            return;
        };
        if now == time && feet == from {
            return;
        }
        self.last = Some((now, feet, grounded));
        let dt = (now - time) as f32;
        let delta = feet - from;
        // Reject time discontinuities and moves much faster than a sprint.
        if dt <= 0. || dt > 0.3 || delta.length() > 2. + 55. * dt {
            self.steps.clear();
            return;
        }
        self.steps.retain(|s| now - s.time < FADE);
        let speed = delta.xz().length() / dt;
        if !grounded || !was_grounded || speed < 0.5 {
            return;
        }
        if self.steps.len() == LIMIT {
            self.steps.remove(0);
        }
        self.steps.push(Step {
            from,
            to: feet,
            time: now,
            strength: (speed / 24.).min(1.).sqrt(),
        });
    }

    // Avoid the per-segment shader loop outside this small patch of ground.
    // Only the active rows will be read. The light array starts at a fixed offset.
    pub(super) fn pack(&self, rows: &mut [[f32; 4]]) -> usize {
        let Some((now, _, _)) = self.last else {
            return 0;
        };
        if self.steps.is_empty() {
            return 0;
        }
        let mut lo = Vec3::splat(f32::INFINITY);
        let mut hi = Vec3::splat(f32::NEG_INFINITY);
        for (step, pair) in self.steps.iter().zip(rows[2..].chunks_exact_mut(2)) {
            let age = ((now - step.time) / FADE) as f32;
            let fade = 1. - age * age * (3. - 2. * age);
            lo = lo.min(step.from).min(step.to);
            hi = hi.max(step.from).max(step.to);
            pair[0] = step.from.extend(step.strength * fade).to_array();
            let direction = step.to - step.from;
            pair[1] = direction.extend(age).to_array();
        }
        rows[0] = (lo - Vec3::new(12., 2., 12.)).extend(0.).to_array();
        rows[1] = (hi + Vec3::new(12., 8., 12.)).extend(0.).to_array();
        self.steps.len()
    }
}

pub(crate) fn update(
    display: Option<ResMut<super::super::DisplayScene>>,
    doors: Option<Res<crate::door_view::DoorSim>>,
    connor: Option<Res<crate::connor_view::ConnorSim>>,
) {
    let Some(mut display) = display else { return };
    let Some(frame) = display.sunlight.as_mut() else {
        return;
    };
    let enabled =
        frame.volume.is_some() && frame.fog_settings.interactive && frame.fog_settings.ground;
    let wake = &mut frame.wake;
    let active = !wake.steps.is_empty();
    if let Some((sim, c)) = doors.zip(connor).filter(|_| enabled) {
        let feet = Vec3::from(crate::to_bevy(c.mover.position, [0.; 3]));
        wake.advance(sim.active.world.now(), feet, c.mover.on_ground);
    } else if wake.last.is_some() {
        *wake = Wake::default();
    }
    if active != !wake.steps.is_empty() {
        let state = if active { "clear" } else { "started" };
        frame
            .shared
            .log
            .lock()
            .unwrap()
            .summary(format!("PT: fog wake {state}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_pause_settle_and_reset() {
        let mut wake = Wake::default();
        let mut rows = [[0.; 4]; ROWS];
        wake.advance(0., Vec3::ZERO, true);
        wake.advance(0.1, Vec3::X, true);
        assert_eq!(wake.pack(&mut rows), 1);
        let walk = rows[2][3];
        wake.advance(0.2, Vec3::X * 3., true);
        assert_eq!(wake.pack(&mut rows), 2);
        assert!(rows[4][3] > walk);
        let running = rows;
        wake.advance(0.2, Vec3::X * 3., true);
        wake.pack(&mut rows);
        assert_eq!(rows, running);
        for tick in 3..=8 {
            wake.advance(tick as f64 / 10., Vec3::X * 3., true);
        }
        wake.pack(&mut rows);
        assert!((rows[4][3] - running[4][3] * 0.5).abs() < 1e-5);
        for tick in 9..=15 {
            wake.advance(tick as f64 / 10., Vec3::X * 3., true);
        }
        assert_eq!(wake.pack(&mut rows), 0);
        wake.advance(1.6, Vec3::X * 4., false);
        wake.advance(1.7, Vec3::X * 5., true);
        assert_eq!(wake.pack(&mut rows), 0);
        wake.advance(1.8, Vec3::X * 6., true);
        assert_eq!(wake.pack(&mut rows), 1);
        wake.advance(1.9, Vec3::X * 60., true);
        assert_eq!(wake.pack(&mut rows), 0);
        wake.advance(2., Vec3::X * 61., true);
        wake.advance(0., Vec3::ZERO, true);
        assert_eq!(wake.pack(&mut rows), 0);
    }
}
