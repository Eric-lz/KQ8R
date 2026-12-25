//! Connor's `Tile3` state: Barren Region's lava prime puzzle tiles
//! (`docs/behaviour/tile-puzzle.md` rules 43–46; Batch 5). Rules that need no viewer
//! live in `kq8_core::tile3`.

use kq8_core::connor::{Intent, Mode, SpecialStep};
use kq8_core::connor_auto::{AutoKind, AutoMove};
use kq8_core::tile3::{self, Cell3, PrimeTracker, Tile3Grid, Where3};
use kq8_core::weapons::WeaponMode;

use super::{tile::TileCall, ConnorSim};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Stage3 {
    Keys,
    Turning {
        to_pos: [f32; 3],
        to_cell: Option<Cell3>,
        straight: bool,
        back: bool,
        exiting: bool,
    },
    Jumping {
        exiting: bool,
    },
}

/// Connor's `Tile3` runtime state.
#[derive(Debug, Clone)]
pub struct Tile3Run {
    grid: Tile3Grid,
    pub can_exit: bool,
    pub solved: bool,
    primes: PrimeTracker,
    stage: Stage3,
    lit: Option<Cell3>,
    remembered: i8,
}

impl Tile3Run {
    /// Object name of the lit tile (`tile<r><c>`), if any.
    pub fn lit_name(&self) -> Option<String> {
        self.lit.map(Cell3::tile_name)
    }
}

impl ConnorSim {
    /// Rule 44: enter `Tile3`. Reads the 35 tiles, sets `tileExit 0`, puts away any
    /// drawn weapon, and schedules `mlava.aud` push (+0.2 s via `KQMusic::push`).
    pub fn enter_tile3(&mut self, place_of: &dyn Fn(&str) -> Option<[f32; 3]>, solved: bool, at: &str) -> String {
        let (grid, missing) = Tile3Grid::read(place_of);
        let found = 35 - missing.len();
        let missing = if missing.is_empty() {
            String::new()
        } else {
            format!("; not found, skipped (Do not reproduce: the original crashes): {}", missing.join(" "))
        };
        self.walker.auto = None;
        self.intent.forward = 0;
        let start = if self.set_mode != WeaponMode::None {
            let l = self.ready_set(None, WeaponMode::None, None, false, false, true, None);
            format!("a weapon was out: away, empty hands ({l})")
        } else {
            self.walker.stand_now();
            "stop".to_string()
        };
        self.tile3 = Some(Tile3Run {
            grid,
            can_exit: false,
            solved,
            primes: PrimeTracker::default(),
            stage: Stage3::Keys,
            lit: None,
            remembered: 0,
        });
        self.tile_calls.push(TileCall::Line("KQMusic::push mlava.aud".into()));
        let spot = self.tile3_where();
        let line = format!(
            "enters the Tile3 state: {found} of 35 Barren tiles{missing}; at {}; solved={solved}; exit switch off; {start} (tile-puzzle.md rules 43–44)",
            show3(spot)
        );
        self.log.detail(format!("connor update {}: {line} ({at})", self.updates));
        line
    }

    fn tile3_where(&self) -> Where3 {
        let p = self.mover.position;
        self.tile3.as_ref().map_or(Where3::South, |t| t.grid.where_is(p[0], p[1]))
    }

    /// Out of `Tile3` into `Wait`: schedules `mlava.aud` pop (+0.2 s) and, if unsolved,
    /// sends `Cue 2402` to all 35 tiles (`tile00`–`tile46`).
    pub fn leave_tile3(&mut self) -> String {
        if self.tile3.as_ref().is_some_and(|t| matches!(t.stage, Stage3::Jumping { .. })) {
            self.mover.end_tile_jump();
        }
        let solved = self.tile3.take().is_some_and(|t| t.solved);
        self.tile_calls.push(TileCall::Line("KQMusic::pop mlava.aud".into()));
        if !solved {
            for r in 0..tile3::ROWS {
                for c in 0..tile3::COLS {
                    let name = Cell3::new(r, c).tile_name();
                    self.tile_calls.push(TileCall::Line(format!("sendEvent 0 {name} KQCueEvent 2402")));
                }
            }
        }
        self.walker.auto = None;
        self.walker.stand_now();
        format!("leaves the Tile3 state (solved={solved}): Wait")
    }

