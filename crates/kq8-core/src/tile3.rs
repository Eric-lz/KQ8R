//! Barren Region's lava tile puzzle (`Tile3` Connor state, Batch 5).
//! Rules from `docs/behaviour/tile-puzzle.md` rules 43–46 (Session A, traced).

/// 5 rows × 7 columns (`tile00`–`tile46`, rule 43).
pub const ROWS: i32 = 5;
pub const COLS: i32 = 7;

/// Spacing between adjacent tiles (`2,000` game units, rule 43).
pub const SPACING: f32 = 2_000.0;
/// Half-tile margin used for grid bounds (`1,000` game units, rule 43).
pub const MARGIN: f32 = 1_000.0;
/// `tile00`'s shipped position (`(86,640, 151,943, -700)`, rule 43).
pub const ORIGIN: [f32; 3] = [86_640.0, 151_943.0, -700.0];

/// South and north bridge exit targets (`tile-puzzle.md` rule 45).
pub const SOUTH_EXIT: [f32; 3] = [92_640.0, 144_000.0, 1_000.0];
pub const NORTH_EXIT: [f32; 3] = [92_640.0, 162_000.0, 1_000.0];

/// Exit scripts (`tiletps2.cs` / `tiletpn2.cs` `StartExit`, rule 45).
pub const SOUTH_EXIT_SCRIPT: &str = "tiletps2.cs";
pub const NORTH_EXIT_SCRIPT: &str = "tiletpn2.cs";

/// Map icon added when the prime puzzle is solved (`ba_Order.bmp` at `(155, 177)`, rule 46).
pub const SOLVED_MAP_ICON: &str = "ba_Order.bmp";
pub const SOLVED_MAP_POS: (i32, i32) = (155, 177);
/// Experience awarded on solving (`50,000`, rule 46).
pub const SOLVED_XP: i64 = 50_000;

/// One of the 35 cells of the 5 × 7 grid (`index = row * 10 + col`, rule 43).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell3 {
    pub row: i32,
    pub col: i32,
}

impl Cell3 {
    pub const fn new(row: i32, col: i32) -> Self {
        Self { row, col }
    }

    pub const fn index(self) -> i32 {
        self.row * 10 + self.col
    }

    pub fn is_valid(self) -> bool {
        (0..ROWS).contains(&self.row) && (0..COLS).contains(&self.col)
    }

    pub fn tile_name(self) -> String {
        format!("tile{}{}", self.row, self.col)
    }
}

impl std::fmt::Display for Cell3 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} (cell {})", self.tile_name(), self.index())
    }
}

/// Where Connor stands relative to the `Tile3` grid (`tile-puzzle.md` rule 43).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Where3 {
    Spot(Cell3),
    /// `x < minX` (`100`).
    West,
    /// `x > maxX` (`200`).
    East,
    /// `y < minY` (`300`, south bridge).
    South,
    /// `y > maxY` (`400`, north bridge).
    North,
}

impl Where3 {
    pub fn cell_code(self) -> i32 {
        match self {
            Where3::Spot(c) => c.index(),
            Where3::West => 100,
            Where3::East => 200,
            Where3::South => 300,
            Where3::North => 400,
        }
    }
}

/// All 35 lava-tile positions and the two bridge landing spots (`tile-puzzle.md` rule 43).
#[derive(Debug, Clone)]
pub struct Tile3Grid {
    spots: [[Option<[f32; 3]>; COLS as usize]; ROWS as usize],
    min_x: f32,
    max_x: f32,
    min_y: f32,
    max_y: f32,
    pub south_bridge: [f32; 3],
    pub north_bridge: [f32; 3],
}

