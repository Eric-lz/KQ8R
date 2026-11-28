//! Temple 4 final boss (`KQLucreto`, `LucEnd` and `LucEndFar`,
//! `docs/behaviour/fighting.md` section 7d, Batch 7).

use crate::active::WorldState;
use crate::character::State;
use crate::fight::HitKind;
use crate::named_anim::STOP_NAME;

/// Class name in `.kq` (`MASK/temple4/kq/lucend.kq`).
pub const LUCRETO_CLASS: &str = "KQLucreto";
pub const LUCRETO_MELEE_NAME: &str = "LucEnd";
pub const LUCRETO_RANGED_NAME: &str = "LucEndFar";

/// Per-instance state for `KQLucreto` (`fighting.md` 7d).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lucreto {
    /// 3D distance threshold for swapping between melee (`LucEnd`) and ranged (`LucEndFar`).
    pub change_dist: f32,
    /// Game-time timestamp (`now < move_time`) before which Lucreto stays idle in `Wait`.
    pub move_time: f64,
    /// File `hidden=` flag so hidden checks respect initial `.kq` state before scripts run.
    pub initially_hidden: bool,
}

impl Lucreto {
    pub fn new(change_dist: f32, move_time: f64, initially_hidden: bool) -> Self {
        Lucreto { change_dist, move_time, initially_hidden }
    }
}

fn dist3(a: [f32; 3], b: [f32; 3]) -> f32 {
    let [dx, dy, dz] = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

impl WorldState {
    /// `KQLucreto` 0-damage taunt (`fighting.md` 7d): speaks `7000 0 0 51 1`
    /// instead of running the normal hit handler.
    pub(crate) fn lucreto_zero_hit_taunt(&mut self, j: usize, from: &str, kind: HitKind) -> bool {
        let Some(name) = self.anims.get(j).filter(|a| a.character.as_deref().is_some_and(|c| c.lucreto.is_some())).map(|a| a.player.name.clone()) else {
            return false;
        };
        let words: Vec<String> = ["KQMonster::speak", &name, &name, "7000", "0", "0", "51", "1", "1"]
            .into_iter()
            .map(str::to_string)
            .collect();
        self.speak(&words, &format!("{name} 0-damage hit from {from}"));
        self.fight_note(&name, format!("0-damage hit from {from} ({}) -> 7000 0 0 51 1 taunt (fighting.md 7d)", kind.name()));
        true
    }

    /// `KQLucreto` per-update Wait/Move hook (`fighting.md` 7d):
    /// - If `now < moveTime`, forces `Wait` and returns `true` so he stays idle.
    /// - Otherwise swaps `LucEnd` <-> `LucEndFar` across `changeDist` (3D distance).
    /// Returns `true` if normal AI (`alarm_rules`/`idle`/`wander`) should be skipped this update.
    pub(crate) fn lucreto_step(&mut self, i: usize, now: f64) -> bool {
        let (name, state, lu, pos, is_ranged) = {
            let a = &self.anims[i];
            let Some(c) = a.character.as_deref() else { return false };
            let Some(lu) = c.lucreto else { return false };
            let is_ranged = c.fight.as_ref().is_some_and(|f| f.settings.ranged_weapon.is_some())
                || c.ai.as_ref().is_some_and(|ai| ai.settings.do_mode != 0)
                || a.player.name.eq_ignore_ascii_case(LUCRETO_RANGED_NAME);
            (a.player.name.clone(), c.state, lu, a.player.base.position, is_ranged)
        };
        if !matches!(state, State::Wait | State::Move) || self.hidden_now(&name, lu.initially_hidden) {
            return false;
        }
        if now < lu.move_time {
            if state != State::Wait {
                let a = &mut self.anims[i];
                let line = a.character.as_deref_mut().unwrap().set_state(&mut a.player, "Wait", &[], now);
                self.character_note(&name, format!("moveTime {now:.2} < {:.2}: forced Wait ({line}) (fighting.md 7d)", lu.move_time));
            } else if self.anims[i].player.movement_name() != STOP_NAME && self.anims[i].player.has_ended() {
                let _ = self.anims[i].player.request(STOP_NAME);
            }
            return true;
        }
        let Some(connor) = self.connor_at else {
            return false;
        };
        let d3 = dist3(pos, connor);
        let swap_target = if is_ranged && d3 < lu.change_dist {
            Some(LUCRETO_MELEE_NAME)
        } else if !is_ranged && d3 > lu.change_dist {
            Some(LUCRETO_RANGED_NAME)
        } else {
            None
        };
        let Some(other_name) = swap_target else {
            return false;
        };
        let Some(j) = self.character_index(other_name) else {
            return false;
        };
        if i == j {
            return false;
        }

        let src_base = self.anims[i].player.base;
        let src_home = self.anims[i].character.as_deref().and_then(|c| c.ai.as_ref()).map(|ai| ai.home).unwrap_or(src_base.position);
        let dst_name = self.anims[j].player.name.clone();

        // Hide current form and turn off its gravity.
        if let Some(c) = self.anims[i].character.as_deref_mut() {
            c.gravity = false;
            c.in_range = false;
        }
        self.plain_hidden.insert(name.to_ascii_lowercase(), true);
        self.active_list.retain(|n| !n.eq_ignore_ascii_case(&name));

        // Move target form to exact placement (plus home when swapping to LucEndFar / always), unhide & enable gravity.
        {
            let dst = &mut self.anims[j];
            dst.player.base = src_base;
            if let Some(c) = dst.character.as_deref_mut() {
                c.gravity = true;
                c.in_range = true;
                if let Some(m) = c.mover.as_mut() {
                    m.position = src_base.position;
                }
                if let Some(ai) = c.ai.as_mut() {
                    ai.home = src_home;
                }
                if matches!(c.state, State::None | State::Move) {
                    let _ = c.set_state(&mut dst.player, "Wait", &[], now);
                }
            }
        }
        self.plain_hidden.insert(dst_name.to_ascii_lowercase(), false);

        self.fight_note(
            &name,
            format!(
                "swap to {dst_name} at 3D dist {d3:.0} (changeDist {:.0}): pos ({:.0}, {:.0}, {:.0}) (fighting.md 7d)",
                lu.change_dist, src_base.position[0], src_base.position[1], src_base.position[2]
            ),
        );
        true
    }
}