    /// Before Connor's physics update (`rules 45–46`).
    pub fn tile3_step(&mut self, intent: &mut Intent, jump: bool) -> Vec<String> {
        let mut lines = Vec::new();
        let Some((stage, solved)) = self.tile3.as_ref().map(|t| (t.stage, t.solved)) else {
            return lines;
        };
        let spot = self.tile3_where();
        let special_over = self.walker.mode == Mode::Free;
        match stage {
            Stage3::Keys => {
                let f = std::mem::replace(&mut intent.forward, 0);
                let pressed = {
                    let t = self.tile3.as_mut().unwrap();
                    let p = (f != 0 && f != t.remembered) || jump;
                    t.remembered = f;
                    p
                };
                let ahead = tile3::jump_target(&self.tile3.as_ref().unwrap().grid, spot, self.walker.heading, false, solved)
                    .and_then(|j| j.target_cell);
                self.tile3_light(ahead, &mut lines);
                if pressed && special_over && self.walker.auto.is_none() {
                    let back = f < 0 && !jump;
                    if jump {
                        lines.push("Tile3: the Jump key: a forward jump (rule 45)".to_string());
                    }
                    if let Some(cand) = tile3::jump_target(&self.tile3.as_ref().unwrap().grid, spot, self.walker.heading, back, solved) {
                        if back {
                            self.tile3_light(cand.target_cell, &mut lines);
                        }
                        let p = self.mover.position;
                        let face = if back {
                            [2.0 * p[0] - cand.target_pos[0], 2.0 * p[1] - cand.target_pos[1]]
                        } else {
                            [cand.target_pos[0], cand.target_pos[1]]
                        };
                        self.walker.auto = Some(AutoMove::new(AutoKind::Point, face, None));
                        intent.turn = 0;
                        self.tile3.as_mut().unwrap().stage = Stage3::Turning {
                            to_pos: cand.target_pos,
                            to_cell: cand.target_cell,
                            straight: cand.straight,
                            back,
                            exiting: cand.exiting,
                        };
                        lines.push(format!(
                            "Tile3: {} jump from {} toward {} (heading {:.3}, {}{}): turns to ({:.0}, {:.0}) first (rule 45)",
                            if back { "back" } else { "forward" },
                            show3(spot),
                            cand.target_cell.map_or_else(|| "bridge exit".into(), |c| c.to_string()),
                            self.walker.heading,
                            if cand.straight { "straight" } else { "diagonal" },
                            if cand.exiting { ", exiting" } else { "" },
                            face[0],
                            face[1],
                        ));
                    }
                }
            }
            Stage3::Turning { to_pos: _, to_cell: _, straight, back, exiting } => {
                intent.forward = 0;
                intent.turn = 0;
                if self.walker.auto.is_none() {
                    let mov = tile3::jump_movement(straight, back);
                    let play = self.tile3_play(mov);
                    if play.ends_with("plays") {
                        self.mover.start_tile_jump();
                        self.tile3.as_mut().unwrap().stage = Stage3::Jumping { exiting };
                        lines.push(format!(
                            "Tile3: turned (heading {:.3}); {play}, gravity & keep-on-ground off (rule 45)",
                            self.walker.heading
                        ));
                    } else {
                        self.tile3.as_mut().unwrap().stage = Stage3::Keys;
                        lines.push(format!("Tile3: {play}; no jump"));
                    }
                }
            }
            Stage3::Jumping { exiting } => {
                intent.forward = 0;
                intent.turn = 0;
                if special_over {
                    self.mover.end_tile_jump();
                    self.walker.stand_now();
                    self.tile3_land(exiting, spot, &mut lines);
                }
            }
        }
        lines
    }

    /// Follow-on immediately after a `Tile3` jump finishes (`stop` skipped, matching `Tile`).
    pub fn tile3_follow_on(&mut self) -> Vec<String> {
        let ended = self.walker.mode == Mode::Free && self.tile3.as_ref().is_some_and(|t| matches!(t.stage, Stage3::Jumping { .. }));
        if !ended {
            return Vec::new();
        }
        let mut idle = Intent { forward: 0, turn: 0, ..self.intent };
        self.tile3_step(&mut idle, false)
    }