impl Tile3Grid {
    /// Reads all 35 `tile<r><c>` positions from `place_of`, skipping any missing tiles
    /// ("Do not reproduce" rule 2/44: log instead of crashing).
    pub fn read(place_of: &dyn Fn(&str) -> Option<[f32; 3]>) -> (Self, Vec<String>) {
        let mut spots = [[None; COLS as usize]; ROWS as usize];
        let mut missing = Vec::new();
        for row in 0..ROWS {
            for col in 0..COLS {
                let c = Cell3::new(row, col);
                let name = c.tile_name();
                match place_of(&name) {
                    Some(p) => spots[row as usize][col as usize] = Some(p),
                    None => missing.push(name),
                }
            }
        }
        let fallback = |r: i32, c: i32| [ORIGIN[0] + c as f32 * SPACING, ORIGIN[1] + r as f32 * SPACING, ORIGIN[2]];
        let t00 = spots[0][0].unwrap_or_else(|| fallback(0, 0));
        let t46 = spots[4][6].unwrap_or_else(|| fallback(4, 6));
        let t03 = spots[0][3].unwrap_or_else(|| fallback(0, 3));
        let t43 = spots[4][3].unwrap_or_else(|| fallback(4, 3));
        let grid = Self {
            spots,
            min_x: t00[0] - MARGIN,
            max_x: t46[0] + MARGIN,
            min_y: t00[1] - MARGIN,
            max_y: t46[1] + MARGIN,
            south_bridge: [t03[0], t03[1] - SPACING, t03[2]],
            north_bridge: [t43[0], t43[1] + SPACING, t43[2]],
        };
        (grid, missing)
    }

    pub fn place(&self, c: Cell3) -> [f32; 3] {
        if c.is_valid() {
            if let Some(p) = self.spots[c.row as usize][c.col as usize] {
                return p;
            }
        }
        [ORIGIN[0] + c.col as f32 * SPACING, ORIGIN[1] + c.row as f32 * SPACING, ORIGIN[2]]
    }

    pub fn has_tile(&self, c: Cell3) -> bool {
        c.is_valid() && self.spots[c.row as usize][c.col as usize].is_some()
    }

    pub fn where_is(&self, x: f32, y: f32) -> Where3 {
        if x < self.min_x {
            Where3::West
        } else if x > self.max_x {
            Where3::East
        } else if y < self.min_y {
            Where3::South
        } else if y > self.max_y {
            Where3::North
        } else {
            let cell_w = (self.max_x - self.min_x) / COLS as f32;
            let cell_h = (self.max_y - self.min_y) / ROWS as f32;
            let col = (((x - self.min_x) / cell_w).trunc() as i32).clamp(0, COLS - 1);
            let row = (((y - self.min_y) / cell_h).trunc() as i32).clamp(0, ROWS - 1);
            Where3::Spot(Cell3::new(row, col))
        }
    }
}

/// Rule 45: whether `cell` is blocked for jumping.
pub fn is_blocked(cell: Cell3, solved: bool) -> bool {
    if !cell.is_valid() {
        return true;
    }
    if solved {
        cell.col != 3
    } else {
        cell.row == 4 && matches!(cell.col, 2 | 3 | 4)
    }
}

/// Chosen jump target in `Tile3` (`tile-puzzle.md` rule 45).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tile3Jump {
    pub target_pos: [f32; 3],
    pub target_cell: Option<Cell3>,
    pub straight: bool,
    pub exiting: bool,
}

