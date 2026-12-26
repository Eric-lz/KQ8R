//! Temple 3 sliding number-tile puzzle (`KQPushTile`, `pushing.md` rules 13a–13e, Batch 7).
//!
//! Covers the 9 numbered stone blocks (`order01`–`order09`) on a 5 × 5 grid (`tilepos = row * 10 + col`):
//! pushing touches move any contiguous line of tiles one cell (`780` units) if an empty cell lies ahead,
//! play `tempush.anm` (`tempush`/`tempushf` or `trypush`/`trypushf`), and on solving `11..33` send
//! `KQCueEvent 1 0` to `door03a` and lock all 9 tiles to solid `colliderType = 1`.

use crate::world::{AnimObject, Request, WorldState};
use crate::named_anim::STOP_NAME;

/// Class name in `.kq` (`MASK/temple3/kq/order01.kq`–`order09.kq`).
pub const PUSH_TILE_CLASS: &str = "KQPushTile";

/// Solid non-pushable collider type set once all 9 tiles are solved (`pushing.md` rule 13e).
pub const PUSH_TILE_SOLVED_TYPE: u32 = 1;
/// Original scripted-pushable collider type (`0x10101` = `65793`).
pub const PUSH_TILE_TYPE: u32 = 0x10101;
/// Grid spacing in world units (`780`, `pushing.md` rule 13a).
pub const PUSH_TILE_STEP: f32 = 780.0;
/// Connor's snapped distance back from tile centre along push axis (`860`, rule 13c).
pub const PUSH_TILE_CONNOR_BACK: f32 = 860.0;
/// Connor's vertical snap offset above the tile base (`+25`, rule 13c).
pub const PUSH_TILE_CONNOR_Z: f32 = 25.0;

/// Exact solved order for `order01`–`order09` (`pushing.md` rule 13e).
pub const PUSH_TILE_SOLVED: [(&str, i32); 9] = [
    ("order01", 11),
    ("order02", 12),
    ("order03", 13),
    ("order04", 21),
    ("order05", 22),
    ("order06", 23),
    ("order07", 31),
    ("order08", 32),
    ("order09", 33),
];

/// Per-instance state for a `KQPushTile` object (`pushing.md` rule 13a).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PushTile {
    /// Two-digit `row * 10 + col` on the 5 × 5 grid (`row` in `0..=4`, `col` in `0..=4`).
    pub tile_pos: i32,
    /// True on the tile Connor pushed directly until its slide finishes.
    pub initiator: bool,
    /// Exact world-space destination `(start + delta)` snapped on `EndLoop`
    /// so play-once root-motion steps (`loops_move_base = true`) are not double-added.
    pub target_pos: Option<[f32; 3]>,
}

impl PushTile {
    pub fn new(tile_pos: i32) -> Self {
        PushTile { tile_pos, initiator: false, target_pos: None }
    }
}

#[derive(Debug, Clone, Copy)]
struct PushAxis {
    delta: i32,
    movement: &'static str,
    step: [f32; 3],
    connor_pos: [f32; 3],
    connor_heading: f32,
}

fn push_axis(tile_pos: [f32; 3], normal: [f32; 3]) -> PushAxis {
    use std::f32::consts::{FRAC_PI_2, PI};
    let [tx, ty, tz] = tile_pos;
    if normal[1].abs() >= normal[0].abs() {
        if normal[1] >= 0.0 {
            // Normal (0, +1): pushing south (-Y), row + 1 (delta +10).
            PushAxis {
                delta: 10,
                movement: "down",
                step: [0.0, -PUSH_TILE_STEP, 0.0],
                connor_pos: [tx, ty + PUSH_TILE_CONNOR_BACK, tz + PUSH_TILE_CONNOR_Z],
                connor_heading: 0.0,
            }
        } else {
            // Normal (0, -1): pushing north (+Y), row - 1 (delta -10).
            PushAxis {
                delta: -10,
                movement: "up",
                step: [0.0, PUSH_TILE_STEP, 0.0],
                connor_pos: [tx, ty - PUSH_TILE_CONNOR_BACK, tz + PUSH_TILE_CONNOR_Z],
                connor_heading: PI,
            }
        }
    } else if normal[0] < 0.0 {
        // Normal (-1, 0): pushing east (+X), col + 1 (delta +1).
        PushAxis {
            delta: 1,
            movement: "right",
            step: [PUSH_TILE_STEP, 0.0, 0.0],
            connor_pos: [tx - PUSH_TILE_CONNOR_BACK, ty, tz + PUSH_TILE_CONNOR_Z],
            connor_heading: FRAC_PI_2,
        }
    } else {
        // Normal (+1, 0): pushing west (-X), col - 1 (delta -1).
        PushAxis {
            delta: -1,
            movement: "left",
            step: [-PUSH_TILE_STEP, 0.0, 0.0],
            connor_pos: [tx + PUSH_TILE_CONNOR_BACK, ty, tz + PUSH_TILE_CONNOR_Z],
            connor_heading: -FRAC_PI_2,
        }
    }
}

