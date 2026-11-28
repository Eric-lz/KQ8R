//! Barren Region's `KQLavaTile` (`tile-puzzle.md` rule 42, Batch 5).

use crate::active::{Active, WorldState};

/// Internal event kind used for `KQLavaTile`'s `0.1 s` / `7.0 s` rise/sink loop.
pub const LAVA_PLAY_EVENT: &str = "KQLavaPlay";

/// Runtime state of a `KQLavaTile` animated object (`tile-puzzle.md` rule 42).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LavaTileState {
    /// `0` = normal cycle, `1` = locked up (`Cue 2400`), `2` = sunk permanently (`Cue 2401`).
    pub mode: i32,
    pub active_count: i32,
    pub force_down: bool,
    pub use_alt_anim: bool,
    pub reversing: bool,
}

impl WorldState {
    fn lava_tile_shift_z(&mut self, i: usize, dz: f32) {
        self.anims[i].player.base.position[2] += dz;
        let name = self.anims[i].player.name.clone();
        if let Some(c) = self.clickables.iter_mut().find(|c| !c.gone && c.name.eq_ignore_ascii_case(&name)) {
            c.placement.position[2] += dz;
        }
    }

    fn lava_tile_set_hidden(&mut self, name: &str, hidden: bool) {
        self.plain_hidden.insert(name.to_ascii_lowercase(), hidden);
    }

    /// Handles `KQCueEvent` `2400`–`2403` on a `KQLavaTile` (`tile-puzzle.md` rule 42).
    pub(crate) fn lava_tile_cue(&mut self, i: usize, cue: i32, arg: Option<&str>, from: &str) {
        let name = self.anims[i].player.name.clone();
        let cur = self.anims[i].player.movement_name().to_string();
        let phase = self.anims[i].player.phase;
        let Some(lt) = self.anims[i].lava_tile.as_mut() else { return };
        match cue {
            2400 => {
                lt.mode = 1;
                if let Some(bmp) = arg.map(str::trim).filter(|s| !s.is_empty()) {
                    lt.use_alt_anim = true;
                    let bmp_own = bmp.to_string();
                    let lower = name.to_ascii_lowercase();
                    if cur.eq_ignore_ascii_case("stop") {
                        self.anims[i].player.start("up1");
                    } else if cur.eq_ignore_ascii_case("stopup") {
                        self.anims[i].player.start("stopup1");
                    } else if cur.eq_ignore_ascii_case("up") {
                        self.anims[i].player.start_at_phase_with_speed("up1", phase, 1.0);
                        self.lava_tile_shift_z(i, 50.0);
                    } else if cur.eq_ignore_ascii_case("down") {
                        lt.reversing = true;
                        self.anims[i].player.start_at_phase_with_speed("down1", phase, -1.0);
                    }
                    self.bmp_swaps.insert(lower, vec![("lvtile01.bmp".to_string(), bmp_own.clone())]);
                    self.note(format!(
                        "KQCueEvent 2400 {bmp_own} to KQLavaTile {name}{from}: mode=1, alt anim from '{cur}', swap lvtile01.bmp -> {bmp_own} (tile-puzzle.md rule 42)"
                    ));
                } else {
                    self.note(format!("KQCueEvent 2400 to KQLavaTile {name}{from}: mode=1 (no bmp)"));
                }
            }
            2401 => {
                lt.mode = 2;
                if cur.eq_ignore_ascii_case("stopup") {
                    self.anims[i].player.start("down");
                } else if cur.eq_ignore_ascii_case("stopup1") {
                    self.anims[i].player.start("down1");
                } else if cur.eq_ignore_ascii_case("up") || cur.eq_ignore_ascii_case("up1") {
                    if !lt.reversing {
                        lt.reversing = true;
                        self.anims[i].player.negate_speed();
                    }
                }
                self.note(format!(
                    "KQCueEvent 2401 to KQLavaTile {name}{from}: mode=2 (sink permanently from '{cur}', tile-puzzle.md rule 42)"
                ));
            }
            2402 => {
                lt.active_count -= 1;
                let reached_zero = lt.active_count == 0;
                if reached_zero {
                    lt.force_down = true;
                    if cur.eq_ignore_ascii_case("stopup") {
                        self.anims[i].player.start("down");
                    } else if cur.eq_ignore_ascii_case("stopup1") {
                        self.anims[i].player.start("down1");
                    } else if cur.eq_ignore_ascii_case("up") || cur.eq_ignore_ascii_case("up1") {
                        if !lt.reversing {
                            lt.reversing = true;
                            self.anims[i].player.negate_speed();
                        }
                    }
                }
                self.note(format!(
                    "KQCueEvent 2402 to KQLavaTile {name}{from}: activeCount={}, forceDown={reached_zero} (from '{cur}', tile-puzzle.md rule 42)",
                    self.anims[i].lava_tile.unwrap().active_count
                ));
            }
            2403 => {
                lt.active_count += 1;
                let count = lt.active_count;
                let rise = count == 1 || name.eq_ignore_ascii_case("tile43");
                if rise {
                    lt.force_down = false;
                    let anim = if lt.use_alt_anim { "up1" } else { "up" };
                    self.lava_tile_set_hidden(&name, false);
                    self.anims[i].player.start(anim);
                }
                self.note(format!(
                    "KQCueEvent 2403 to KQLavaTile {name}{from}: activeCount={count}{}{}",
                    if rise { ", unhidden & rising" } else { "" },
                    " (tile-puzzle.md rule 42)"
                ));
            }
            _ => {}
        }
    }