/// Rule 45: chooses the unblocked neighbouring target (or bridge entry/exit) whose
/// direction from `spot` aligns best with Connor's facing (`back` = opposite).
pub fn jump_target(grid: &Tile3Grid, spot: Where3, heading: f32, back: bool, solved: bool) -> Option<Tile3Jump> {
    let aim = if back { heading + std::f32::consts::PI } else { heading };
    let facing = [aim.sin(), -aim.cos()];
    let (origin, mut candidates): ([f32; 3], Vec<Tile3Jump>) = match spot {
        Where3::South => {
            let mut list = Vec::new();
            for col in [2, 3, 4] {
                let c = Cell3::new(0, col);
                if !is_blocked(c, solved) {
                    list.push(Tile3Jump {
                        target_pos: grid.place(c),
                        target_cell: Some(c),
                        straight: col == 3,
                        exiting: false,
                    });
                }
            }
            list.push(Tile3Jump {
                target_pos: SOUTH_EXIT,
                target_cell: None,
                straight: true,
                exiting: true,
            });
            (grid.south_bridge, list)
        }
        Where3::North => {
            let mut list = Vec::new();
            let c = Cell3::new(4, 3);
            if !is_blocked(c, solved) {
                list.push(Tile3Jump {
                    target_pos: grid.place(c),
                    target_cell: Some(c),
                    straight: true,
                    exiting: false,
                });
            }
            list.push(Tile3Jump {
                target_pos: NORTH_EXIT,
                target_cell: None,
                straight: true,
                exiting: true,
            });
            (grid.north_bridge, list)
        }
        Where3::Spot(from) => {
            let mut list = Vec::new();
            for dr in -1..=1 {
                for dc in -1..=1 {
                    if dr == 0 && dc == 0 {
                        continue;
                    }
                    let to = Cell3::new(from.row + dr, from.col + dc);
                    if !to.is_valid() || is_blocked(to, solved) {
                        continue;
                    }
                    list.push(Tile3Jump {
                        target_pos: grid.place(to),
                        target_cell: Some(to),
                        straight: dr == 0 || dc == 0,
                        exiting: false,
                    });
                }
            }
            if from.row == 0 && matches!(from.col, 2 | 3 | 4) {
                list.push(Tile3Jump {
                    target_pos: grid.south_bridge,
                    target_cell: None,
                    straight: from.col == 3,
                    exiting: true,
                });
            }
            if solved && from.row == 4 {
                list.push(Tile3Jump {
                    target_pos: grid.north_bridge,
                    target_cell: None,
                    straight: from.col == 3,
                    exiting: true,
                });
            }
            (grid.place(from), list)
        }
        Where3::West | Where3::East => return None,
    };

    if candidates.is_empty() {
        return None;
    }

    let mut best: Option<(Tile3Jump, f32)> = None;
    for cand in candidates.drain(..) {
        let dx = cand.target_pos[0] - origin[0];
        let dy = cand.target_pos[1] - origin[1];
        let len = dx.hypot(dy);
        if len < 1e-4 {
            continue;
        }
        let cos = (dx * facing[0] + dy * facing[1]) / len;
        if best.is_none_or(|(_, b)| cos > b) {
            best = Some((cand, cos));
        }
    }
    best.map(|(j, _)| j)
}

/// Rule 45: `tilejump1`, `tilejump2`, `tilebackjump`, `tilebackjump2`.
pub fn jump_movement(straight: bool, back: bool) -> &'static str {
    match (back, straight) {
        (false, true) => "tilejump1",
        (false, false) => "tilejump2",
        (true, true) => "tilebackjump",
        (true, false) => "tilebackjump2",
    }
}

/// One of the 7 prime-number tiles (`tile-puzzle.md` rule 46).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrimeTile {
    pub cell: Cell3,
    pub prime: u8,
    pub required_prev: u8,
    pub sound: &'static str,
    pub bmp: &'static str,
}

/// Rule 46: `3 → 5 → 7 → 11 → 13 → 17 → 19`.
pub const PRIMES: [PrimeTile; 7] = [
    PrimeTile { cell: Cell3::new(1, 2), prime: 3, required_prev: 0, sound: "T3.aud", bmp: "lvtile03.bmp" },
    PrimeTile { cell: Cell3::new(4, 1), prime: 5, required_prev: 3, sound: "T5.aud", bmp: "lvtile05.bmp" },
    PrimeTile { cell: Cell3::new(3, 6), prime: 7, required_prev: 5, sound: "T7.aud", bmp: "lvtile07.bmp" },
    PrimeTile { cell: Cell3::new(0, 5), prime: 11, required_prev: 7, sound: "T11.aud", bmp: "lvtile11.bmp" },
    PrimeTile { cell: Cell3::new(2, 0), prime: 13, required_prev: 11, sound: "T13.aud", bmp: "lvtile13.bmp" },
    PrimeTile { cell: Cell3::new(4, 5), prime: 17, required_prev: 13, sound: "T17.aud", bmp: "lvtile17.bmp" },
    PrimeTile { cell: Cell3::new(2, 4), prime: 19, required_prev: 17, sound: "T19.aud", bmp: "lvtile19.bmp" },
];