fn in_grid(cell: i32) -> bool {
    let row = cell.div_euclid(10);
    let col = cell.rem_euclid(10);
    (0..=4).contains(&row) && (0..=4).contains(&col)
}

fn tile_at(anims: &[AnimObject], cell: i32) -> Option<usize> {
    anims
        .iter()
        .position(|a| !a.gone && a.push_tile.is_some_and(|p| p.tile_pos == cell))
}

impl WorldState {
    pub(crate) fn push_tile_index(&self, name: &str) -> Option<usize> {
        self.anims
            .iter()
            .position(|a| !a.gone && a.push_tile.is_some() && a.player.name.eq_ignore_ascii_case(name))
    }

    /// `KQPushTile` built-in pushing handler (`pushing.md` rules 13b–13d).
    pub(crate) fn push_tile_push(&mut self, i: usize, normal: [f32; 3]) {
        let name = self.anims[i].player.name.clone();
        let tile_pos = self.anims[i].player.base.position;
        let start_cell = self.anims[i].push_tile.unwrap().tile_pos;
        let at = format!("{name} ({PUSH_TILE_CLASS} push, pushing.md 13b)");

        let axis = push_axis(tile_pos, normal);
        let mut chain = Vec::new();
        let mut cur = start_cell;
        let can_push = loop {
            if !in_grid(cur) {
                break false;
            }
            if let Some(hit) = tile_at(&self.anims, cur) {
                // Avoid pushing if any tile in the chain is currently sliding.
                if self.anims[hit].push_tile.is_some_and(|p| p.target_pos.is_some()) {
                    break false;
                }
                chain.push(hit);
                cur += axis.delta;
            } else {
                break true;
            }
        };

        // Step 1: handsOff 1, Wait, disable collision on pushed tile, snap Connor (13b–13c).
        self.requests.push(Request::HandsOff { on: true, at: at.clone() });
        self.requests.push(Request::ConnorWait { at: at.clone() });
        self.set_push_tile_collision(&name, 0, &at);
        self.requests.push(Request::Move {
            who: "Connor".into(),
            flags: 0,
            position: axis.connor_pos,
            turn: [0.0, 0.0, axis.connor_heading],
            at: at.clone(),
        });

        let anim_name = match (can_push, self.first_person) {
            (true, false) => "tempush",
            (true, true) => "tempushf",
            (false, false) => "trypush",
            (false, true) => "trypushf",
        };
        self.requests.push(Request::ConnorSpecial {
            items: format!("AnimList=tempush.anm,AnimListOn,{anim_name}"),
            hold: false,
            at: at.clone(),
        });

        if !can_push {
            self.note(format!(
                "{at}: cell {start_cell} blocked along delta {:+} (normal ({:.2}, {:.2})): plays {anim_name}, restores collision {PUSH_TILE_TYPE:#x}",
                axis.delta, normal[0], normal[1]
            ));
            self.set_push_tile_collision(&name, PUSH_TILE_TYPE, &at);
            self.requests.push(Request::HandsOff { on: false, at });
            return;
        }

        let now = self.now();
        let moved_names: Vec<String> = chain.iter().map(|&idx| self.anims[idx].player.name.clone()).collect();
        self.anims[i].push_tile.as_mut().unwrap().initiator = true;
        for idx in chain {
            let cur_pos = self.anims[idx].player.base.position;
            if let Some(pt) = self.anims[idx].push_tile.as_mut() {
                pt.tile_pos += axis.delta;
                pt.target_pos = Some([
                    cur_pos[0] + axis.step[0],
                    cur_pos[1] + axis.step[1],
                    cur_pos[2] + axis.step[2],
                ]);
            }
            let st = self.anims[idx].player.start(axis.movement);
            if st.unknown {
                self.note(format!("{at}: {} has no '{}' movement", self.anims[idx].player.name, axis.movement));
            }
        }
        let _ = now;
        self.note(format!(
            "{at}: pushing {:?} along '{}' (delta {:+}): plays {anim_name}",
            moved_names, axis.movement, axis.delta
        ));
    }