    fn tile3_land(&mut self, exiting: bool, spot: Where3, lines: &mut Vec<String>) {
        let p = self.mover.position;
        let head = format!("Tile3: landed at ({:.0}, {:.0}, {:.0}) = {}", p[0], p[1], p[2], show3(spot));
        if exiting {
            let script = if spot == Where3::South {
                tile3::SOUTH_EXIT_SCRIPT
            } else {
                tile3::NORTH_EXIT_SCRIPT
            };
            if let Some(t) = self.tile3.as_mut() {
                t.can_exit = true;
                t.remembered = 0;
                t.stage = Stage3::Keys;
            }
            let left = self.leave_tile3();
            self.tile_calls.push(TileCall::RunScript {
                file: script,
                args: vec!["StartExit".to_string()],
            });
            lines.push(format!("{head}: exiting -> tileExit 1, {left}, queued {script} StartExit (rule 45)"));
            return;
        }

        let t = self.tile3.as_mut().unwrap();
        t.remembered = 0;
        t.stage = Stage3::Keys;

        let res = t.primes.on_land(spot, t.solved);
        if res.drop_tile24 {
            self.tile_calls.push(TileCall::Line("sendEvent 0 tile24 KQCueEvent 2401".into()));
            lines.push(format!("{head}: stepped off tile24 -> Cue 2401 to tile24 (rule 46)"));
        } else {
            if let Some(snd) = res.sound {
                self.tile_calls.push(TileCall::Line(format!("KQSound::play {snd}")));
            }
            if let Some((tile_name, bmp)) = res.lock_tile {
                self.tile_calls.push(TileCall::Line(format!(
                    "sendEvent 0 {tile_name} KQCueEvent 2400 {bmp}"
                )));
            }
            if res.solved {
                self.tile_calls.push(TileCall::Line("sendEvent 0 tile43 KQCueEvent 2403".into()));
                for r in 0..tile3::ROWS {
                    let col3 = Cell3::new(r, 3).tile_name();
                    self.tile_calls.push(TileCall::Line(format!("sendEvent 0 {col3} KQCueEvent 2400 lvtile01.bmp")));
                }
                for r in 0..tile3::ROWS {
                    for c in 0..tile3::COLS {
                        let cur = Cell3::new(r, c);
                        if c != 3 && !(r == 2 && c == 4) {
                            self.tile_calls.push(TileCall::Line(format!("sendEvent 0 {} KQCueEvent 2401", cur.tile_name())));
                        }
                    }
                }
                t.solved = true;
                self.tile_calls.push(TileCall::MarkTile3Solved);
                self.tile_calls.push(TileCall::Line(format!(
                    "sendEvent 0 Connor KQStatsChangeRequestEvent 0 0 0 0 {}",
                    tile3::SOLVED_XP
                )));
                self.tile_calls.push(TileCall::Set("Barren::Tile::Complete", "true"));
                self.tile_calls.push(TileCall::Line(format!(
                    "addMapIcon {} {} {}",
                    tile3::SOLVED_MAP_ICON,
                    tile3::SOLVED_MAP_POS.0,
                    tile3::SOLVED_MAP_POS.1
                )));
                lines.push(format!(
                    "{head}: SOLVED prime sequence! col-3 locked, others sunk (tile24 pending drop), +{} XP, Barren::Tile::Complete=true, map icon {} (rule 46)",
                    tile3::SOLVED_XP,
                    tile3::SOLVED_MAP_ICON
                ));
            } else {
                lines.push(format!(
                    "{head}: prime={}, in_order={} (rule 46)",
                    t.primes.last_prime,
                    t.primes.in_order
                ));
            }
        }

        let solved = self.tile3.as_ref().is_some_and(|t| t.solved);
        let ahead = self
            .tile3
            .as_ref()
            .and_then(|t| tile3::jump_target(&t.grid, spot, self.walker.heading, false, solved))
            .and_then(|j| j.target_cell);
        self.tile3_light(ahead, lines);
    }

    fn tile3_play(&mut self, name: &str) -> String {
        match self.drawn(name).map(|m| m.name) {
            Some(m) => {
                self.walker.start_special(vec![SpecialStep::Play(m, name.to_string())]);
                format!("{name} plays")
            }
            None => format!("{name} is not loaded; skipped"),
        }
    }

    /// Captures Connor's active `Tile3` state for save snapshots (`tile-puzzle.md`).
    pub fn snapshot_tile3(&self) -> Option<kq8_core::save_game::SavedTile3> {
        self.tile3.as_ref().map(|t| kq8_core::save_game::SavedTile3 {
            can_exit: t.can_exit,
            solved: t.solved,
            last_prime: t.primes.last_prime,
            in_order: t.primes.in_order,
            locked: t.primes.locked,
            pending_drop_24: t.primes.pending_drop_24,
        })
    }

    /// Restores Connor's `Tile3` state on loading a saved game without re-pushing
    /// `mlava.aud` or altering Connor's restored pose (`tile-puzzle.md`).
    pub fn restore_tile3(
        &mut self,
        place_of: &dyn Fn(&str) -> Option<[f32; 3]>,
        saved: &kq8_core::save_game::SavedTile3,
    ) -> String {
        let (grid, missing) = Tile3Grid::read(place_of);
        let found = 35 - missing.len();
        self.tile3 = Some(Tile3Run {
            grid,
            can_exit: saved.can_exit,
            solved: saved.solved,
            primes: PrimeTracker {
                last_prime: saved.last_prime,
                in_order: saved.in_order,
                locked: saved.locked,
                pending_drop_24: saved.pending_drop_24,
            },
            stage: Stage3::Keys,
            lit: None,
            remembered: 0,
        });
        let spot = self.tile3_where();
        let line = format!(
            "restored Tile3 state: {found} of 35 Barren tiles at {}; solved={}; can_exit={}; last_prime={}; in_order={}",
            show3(spot),
            saved.solved,
            saved.can_exit,
            saved.last_prime,
            saved.in_order,
        );
        self.log.detail(format!("connor restore: {line}"));
        line
    }

    fn tile3_light(&mut self, cell: Option<Cell3>, lines: &mut Vec<String>) {
        let Some(t) = self.tile3.as_mut() else { return };
        if t.lit != cell {
            lines.push(format!(
                "Tile3: lit tile {} -> {} (rule 45)",
                t.lit.map_or("none".into(), |c| c.to_string()),
                cell.map_or("none".into(), |c| c.to_string())
            ));
            t.lit = cell;
        }
    }
}

fn show3(w: Where3) -> String {
    match w {
        Where3::Spot(c) => c.to_string(),
        Where3::West => "west (100)".into(),
        Where3::East => "east (200)".into(),
        Where3::South => "south (300)".into(),
        Where3::North => "north (400)".into(),
    }
}