/// Outcome of landing on a non-exiting cell in `Tile3` (`tile-puzzle.md` rule 46).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrimeLandOutcome {
    pub sound: Option<&'static str>,
    pub lock_tile: Option<(String, &'static str)>,
    pub drop_tile24: bool,
    pub solved: bool,
}

/// Tracks the prime sequence within a `Tile3` visit (`tile-puzzle.md` rule 46).
#[derive(Debug, Clone, Default)]
pub struct PrimeTracker {
    pub last_prime: u8,
    pub in_order: bool,
    pub locked: [bool; 7],
    pub pending_drop_24: bool,
}

impl PrimeTracker {
    pub fn on_land(&mut self, spot: Where3, solved_already: bool) -> PrimeLandOutcome {
        let mut out = PrimeLandOutcome {
            sound: None,
            lock_tile: None,
            drop_tile24: false,
            solved: false,
        };
        if solved_already {
            if self.pending_drop_24 && spot != Where3::Spot(Cell3::new(2, 4)) {
                self.pending_drop_24 = false;
                out.drop_tile24 = true;
            }
            return out;
        }
        let Where3::Spot(cell) = spot else {
            return out;
        };
        let Some((idx, p)) = PRIMES.iter().enumerate().find(|(_, pt)| pt.cell == cell) else {
            return out;
        };
        if !self.locked[idx] {
            self.locked[idx] = true;
            out.lock_tile = Some((p.cell.tile_name(), p.bmp));
        }
        if p.prime == 3 {
            self.in_order = true;
            self.last_prime = 3;
            out.sound = Some(p.sound);
        } else if self.in_order && self.last_prime == p.required_prev {
            self.last_prime = p.prime;
            out.sound = Some(p.sound);
            if p.prime == 19 {
                self.pending_drop_24 = true;
                out.solved = true;
            }
        } else {
            self.in_order = false;
            self.last_prime = p.prime;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_2, PI};

    fn full_grid() -> Tile3Grid {
        let (g, missing) = Tile3Grid::read(&|name| {
            let b = name.as_bytes();
            let r = (b[4] - b'0') as i32;
            let c = (b[5] - b'0') as i32;
            Some([ORIGIN[0] + c as f32 * SPACING, ORIGIN[1] + r as f32 * SPACING, ORIGIN[2]])
        });
        assert!(missing.is_empty());
        g
    }

    #[test]
    fn grid_bounds_and_blocked_cells_match_rule_43_and_45() {
        let g = full_grid();
        assert_eq!(g.south_bridge, [92_640.0, 149_943.0, -700.0]);
        assert_eq!(g.north_bridge, [92_640.0, 161_943.0, -700.0]);
        assert_eq!(g.where_is(86_640.0, 151_943.0), Where3::Spot(Cell3::new(0, 0)));
        assert_eq!(g.where_is(98_640.0, 159_943.0), Where3::Spot(Cell3::new(4, 6)));
        assert_eq!(g.where_is(92_640.0, 149_943.0), Where3::South);
        assert_eq!(g.where_is(92_640.0, 161_943.0), Where3::North);
        assert_eq!(g.where_is(85_639.0, 155_000.0), Where3::West);
        assert_eq!(g.where_is(99_641.0, 155_000.0), Where3::East);

        assert!(is_blocked(Cell3::new(4, 2), false));
        assert!(is_blocked(Cell3::new(4, 3), false));
        assert!(is_blocked(Cell3::new(4, 4), false));
        assert!(!is_blocked(Cell3::new(4, 1), false));

        assert!(!is_blocked(Cell3::new(4, 3), true));
        assert!(is_blocked(Cell3::new(4, 1), true));
        assert!(is_blocked(Cell3::new(2, 4), true));
    }

    #[test]
    fn jumps_respect_blocked_cells_and_bridge_exits() {
        let g = full_grid();
        // From south bridge facing north (pi): lands on tile03.
        let j = jump_target(&g, Where3::South, PI, false, false).unwrap();
        assert_eq!(j.target_cell, Some(Cell3::new(0, 3)));
        assert!(j.straight && !j.exiting);

        // From south bridge facing south (0): exits south.
        let j = jump_target(&g, Where3::South, 0.0, false, false).unwrap();
        assert_eq!(j.target_pos, SOUTH_EXIT);
        assert!(j.exiting);

        // From tile33 facing north when unsolved: tile42/43/44 blocked, picks sideways/diagonal unblocked (e.g. tile41 or tile34).
        let j = jump_target(&g, Where3::Spot(Cell3::new(3, 3)), PI, false, false).unwrap();
        assert!(!is_blocked(j.target_cell.unwrap(), false));

        // When solved, from tile43 facing north: exits onto north bridge.
        let j = jump_target(&g, Where3::Spot(Cell3::new(4, 3)), PI, false, true).unwrap();
        assert!(j.exiting);
        assert_eq!(j.target_pos, g.north_bridge);

        // When solved, from tile23 facing east (+x, pi/2): non-col-3 blocked, still picks col 3 neighbour (33 or 13).
        let j = jump_target(&g, Where3::Spot(Cell3::new(2, 3)), FRAC_PI_2, false, true).unwrap();
        if let Some(c) = j.target_cell {
            assert_eq!(c.col, 3);
        }
    }

    #[test]
    fn prime_sequence_tracks_order_restarts_and_drops_tile24() {
        let mut tracker = PrimeTracker::default();
        // Out of order prime 5 before 3: no sound, still locks once.
        let o = tracker.on_land(Where3::Spot(Cell3::new(4, 1)), false);
        assert_eq!(o.sound, None);
        assert_eq!(o.lock_tile, Some(("tile41".into(), "lvtile05.bmp")));
        assert!(!tracker.in_order);

        // Restart at prime 3 (tile12), then full sequence 3->5->7->11->13->17->19.
        let seq = [
            (Cell3::new(1, 2), "T3.aud", Some("lvtile03.bmp")),
            (Cell3::new(4, 1), "T5.aud", None), // already locked above
            (Cell3::new(3, 6), "T7.aud", Some("lvtile07.bmp")),
            (Cell3::new(0, 5), "T11.aud", Some("lvtile11.bmp")),
            (Cell3::new(2, 0), "T13.aud", Some("lvtile13.bmp")),
            (Cell3::new(4, 5), "T17.aud", Some("lvtile17.bmp")),
            (Cell3::new(2, 4), "T19.aud", Some("lvtile19.bmp")),
        ];
        for (idx, (cell, snd, bmp)) in seq.into_iter().enumerate() {
            let out = tracker.on_land(Where3::Spot(cell), false);
            assert_eq!(out.sound, Some(snd));
            assert_eq!(out.lock_tile.as_ref().map(|(_, b)| *b), bmp);
            assert_eq!(out.solved, idx == 6);
        }
        assert!(tracker.pending_drop_24);

        // Jumping onto tile23 while solved drops tile24 once.
        let leave24 = tracker.on_land(Where3::Spot(Cell3::new(2, 3)), true);
        assert!(leave24.drop_tile24);
        let next = tracker.on_land(Where3::Spot(Cell3::new(3, 3)), true);
        assert!(!next.drop_tile24);
    }
}