    /// Handles the internal delayed `up`/`down` event when `mode == 0 && !force_down`.
    pub(crate) fn lava_tile_delayed_play(&mut self, i: usize, movement: &str, from: &str) {
        let Some(lt) = self.anims[i].lava_tile else { return };
        let name = self.anims[i].player.name.clone();
        if lt.mode == 0 && !lt.force_down {
            self.anims[i].player.start(movement);
            self.note(format!("{LAVA_PLAY_EVENT} {movement} to KQLavaTile {name}{from}: plays '{movement}' (tile-puzzle.md rule 42)"));
        } else {
            self.note(format!("{LAVA_PLAY_EVENT} {movement} to KQLavaTile {name}{from}: skipped (mode={}, forceDown={})", lt.mode, lt.force_down));
        }
    }

    /// Handles `onEndLoop` transitions for a `KQLavaTile` (`tile-puzzle.md` rule 42).
    pub(crate) fn lava_tile_end_loop(&mut self, i: usize, ended: &str, now: f64) {
        let Some(mut lt) = self.anims[i].lava_tile else { return };
        let name = self.anims[i].player.name.clone();
        if ended.eq_ignore_ascii_case("down") {
            self.anims[i].player.start("stop");
            if lt.mode != 2 && !lt.force_down {
                self.queue.send(now, 0.1, &name, LAVA_PLAY_EVENT, &["up".to_string()], "KQLavaTile down end");
            } else {
                self.lava_tile_set_hidden(&name, true);
            }
        } else if ended.eq_ignore_ascii_case("up") {
            if !lt.reversing {
                self.anims[i].player.start("stopup");
                self.queue.send(now, 7.0, &name, LAVA_PLAY_EVENT, &["down".to_string()], "KQLavaTile up end");
            } else {
                lt.reversing = false;
                self.anims[i].lava_tile = Some(lt);
                self.anims[i].player.start("stop");
                self.lava_tile_shift_z(i, -50.0);
                self.lava_tile_set_hidden(&name, true);
            }
        } else if ended.eq_ignore_ascii_case("up1") {
            if !lt.reversing {
                self.anims[i].player.start("stopup1");
            } else {
                lt.reversing = false;
                self.anims[i].lava_tile = Some(lt);
                self.anims[i].player.start("stop1");
                self.lava_tile_shift_z(i, -50.0);
                self.lava_tile_set_hidden(&name, true);
            }
        } else if ended.eq_ignore_ascii_case("down1") {
            if lt.reversing {
                lt.reversing = false;
                self.anims[i].lava_tile = Some(lt);
                self.lava_tile_shift_z(i, 50.0);
                self.anims[i].player.start("stopup1");
            } else {
                self.anims[i].player.start("stop1");
                if lt.mode == 2 || lt.force_down {
                    self.lava_tile_set_hidden(&name, true);
                }
            }
        }
    }
}

impl Active {
    /// Checks if `e` is for a `KQLavaTile` (`Cue 2400`–`2403` or `KQLavaPlay`), returning `true` if handled.
    pub(crate) fn deliver_lava_tile(&mut self, e: &crate::events::Pending, from: &str) -> bool {
        if e.kind == LAVA_PLAY_EVENT {
            if let Some(i) = self.world.anim_index(&e.target).filter(|&i| !self.world.anims[i].gone && self.world.anims[i].lava_tile.is_some()) {
                let mov = e.data.first().map(String::as_str).unwrap_or("up");
                self.world.lava_tile_delayed_play(i, mov, from);
                return true;
            }
            return false;
        }
        if e.kind == "KQCueEvent" {
            if let Some(cue) = e.data.first().and_then(|s| s.parse::<i32>().ok()).filter(|c| (2400..=2403).contains(c)) {
                if let Some(i) = self.world.anim_index(&e.target).filter(|&i| !self.world.anims[i].gone && self.world.anims[i].lava_tile.is_some()) {
                    let arg = e.data.get(1).map(String::as_str);
                    self.world.lava_tile_cue(i, cue, arg, from);
                    return true;
                }
            }
        }
        false
    }
}