    /// Completes a `KQPushTile` slide on `EndLoop` (`pushing.md` rule 13e).
    pub(crate) fn push_tile_end_loop(&mut self, i: usize, movement: &str, now: f64) {
        if !matches!(movement.to_ascii_lowercase().as_str(), "down" | "up" | "right" | "left") {
            return;
        }
        let Some(mut pt) = self.anims[i].push_tile else { return };
        let name = self.anims[i].player.name.clone();
        let at = format!("{name} ({PUSH_TILE_CLASS} EndLoop, pushing.md 13e)");
        if let Some(target) = pt.target_pos.take() {
            self.anims[i].player.base.position = target;
        }
        let now_at = self.anims[i].player.placement();
        if let Some(c) = self.clickables.iter_mut().find(|c| !c.gone && c.name.eq_ignore_ascii_case(&name)) {
            c.placement = now_at;
        }
        self.anims[i].player.start(STOP_NAME);
        let was_initiator = std::mem::take(&mut pt.initiator);
        self.anims[i].push_tile = Some(pt);

        if !was_initiator {
            return;
        }

        self.requests.push(Request::HandsOff { on: false, at: at.clone() });
        let solved = PUSH_TILE_SOLVED.iter().all(|(tile_name, target_cell)| {
            self.push_tile_index(tile_name)
                .and_then(|idx| self.anims[idx].push_tile)
                .is_some_and(|p| p.tile_pos == *target_cell)
        });
        if solved {
            self.note(format!("{at}: SOLVED 11..33! Cue 1 -> door03a, locking all 9 tiles colliderType=1"));
            self.queue.send(now, 0.0, "door03a", "KQCueEvent", &["1".into(), "0".into()], &at);
            let tile_names: Vec<String> = self
                .anims
                .iter()
                .filter(|a| !a.gone && a.push_tile.is_some())
                .map(|a| a.player.name.clone())
                .collect();
            for tn in tile_names {
                self.set_push_tile_collision(&tn, PUSH_TILE_SOLVED_TYPE, &at);
            }
        } else {
            self.note(format!("{at}: tilepos now {}, puzzle not solved yet; restoring collision {PUSH_TILE_TYPE:#x}", pt.tile_pos));
            self.set_push_tile_collision(&name, PUSH_TILE_TYPE, &at);
        }
    }

    fn set_push_tile_collision(&mut self, name: &str, collision_type: u32, at: &str) {
        if let Some(c) = self.clickables.iter_mut().find(|c| !c.gone && c.name.eq_ignore_ascii_case(name)) {
            c.collision_type = collision_type;
        }
        self.requests.push(Request::CollisionType {
            name: name.to_string(),
            collision_type,
            at: at.to_string(),
        });
    }
}

impl crate::world::Active {
    /// Entry point for Connor's pushing touches with surface normal (`pushing.md` 13b).
    pub fn push_call_with_normal(&mut self, name: &str, normal: [f32; 3]) -> bool {
        if let Some(i) = self.world.push_tile_index(name) {
            self.world.push_tile_push(i, normal);
            return true;
        }
        self.push_call(name)
    }

    pub fn push_call(&mut self, name: &str) -> bool {
        if let Some(i) = self.world.push_tile_index(name) {
            self.world.push_tile_push(i, [0.0, 1.0, 0.0]);
            return true;
        }
        // pushing.md rule 11a: a `KQPaddleObject` runs its own push.
        if self.world.clickables.iter().any(|c| !c.gone && c.class.eq_ignore_ascii_case(crate::world::PADDLE_CLASS) && c.name.eq_ignore_ascii_case(name)) {
            self.paddle_push(name);
            return true;
        }
        self.world.note(format!("{name}: pushed by Connor: its script gets Push (pushing.md rule 3)"));
        if !self.call_named(name, &["Push"]) {
            self.world.note(format!("{name}: no object with a script by that name: Push not called"));
        }
        let still = self.world.collision_type_of(name).is_some_and(|t| t & crate::collide::PUSHABLE != 0);
        if still {
            self.world.note(format!("{name}: still a pushable after its Push call: from now on a wall for Connor (pushing.md \"Do not reproduce\")"));
        }
        !still
    }
}
