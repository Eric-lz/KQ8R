//! Saved game world snapshot serialization and original chunk parsers
//! (`docs/behaviour/submenus.md` rules 10–11, M4 step 4g-4).
//!
//! Packs full cross-world and per-world viewer state (`Journey`, `KeptWorld`,
//! Connor's position/heading) into `kq8r_state.txt` inside `save<N>.vol`,
//! plus reads/formats the original text/binary chunks `WorldVar.cs` and
//! `GameState.kq`.

use std::collections::{BTreeMap, BTreeSet};

use kq8_data::magic_map::{MapIcon, MapKeys};

use crate::world::{KeptChestState, KeptDoorState, KeptState};
use crate::collide::Placement;
use crate::item::{ItemObject, Place};
use crate::journey::Journey;
use crate::magic_map::{ConnorMapMarks, View, START_VIEW};
use crate::potions::{Effect, Running};
use crate::stats::{ConnorStats, Stats};
use crate::weapons::WeaponMode;

const MAGIC_HEADER: &str = "KQ8R_SAVE_V1";

/// Saved camera state (`KQCamera.kq`, `savefile.md` rule 13, M4 step 4h-2).
#[derive(Debug, Clone, PartialEq)]
pub struct SavedCameraState {
    pub position: [f32; 3],
    pub heading: f32,
    pub view_tilt: f32,
    pub tilt: f32,
    pub roll: f32,
    pub following: bool,
    pub follow_object: Option<String>,
    pub range: (f32, f32),
    pub mode_fixed: bool,
    pub first_person: bool,
    pub can_change_fp_mode: bool,
    pub hold: bool,
    pub offset: [f32; 3],
    pub con_head_height: f32,
    pub cam_height1: f32,
    pub cam_height2: f32,
    pub follow_height: f32,
}

impl SavedCameraState {
    pub const DEFAULT_CON_HEAD_HEIGHT: f32 = 1400.0;
    pub const DEFAULT_CAM_HEIGHT1: f32 = 1400.0;
    pub const DEFAULT_CAM_HEIGHT2: f32 = 2800.0;
    pub const DEFAULT_FOLLOW_HEIGHT: f32 = 1400.0;
}

/// Runtime state of a Barren `KQLavaTile` (`tile-puzzle.md` rule 42).
#[derive(Debug, Clone, PartialEq)]
pub struct SavedLavaTile {
    pub name: String,
    pub mode: i32,
    pub active_count: i32,
    pub force_down: bool,
    pub use_alt_anim: bool,
    pub reversing: bool,
    pub hidden: bool,
    pub speed: f32,
    pub bmp: Option<String>,
    pub movement: String,
    pub phase: f32,
    pub placement: Placement,
}

/// Runtime state of an IceWorld `KQDragonHead` (`fighting.md` 7c).
#[derive(Debug, Clone, PartialEq)]
pub struct SavedDragonHead {
    pub name: String,
    pub health: i64,
    pub dying: bool,
    pub cauterized: bool,
    pub cut_pending: bool,
    pub regrow_at: Option<f64>,
    pub rebirthing: bool,
    pub movement: String,
    pub phase: f32,
}

/// Runtime state of Connor's `Tile3` lava prime puzzle (`tile-puzzle.md` rules 43–46).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedTile3 {
    pub can_exit: bool,
    pub solved: bool,
    pub last_prime: u8,
    pub in_order: bool,
    pub locked: [bool; 7],
    pub pending_drop_24: bool,
}

/// Serializable snapshot of a visited world (`world_build::KeptWorld`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KeptWorldSnapshot {
    pub vars: Vec<(String, String)>,
    pub gone: BTreeSet<String>,
    pub came_in: Vec<String>,
    pub states: Vec<KeptState>,
    pub doors: Vec<KeptDoorState>,
    pub chests: Vec<KeptChestState>,
    pub world_items: Option<Vec<ItemObject>>,
    pub music_stack: Option<Vec<String>>,
    pub current_time: Option<f64>,
    pub pending_events: Vec<String>,
    pub present_objects: Option<BTreeSet<String>>,
    pub rusted_rivers: Vec<String>,
    pub alt_lightmaps: BTreeMap<String, bool>,
    pub corpses: Vec<crate::fight::Corpse>,
    pub lava_tiles: Vec<SavedLavaTile>,
    pub dragon_heads: Vec<SavedDragonHead>,
    pub dragon_cauterize_spoken: bool,
    pub dragon_regrow_spoken: bool,
    /// Saved/pending visitor names per trap (`KQTrap::trappedObject`, `savefile.md` rule 30, `Q213`).
    pub trap_visitors: Vec<(String, Vec<String>)>,
    /// Saved `KQTrap::colliderMask` overrides (`savefile.md` rule 30).
    pub trap_masks: Vec<(String, u32)>,
    /// Runtime `KQObject::collisionType` overrides on characters and static clickables.
    pub collision_overrides: BTreeMap<String, u32>,
    /// Runtime `KQMonster::setHome` overrides.
    pub custom_homes: BTreeMap<String, [f32; 3]>,
    /// Runtime `KQObject::setHidden` overrides on placed objects (incl. plain static).
    pub plain_hidden: BTreeMap<String, bool>,
    /// Moved placements of pushed non-animated boxes (e.g. Dead City `girlbx.02`).
    pub pushed_places: BTreeMap<String, Placement>,
    /// Runtime `KQObject::setAccepts` overrides.
    pub accepts_overrides: BTreeMap<String, crate::item::Accepts>,
    /// Changed HP of live non-`KQDragonHead` characters and `world.stats` objects.
    pub saved_health: BTreeMap<String, i64>,
    /// Runtime `KQObject::changeBmp` texture swaps.
    pub bmp_swaps: BTreeMap<String, Vec<(String, String)>>,
    /// Runtime `KQObject::dither` overrides (including `0`).
    pub dither_overrides: BTreeMap<String, u8>,
    /// Runtime `makeTranslucent` overrides on live `AnimObject`s and Connor.
    pub translucency_overrides: BTreeMap<String, f32>,
    /// Runtime `setUseGravity` / `setMonUseGravity` overrides on characters.
    pub gravity_overrides: BTreeMap<String, bool>,
    /// Runtime `setCanTurn` (`no_turn`) overrides on characters.
    pub no_turn_overrides: BTreeMap<String, bool>,
    /// Lower-case character names whose `AlarmMsg`…`AlarmEnd` line was already spoken.
    pub alarm_spoken: BTreeSet<String>,
    /// Lower-case character names with `mustFlee` set (`fighting.md` rules 22.5, 37).
    pub must_flee: BTreeSet<String>,
    /// Runtime `KQSwampTile` states (`(name, revealed, last_touch)`).
    pub swamp_tiles: Vec<(String, bool, Option<f64>)>,
    /// Runtime `setHaze` distance if changed from the world's initial haze distance.
    pub saved_haze: Option<f32>,
    /// `getEndLoop` listeners (lower-case source -> target).
    pub end_loop_listeners: BTreeMap<String, String>,
    /// `KQMonster::stateChangeNotify` listeners (lower-case issuer -> recipients).
    pub notify_listeners: BTreeMap<String, Vec<String>>,
    /// Runtime `makeActive <name> 0|1` overrides.
    pub make_active_overrides: BTreeMap<String, bool>,
    /// Runtime `KQObject::setGroupsActive3D <name> <flags>` overrides.
    pub groups_near_overrides: BTreeMap<String, u32>,
    /// Runtime `KQObject::setGroupsActive3DFar <name> <flags>` overrides.
    pub groups_far_overrides: BTreeMap<String, u32>,
}

/// Complete saved-game snapshot stored in `kq8r_state.txt` inside `save<N>.vol`.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedWorldSnapshot {
    pub world: String,
    pub connor_at: Option<[f32; 3]>,
    pub connor_pos: Option<([f32; 3], f32)>,
    pub connor_anim: Option<(String, f32)>,
    pub camera: Option<SavedCameraState>,
    pub rope: Option<crate::rope::Rope>,
    pub rope_climb: Option<crate::rope::Climb>,
    pub active_talk: Vec<crate::talk::SavedTalkQueue>,
    pub tile3: Option<SavedTile3>,
    pub journey: Journey,
    pub kept_worlds: BTreeMap<String, KeptWorldSnapshot>,
}

/// Formats world script variables in `WorldVar.cs` syntax (`set <k> <v>\r\n`).
pub fn format_world_var_cs(vars: &[(String, String)]) -> String {
    let mut out = String::new();
    for (k, v) in vars {
        out.push_str(&format!("set {k} {v}\r\n"));
    }
    out
}

/// Parses `set <k> <v>` lines from `WorldVar.cs` (`submenus.md` rule 10).
pub fn parse_world_var_cs(bytes: &[u8]) -> Vec<(String, String)> {
    let text = String::from_utf8_lossy(bytes);
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("//") || line.starts_with('#') {
            continue;
        }
        let rest = if let Some(s) = line.strip_prefix("set ") {
            s
        } else if let Some(s) = line.strip_prefix("SET ") {
            s
        } else {
            continue;
        };
        let rest = rest.trim_start();
        let mut parts = rest.splitn(2, char::is_whitespace);
        let Some(k) = parts.next().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let v = parts.next().map_or("", str::trim).to_string();
        out.push((k.to_string(), v));
    }
    out
}

/// Parses `(nextNoName, difficultyFactor)` from either KQ8R's text `GameState.kq`
/// or an original binary `PERS` `KQGameState` blob (trailing 8 bytes).
pub fn parse_game_state_kq(bytes: &[u8]) -> Option<(usize, f32)> {
    if !bytes.starts_with(b"PERS") {
        let text = String::from_utf8_lossy(bytes);
        let mut next_no_name = None;
        let mut factor = None;
        for raw in text.lines() {
            let line = raw.trim();
            if let Some(v) = line.strip_prefix("nextNoName=") {
                next_no_name = v.trim().parse::<usize>().ok();
            } else if let Some(v) = line.strip_prefix("difficultyFactor=") {
                factor = v.trim().parse::<f32>().ok();
            }
        }
        if let (Some(n), Some(f)) = (next_no_name, factor) {
            return Some((n, f));
        }
    }
    if bytes.starts_with(b"PERS") && bytes.len() >= 8 {
        let n = u32::from_le_bytes(bytes[bytes.len() - 8..bytes.len() - 4].try_into().ok()?) as usize;
        let f = f32::from_le_bytes(bytes[bytes.len() - 4..].try_into().ok()?);
        if f.is_finite() && (0.5..=2.0).contains(&f) {
            return Some((n, f));
        }
    }
    None
}

pub(crate) fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(ch),
        }
    }
    out
}

pub(crate) fn unesc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

pub(crate) fn fmt_opt_str(v: &Option<String>) -> String {
    match v {
        Some(s) => format!("S:{}", esc(s)),
        None => "-".into(),
    }
}

pub(crate) fn parse_opt_str(s: &str) -> Option<String> {
    s.strip_prefix("S:").map(unesc)
}

pub(crate) fn format_kw_trap_line(world: &str, trap_name: &str, visitors: &[String]) -> String {
    let joined: Vec<String> = visitors.iter().map(|v| esc(v)).collect();
    format!("kw_trap\t{}\t{}\t{}\n", esc(world), esc(trap_name), joined.join(","))
}

pub(crate) fn parse_kw_trap_visitors(raw: &str) -> Vec<String> {
    if raw.is_empty() {
        Vec::new()
    } else {
        raw.split(',')
            .map(unesc)
            .filter(|s| !s.is_empty())
            .collect()
    }
}

pub(crate) fn fmt_f32_slice(vals: &[f32]) -> String {
    vals.iter().map(|v| v.to_bits().to_string()).collect::<Vec<_>>().join(",")
}

pub(crate) fn parse_f32_hex_or_dec<const N: usize>(s: &str) -> Result<[f32; N], String> {
    let parts: Vec<&str> = s.split(',').collect();
    if parts.len() != N {
        return Err(format!("expected {N} floats, got {}", parts.len()));
    }
    let mut out = [0.0f32; N];
    for (slot, p) in out.iter_mut().zip(parts) {
        if let Ok(bits) = p.parse::<u32>() {
            *slot = f32::from_bits(bits);
        } else {
            *slot = p.parse::<f32>().map_err(|_| format!("bad float {p}"))?;
        }
    }
    Ok(out)
}

fn fmt_place(place: &Place) -> String {
    match place {
        Place::Carried(who) => format!("C:{}", esc(who)),
        Place::World { position, angles } => {
            format!("W:{}:{}", fmt_f32_slice(position), fmt_f32_slice(angles))
        }
        Place::Gone => "G".into(),
    }
}

fn parse_place(s: &str) -> Result<Place, String> {
    if s == "G" {
        return Ok(Place::Gone);
    }
    if let Some(who) = s.strip_prefix("C:") {
        return Ok(Place::Carried(unesc(who)));
    }
    if let Some(rest) = s.strip_prefix("W:") {
        let (pos_s, ang_s) = rest.split_once(':').ok_or("bad World place")?;
        return Ok(Place::World {
            position: parse_f32_hex_or_dec::<3>(pos_s)?,
            angles: parse_f32_hex_or_dec::<3>(ang_s)?,
        });
    }
    Err(format!("bad place {s}"))
}

impl SavedWorldSnapshot {
    /// Serializes this snapshot into `KQ8R_SAVE_V1` text for `kq8r_state.txt`.
    pub fn format_kq8r_state(&self) -> String {
        let mut out = String::new();
        out.push_str(MAGIC_HEADER);
        out.push('\n');
        out.push_str(&format!("world\t{}\n", esc(&self.world)));
        if let Some([x, y, h]) = self.connor_at {
            out.push_str(&format!("connor_at\t{}\t{}\t{}\n", x.to_bits(), y.to_bits(), h.to_bits()));
        }
        if let Some(([x, y, z], h)) = self.connor_pos {
            out.push_str(&format!(
                "connor_pos\t{}\t{}\t{}\t{}\n",
                x.to_bits(),
                y.to_bits(),
                z.to_bits(),
                h.to_bits()
            ));
        }
        if let Some((anim, phase)) = &self.connor_anim {
            out.push_str(&format!("connor_anim\t{}\t{}\n", esc(anim), phase.to_bits()));
        }
        if let Some(cam) = &self.camera {
            out.push_str(&format!(
                "camera\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                fmt_f32_slice(&cam.position),
                cam.heading.to_bits(),
                cam.view_tilt.to_bits(),
                cam.tilt.to_bits(),
                cam.roll.to_bits(),
                u8::from(cam.following),
                fmt_opt_str(&cam.follow_object),
                cam.range.0.to_bits(),
                cam.range.1.to_bits(),
                u8::from(cam.mode_fixed),
                u8::from(cam.first_person),
                u8::from(cam.hold),
                fmt_f32_slice(&cam.offset),
                0u8,
                cam.con_head_height.to_bits(),
                cam.cam_height1.to_bits(),
                cam.cam_height2.to_bits(),
                cam.follow_height.to_bits(),
                u8::from(cam.can_change_fp_mode),
            ));
        }

        let j = &self.journey;
        out.push_str(&format!(
            "journey\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            esc(&j.from),
            j.combat_level.to_bits(),
            j.next_no_name,
            u8::from(j.in_temple4),
            j.immunities,
            j.not_starting_help,
            j.tip_bits,
            u8::from(j.god_mode),
            u8::from(j.ai_off),
            u8::from(j.allow_shadows),
            u8::from(j.last_away_ranged),
            j.weapon_mode.number(),
            u8::from(j.kill_tip),
            u8::from(j.connor_tips[0]),
            u8::from(j.connor_tips[1]),
            j.shoot_offset[0].to_bits(),
            j.shoot_offset[1].to_bits(),
            j.shoot_offset[2].to_bits(),
        ));
        if let Some(raw_wf) = j.raw_world_flags {
            out.push_str(&format!("raw_world_flags\t{raw_wf}\n"));
        }
        if j.first_kill_remark {
            out.push_str("first_kill_remark\t1\n");
        }
        if j.solved_tile3 {
            out.push_str("solved_tile3\t1\n");
        }
        for sq in &self.active_talk {
            for line in &sq.lines {
                out.push_str(&format!(
                    "talk_line\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                    esc(&sq.issuer),
                    line.tuple.file,
                    line.tuple.noun,
                    line.tuple.verb,
                    line.tuple.case,
                    line.tuple.seq,
                    line.first.seq,
                    u8::from(line.last),
                    u8::from(line.nofade),
                ));
            }
        }
        if let Some(h) = &j.hand {
            out.push_str(&format!("hand\t{}\n", esc(h)));
        }
        if let Some(w) = &j.weapon_ready {
            out.push_str(&format!("weapon_ready\t{}\n", esc(w)));
        }
        if let Some(p) = &j.projectile {
            out.push_str(&format!("projectile\t{}\n", esc(p)));
        }
        if let Some(s) = &j.stats {
            out.push_str(&format!(
                "stats\t{}\t{}\t{}\t{}\t{}\t{}\n",
                s.level, s.stats.0[0], s.stats.0[1], s.stats.0[2], s.stats.0[3], s.stats.0[4]
            ));
        }
        out.push_str(&format!(
            "map_view\t{}\t{}\t{}\t{}\n",
            j.map_view.left.to_bits(),
            j.map_view.top.to_bits(),
            j.map_view.right.to_bits(),
            j.map_view.bottom.to_bits(),
        ));
        let vis: Vec<&str> = j.map_marks.visited.iter().map(|&b| if b { "1" } else { "0" }).collect();
        let tel: Vec<&str> = j.map_marks.teleport_earned.iter().map(|&b| if b { "1" } else { "0" }).collect();
        out.push_str(&format!(
            "map_marks\t{}\t{}\t{}\n",
            vis.join(","),
            tel.join(","),
            u8::from(j.map_marks.sage_gnome)
        ));

        for item in &j.items {
            out.push_str(&format!(
                "item\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                esc(&item.name),
                esc(&item.kind),
                item.quantity,
                item.third,
                fmt_place(&item.place),
                u8::from(item.hidden),
                fmt_opt_str(&item.script),
                u8::from(item.do_not_point_at),
                item.added,
            ));
        }
        for (r, until) in &j.potions {
            let place_s = r.place.map_or_else(|| "-".into(), |p| p.to_string());
            out.push_str(&format!(
                "potion\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                esc(&r.item),
                esc(&r.kind),
                r.duration,
                r.left,
                r.next_tick,
                place_s,
                r.added,
                until,
            ));
        }
        for (secs, amt, kind) in &j.pickup_experience {
            out.push_str(&format!("pickup_exp\t{}\t{}\t{}\n", secs.to_bits(), amt, esc(kind)));
        }
        for (k, &v) in &j.flags {
            out.push_str(&format!("flag\t{}\t{}\n", esc(k), u8::from(v)));
        }
        for (k, v) in &j.vars {
            out.push_str(&format!("jvar\t{}\t{}\n", esc(k), esc(v)));
        }
        for (&idx, (file, mk, note)) in &j.other_maps {
            let fog_r = mk.fog_radius.map_or_else(|| "-".into(), |f| f.to_bits().to_string());
            let mname = mk.map_name.map_or_else(|| "-".into(), |n| n.to_string());
            let runs_s: Vec<String> = mk.runs.iter().map(i64::to_string).collect();
            out.push_str(&format!(
                "omap\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                idx,
                esc(file),
                esc(note),
                esc(&mk.name),
                mk.north.to_bits(),
                mk.south.to_bits(),
                mk.east.to_bits(),
                mk.west.to_bits(),
                u8::from(mk.use_fog),
                fog_r,
                u8::from(mk.hold_map_loc),
                u8::from(mk.is_active),
                esc(&mk.blank_map),
                esc(&mk.full_map),
                esc(&mk.arrow_pba),
                mname,
                u8::from(mk.earned_teleport),
                fmt_opt_str(&mk.teleport_script),
                fmt_opt_str(&mk.teleport_portal),
                runs_s.join(","),
            ));
            for ic in &mk.icons {
                out.push_str(&format!(
                    "omap_icon\t{}\t{}\t{}\t{}\t{}\n",
                    idx,
                    esc(&ic.picture),
                    esc(&ic.file),
                    ic.x,
                    ic.y,
                ));
            }
        }

        for (wname, kw) in &self.kept_worlds {
            // Exhaustive guard (no `..`): adding a field to `KeptWorldSnapshot`
            // fails to compile here until it is serialized in `kq8r_state.txt`.
            let KeptWorldSnapshot {
                vars: _,
                gone: _,
                came_in: _,
                states: _,
                doors: _,
                chests: _,
                world_items: _,
                music_stack: _,
                current_time: _,
                pending_events: _,
                present_objects: _,
                rusted_rivers: _,
                alt_lightmaps: _,
                corpses: _,
                lava_tiles: _,
                dragon_heads: _,
                dragon_cauterize_spoken: _,
                dragon_regrow_spoken: _,
                trap_visitors: _,
                trap_masks: _,
                collision_overrides: _,
                custom_homes: _,
                plain_hidden: _,
                pushed_places: _,
                accepts_overrides: _,
                saved_health: _,
                bmp_swaps: _,
                dither_overrides: _,
                translucency_overrides: _,
                gravity_overrides: _,
                no_turn_overrides: _,
                alarm_spoken: _,
                must_flee: _,
                swamp_tiles: _,
                saved_haze: _,
                end_loop_listeners: _,
                notify_listeners: _,
                make_active_overrides: _,
                groups_near_overrides: _,
                groups_far_overrides: _,
            } = kw;
            out.push_str(&format!("kw\t{}\n", esc(wname)));
            for (k, v) in &kw.vars {
                out.push_str(&format!("kw_var\t{}\t{}\t{}\n", esc(wname), esc(k), esc(v)));
            }
            for g in &kw.gone {
                out.push_str(&format!("kw_gone\t{}\t{}\n", esc(wname), esc(g)));
            }
            for c in &kw.came_in {
                out.push_str(&format!("kw_came\t{}\t{}\n", esc(wname), esc(c)));
            }
            for r in &kw.rusted_rivers {
                out.push_str(&format!("kw_river\t{}\t{}\n", esc(wname), esc(r)));
            }
            for (a, &v) in &kw.alt_lightmaps {
                out.push_str(&format!("kw_alt\t{}\t{}\t{}\n", esc(wname), esc(a), u8::from(v)));
            }
            for (k, &v) in &kw.collision_overrides {
                out.push_str(&format!("kw_col\t{}\t{}\t{}\n", esc(wname), esc(k), v));
            }
            for (k, pos) in &kw.custom_homes {
                out.push_str(&format!("kw_home\t{}\t{}\t{}\n", esc(wname), esc(k), fmt_f32_slice(pos)));
            }
            for (k, &v) in &kw.plain_hidden {
                out.push_str(&format!("kw_hidden\t{}\t{}\t{}\n", esc(wname), esc(k), u8::from(v)));
            }
            for (k, pl) in &kw.pushed_places {
                let rot_flat: Vec<f32> = pl.rotation.iter().flatten().copied().collect();
                out.push_str(&format!(
                    "kw_pushed\t{}\t{}\t{}\t{}\n",
                    esc(wname),
                    esc(k),
                    fmt_f32_slice(&pl.position),
                    fmt_f32_slice(&rot_flat),
                ));
            }
            for (k, acc) in &kw.accepts_overrides {
                out.push_str(&format!("kw_accepts\t{}\t{}\t{}", esc(wname), esc(k), u8::from(acc.all)));
                for t in &acc.types {
                    out.push('\t');
                    out.push_str(&esc(t));
                }
                out.push('\n');
            }
            for (k, &hp) in &kw.saved_health {
                out.push_str(&format!("kw_hp\t{}\t{}\t{}\n", esc(wname), esc(k), hp));
            }
            for (k, pairs) in &kw.bmp_swaps {
                if !pairs.is_empty() {
                    out.push_str(&format!("kw_bmp\t{}\t{}", esc(wname), esc(k)));
                    for (old, new) in pairs {
                        out.push('\t');
                        out.push_str(&esc(old));
                        out.push('\t');
                        out.push_str(&esc(new));
                    }
                    out.push('\n');
                }
            }
            for (k, &mode) in &kw.dither_overrides {
                out.push_str(&format!("kw_dither\t{}\t{}\t{}\n", esc(wname), esc(k), mode));
            }
            for (k, &n) in &kw.translucency_overrides {
                out.push_str(&format!("kw_trans\t{}\t{}\t{}\n", esc(wname), esc(k), n.to_bits()));
            }
            for (k, &on) in &kw.gravity_overrides {
                out.push_str(&format!("kw_grav\t{}\t{}\t{}\n", esc(wname), esc(k), u8::from(on)));
            }
            for (k, &nt) in &kw.no_turn_overrides {
                out.push_str(&format!("kw_noturn\t{}\t{}\t{}\n", esc(wname), esc(k), u8::from(nt)));
            }
            for name in &kw.alarm_spoken {
                out.push_str(&format!("kw_alarm_spoken\t{}\t{}\n", esc(wname), esc(name)));
            }
            for name in &kw.must_flee {
                out.push_str(&format!("kw_must_flee\t{}\t{}\n", esc(wname), esc(name)));
            }
            for (name, revealed, last_touch) in &kw.swamp_tiles {
                let touch_s = last_touch.map_or_else(|| "-".into(), |t| t.to_bits().to_string());
                out.push_str(&format!(
                    "kw_swamp\t{}\t{}\t{}\t{}\n",
                    esc(wname),
                    esc(name),
                    u8::from(*revealed),
                    touch_s
                ));
            }
            if let Some(haze) = kw.saved_haze {
                out.push_str(&format!("kw_haze\t{}\t{}\n", esc(wname), haze.to_bits()));
            }
            for (from, to) in &kw.end_loop_listeners {
                out.push_str(&format!("kw_endloop\t{}\t{}\t{}\n", esc(wname), esc(from), esc(to)));
            }
            for (issuer, recipients) in &kw.notify_listeners {
                if !recipients.is_empty() {
                    out.push_str(&format!("kw_notify\t{}\t{}", esc(wname), esc(issuer)));
                    for r in recipients {
                        out.push('\t');
                        out.push_str(&esc(r));
                    }
                    out.push('\n');
                }
            }
            for (k, &on) in &kw.make_active_overrides {
                out.push_str(&format!("kw_active\t{}\t{}\t{}\n", esc(wname), esc(k), u8::from(on)));
            }
            for (k, &flags) in &kw.groups_near_overrides {
                out.push_str(&format!("kw_gnear\t{}\t{}\t{}\n", esc(wname), esc(k), flags));
            }
            for (k, &flags) in &kw.groups_far_overrides {
                out.push_str(&format!("kw_gfar\t{}\t{}\t{}\n", esc(wname), esc(k), flags));
            }
            for st in &kw.states {
                let rot_flat: Vec<f32> = st.placement.rotation.iter().flatten().copied().collect();
                let col_s = st.collision_type.map_or_else(|| "-".into(), |c| c.to_string());
                let hidden_s = match st.hidden {
                    Some(true) => "1",
                    Some(false) => "0",
                    None => "-",
                };
                let dying_s = if st.dying { "1" } else { "0" };
                out.push_str(&format!(
                    "kw_state\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                    esc(wname),
                    esc(&st.name),
                    esc(&st.movement),
                    st.phase.to_bits(),
                    fmt_opt_str(&st.waiting),
                    fmt_f32_slice(&st.placement.position),
                    fmt_f32_slice(&rot_flat),
                    col_s,
                    hidden_s,
                    dying_s,
                    fmt_opt_str(&st.anim_file),
                ));
            }
            for d in &kw.doors {
                let rot_flat: Vec<f32> = d.placement.rotation.iter().flatten().copied().collect();
                out.push_str(&format!(
                    "kw_door\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                    esc(wname),
                    esc(&d.name),
                    d.state.to_pers(),
                    esc(&d.movement),
                    d.phase.to_bits(),
                    fmt_opt_str(&d.waiting),
                    fmt_f32_slice(&d.placement.position),
                    fmt_f32_slice(&rot_flat),
                    d.collision_type,
                ));
            }
            for c in &kw.chests {
                let rot_flat: Vec<f32> = c.placement.rotation.iter().flatten().copied().collect();
                out.push_str(&format!(
                    "kw_chest\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                    esc(wname),
                    esc(&c.name),
                    c.state.to_pers(),
                    fmt_opt_str(&c.remembered),
                    esc(&c.movement),
                    c.phase.to_bits(),
                    fmt_opt_str(&c.waiting),
                    fmt_f32_slice(&c.placement.position),
                    fmt_f32_slice(&rot_flat),
                    u8::from(c.hidden),
                    c.collision_type,
                ));
            }
            if let Some(items) = &kw.world_items {
                out.push_str(&format!("kw_witems_present\t{}\n", esc(wname)));
                for item in items {
                    out.push_str(&format!(
                        "kw_witem\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                        esc(wname),
                        esc(&item.name),
                        esc(&item.kind),
                        item.quantity,
                        item.third,
                        fmt_place(&item.place),
                        u8::from(item.hidden),
                        fmt_opt_str(&item.script),
                        u8::from(item.do_not_point_at),
                        item.added,
                    ));
                }
            }
            if let Some(stack) = &kw.music_stack {
                let joined: Vec<String> = stack.iter().map(|s| esc(s)).collect();
                out.push_str(&format!("kw_music\t{}\t{}\n", esc(wname), joined.join(",")));
            }
            if let Some(t) = kw.current_time {
                out.push_str(&format!("kw_time\t{}\t{}\n", esc(wname), t.to_bits()));
            }
            for ev in &kw.pending_events {
                out.push_str(&format!("kw_event\t{}\t{}\n", esc(wname), esc(ev)));
            }
            for c in &kw.corpses {
                let rot_flat: Vec<f32> = c.rotation.iter().flatten().copied().collect();
                out.push_str(&format!(
                    "kw_corpse\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                    esc(wname),
                    esc(&c.name),
                    esc(&c.shape),
                    fmt_f32_slice(&c.position),
                    fmt_f32_slice(&rot_flat),
                    u8::from(c.loaded),
                    u8::from(c.solid),
                ));
            }
            for (trap_name, visitors) in &kw.trap_visitors {
                if !visitors.is_empty() {
                    out.push_str(&format_kw_trap_line(wname, trap_name, visitors));
                }
            }
            for (trap_name, mask) in &kw.trap_masks {
                out.push_str(&format!("kw_trap_mask\t{}\t{}\t{mask}\n", esc(wname), esc(trap_name)));
            }
        }
        out
    }

    /// Parses `kq8r_state.txt` produced by `format_kq8r_state`.
    pub fn parse_kq8r_state(bytes: &[u8]) -> Result<Self, String> {
        let text = std::str::from_utf8(bytes).map_err(|_| "kq8r_state.txt is not UTF-8")?;
        let mut lines = text.lines();
        let Some(first) = lines.next().map(str::trim) else {
            return Err("empty kq8r_state.txt".into());
        };
        if first != MAGIC_HEADER {
            return Err(format!("unexpected header '{first}'"));
        }

        let parse_f32_bits = |s: &str| -> Result<f32, String> {
            s.parse::<u32>()
                .map(f32::from_bits)
                .map_err(|_| format!("bad f32 bits '{s}'"))
        };
        let parse_f64_bits = |s: &str| -> Result<f64, String> {
            s.parse::<u64>()
                .map(f64::from_bits)
                .map_err(|_| format!("bad f64 bits '{s}'"))
        };
        let parse_bool = |s: &str| -> bool { s == "1" || s.eq_ignore_ascii_case("true") };

        let mut world = String::new();
        let mut connor_at: Option<[f32; 3]> = None;
        let mut connor_pos: Option<([f32; 3], f32)> = None;
        let mut connor_anim: Option<(String, f32)> = None;
        let mut camera: Option<SavedCameraState> = None;
        let mut active_talk: Vec<crate::talk::SavedTalkQueue> = Vec::new();
        let mut journey = Journey {
            from: String::new(),
            stats: None,
            items: Vec::new(),
            hand: None,
            weapon_ready: None,
            weapon_mode: WeaponMode::None,
            last_away_ranged: false,
            projectile: None,
            shoot_offset: [0.0; 3],
            potions: Vec::new(),
            pickup_experience: Vec::new(),
            flags: BTreeMap::new(),
            in_temple4: false,
            solved_tile3: false,
            saved_this_session: false,
            immunities: 0,
            raw_world_flags: None,
            map_marks: ConnorMapMarks::default(),
            map_view: START_VIEW,
            other_maps: BTreeMap::new(),
            combat_level: 1.0,
            next_no_name: 1,
            helps_asked: BTreeSet::new(),
            connor_tips: [false; 2],
            kill_tip: false,
            first_kill_remark: false,
            not_starting_help: 0,
            tip_bits: 0,
            god_mode: false,
            ai_off: false,
            allow_shadows: true,
            vars: Vec::new(),
        };
        let mut kept_worlds: BTreeMap<String, KeptWorldSnapshot> = BTreeMap::new();

        for raw in lines {
            if raw.trim().is_empty() {
                continue;
            }
            let f: Vec<&str> = raw.split('\t').collect();
            match f[0] {
                "world" if f.len() >= 2 => world = unesc(f[1]),
                "connor_at" if f.len() >= 4 => {
                    connor_at = Some([
                        parse_f32_bits(f[1])?,
                        parse_f32_bits(f[2])?,
                        parse_f32_bits(f[3])?,
                    ]);
                }
                "connor_pos" if f.len() >= 5 => {
                    connor_pos = Some((
                        [
                            parse_f32_bits(f[1])?,
                            parse_f32_bits(f[2])?,
                            parse_f32_bits(f[3])?,
                        ],
                        parse_f32_bits(f[4])?,
                    ));
                }
                "connor_anim" if f.len() >= 3 => {
                    connor_anim = Some((unesc(f[1]), parse_f32_bits(f[2])?));
                }
                "camera" if f.len() >= 14 => {
                    let (con_head_height, cam_height1, cam_height2, follow_height) = if f.len() >= 19 {
                        (
                            parse_f32_bits(f[15])?,
                            parse_f32_bits(f[16])?,
                            parse_f32_bits(f[17])?,
                            parse_f32_bits(f[18])?,
                        )
                    } else {
                        (
                            SavedCameraState::DEFAULT_CON_HEAD_HEIGHT,
                            SavedCameraState::DEFAULT_CAM_HEIGHT1,
                            SavedCameraState::DEFAULT_CAM_HEIGHT2,
                            SavedCameraState::DEFAULT_FOLLOW_HEIGHT,
                        )
                    };
                    camera = Some(SavedCameraState {
                        position: parse_f32_hex_or_dec::<3>(f[1])?,
                        heading: parse_f32_bits(f[2])?,
                        view_tilt: parse_f32_bits(f[3])?,
                        tilt: parse_f32_bits(f[4])?,
                        roll: parse_f32_bits(f[5])?,
                        following: parse_bool(f[6]),
                        follow_object: parse_opt_str(f[7]),
                        range: (parse_f32_bits(f[8])?, parse_f32_bits(f[9])?),
                        mode_fixed: parse_bool(f[10]),
                        first_person: parse_bool(f[11]),
                        can_change_fp_mode: f.get(19).map_or(true, |s| parse_bool(s)),
                        hold: parse_bool(f[12]),
                        offset: parse_f32_hex_or_dec::<3>(f[13])?,
                        con_head_height,
                        cam_height1,
                        cam_height2,
                        follow_height,
                    });
                }
                "journey" if f.len() >= 19 => {
                    journey.from = unesc(f[1]);
                    journey.combat_level = parse_f32_bits(f[2])?;
                    journey.next_no_name = f[3].parse().map_err(|_| "bad next_no_name")?;
                    journey.in_temple4 = parse_bool(f[4]);
                    journey.immunities = f[5].parse().map_err(|_| "bad immunities")?;
                    journey.not_starting_help = f[6].parse().map_err(|_| "bad not_starting_help")?;
                    journey.tip_bits = f[7].parse().map_err(|_| "bad tip_bits")?;
                    journey.god_mode = parse_bool(f[8]);
                    journey.ai_off = parse_bool(f[9]);
                    journey.allow_shadows = parse_bool(f[10]);
                    journey.last_away_ranged = parse_bool(f[11]);
                    let mode_num: i64 = f[12].parse().unwrap_or(4);
                    journey.weapon_mode = WeaponMode::from_number(mode_num).unwrap_or(WeaponMode::None);
                    journey.kill_tip = parse_bool(f[13]);
                    journey.connor_tips = [parse_bool(f[14]), parse_bool(f[15])];
                    journey.shoot_offset = [
                        parse_f32_bits(f[16])?,
                        parse_f32_bits(f[17])?,
                        parse_f32_bits(f[18])?,
                    ];
                }
                "raw_world_flags" if f.len() >= 2 => {
                    journey.raw_world_flags = f[1].parse().ok();
                }
                "first_kill_remark" if f.len() >= 2 => {
                    journey.first_kill_remark = parse_bool(f[1]);
                }
                "solved_tile3" if f.len() >= 2 => {
                    journey.solved_tile3 = parse_bool(f[1]);
                }
                "talk_line" if f.len() >= 10 => {
                    let issuer = unesc(f[1]);
                    let file: u16 = f[2].parse().map_err(|_| "bad talk file")?;
                    let noun: u8 = f[3].parse().map_err(|_| "bad talk noun")?;
                    let verb: u8 = f[4].parse().map_err(|_| "bad talk verb")?;
                    let case: u8 = f[5].parse().map_err(|_| "bad talk case")?;
                    let seq: u8 = f[6].parse().map_err(|_| "bad talk seq")?;
                    let first_seq: u8 = f[7].parse().map_err(|_| "bad talk first_seq")?;
                    let tuple = kq8_data::msg::Tuple::new(file, noun, verb, case, seq);
                    let entry = crate::talk::SavedTalkEntry {
                        tuple,
                        first: tuple.with_seq(first_seq),
                        last: parse_bool(f[8]),
                        nofade: parse_bool(f[9]),
                    };
                    if let Some(q) = active_talk.iter_mut().find(|q| q.issuer.eq_ignore_ascii_case(&issuer)) {
                        q.lines.push(entry);
                    } else {
                        active_talk.push(crate::talk::SavedTalkQueue { issuer, lines: vec![entry] });
                    }
                }
                "hand" if f.len() >= 2 => journey.hand = Some(unesc(f[1])),
                "weapon_ready" if f.len() >= 2 => journey.weapon_ready = Some(unesc(f[1])),
                "projectile" if f.len() >= 2 => journey.projectile = Some(unesc(f[1])),
                "stats" if f.len() >= 7 => {
                    let level: i64 = f[1].parse().map_err(|_| "bad stats level")?;
                    let mut nums = [0i64; 5];
                    for (slot, s) in nums.iter_mut().zip(&f[2..7]) {
                        *slot = s.parse().map_err(|_| "bad stats num")?;
                    }
                    journey.stats = Some(ConnorStats { stats: Stats(nums), level });
                }
                "map_view" if f.len() >= 5 => {
                    journey.map_view = View {
                        left: parse_f64_bits(f[1])?,
                        top: parse_f64_bits(f[2])?,
                        right: parse_f64_bits(f[3])?,
                        bottom: parse_f64_bits(f[4])?,
                    };
                }
                "map_marks" if f.len() >= 4 => {
                    for (slot, b) in journey.map_marks.visited.iter_mut().zip(f[1].split(',')) {
                        *slot = parse_bool(b);
                    }
                    for (slot, b) in journey.map_marks.teleport_earned.iter_mut().zip(f[2].split(',')) {
                        *slot = parse_bool(b);
                    }
                    journey.map_marks.sage_gnome = parse_bool(f[3]);
                }
                "item" if f.len() >= 10 => {
                    journey.items.push(ItemObject {
                        name: unesc(f[1]),
                        kind: unesc(f[2]),
                        quantity: f[3].parse().map_err(|_| "bad item qty")?,
                        third: f[4].parse().map_err(|_| "bad item third")?,
                        place: parse_place(f[5])?,
                        hidden: parse_bool(f[6]),
                        script: parse_opt_str(f[7]),
                        do_not_point_at: parse_bool(f[8]),
                        added: f[9].parse().map_err(|_| "bad item added")?,
                    });
                }
                "potion" if f.len() >= 9 => {
                    let kind = unesc(f[2]);
                    let place = if f[6] == "-" { None } else { f[6].parse().ok() };
                    let until: u64 = f[8].parse().map_err(|_| "bad potion until")?;
                    journey.potions.push((
                        Running {
                            item: unesc(f[1]),
                            effect: Effect::of(&kind),
                            kind,
                            duration: f[3].parse().map_err(|_| "bad potion dur")?,
                            left: f[4].parse().map_err(|_| "bad potion left")?,
                            next_tick: f[5].parse().map_err(|_| "bad potion next_tick")?,
                            place,
                            added: f[7].parse().map_err(|_| "bad potion added")?,
                        },
                        until,
                    ));
                }
                "pickup_exp" if f.len() >= 4 => {
                    journey.pickup_experience.push((
                        parse_f64_bits(f[1])?,
                        f[2].parse().map_err(|_| "bad pickup amt")?,
                        unesc(f[3]),
                    ));
                }
                "flag" if f.len() >= 3 => {
                    journey.flags.insert(unesc(f[1]), parse_bool(f[2]));
                }
                "jvar" if f.len() >= 3 => {
                    journey.vars.push((unesc(f[1]), unesc(f[2])));
                }
                "omap" if f.len() >= 21 => {
                    let idx: usize = f[1].parse().map_err(|_| "bad omap idx")?;
                    let fog_radius = if f[10] == "-" { None } else { Some(parse_f64_bits(f[10])?) };
                    let map_name = if f[16] == "-" { None } else { f[16].parse().ok() };
                    let runs = if f[20].is_empty() {
                        Vec::new()
                    } else {
                        f[20]
                            .split(',')
                            .filter(|s| !s.is_empty())
                            .map(|s| s.parse::<i64>().map_err(|_| "bad map run".to_string()))
                            .collect::<Result<Vec<_>, _>>()?
                    };
                    let mk = MapKeys {
                        name: unesc(f[4]),
                        north: parse_f64_bits(f[5])?,
                        south: parse_f64_bits(f[6])?,
                        east: parse_f64_bits(f[7])?,
                        west: parse_f64_bits(f[8])?,
                        use_fog: parse_bool(f[9]),
                        fog_radius,
                        hold_map_loc: parse_bool(f[11]),
                        is_active: parse_bool(f[12]),
                        blank_map: unesc(f[13]),
                        full_map: unesc(f[14]),
                        arrow_pba: unesc(f[15]),
                        map_name,
                        earned_teleport: parse_bool(f[17]),
                        teleport_script: parse_opt_str(f[18]),
                        teleport_portal: parse_opt_str(f[19]),
                        icons: Vec::new(),
                        runs,
                    };
                    journey.other_maps.insert(idx, (unesc(f[2]), mk, unesc(f[3])));
                }
                "omap_icon" if f.len() >= 6 => {
                    let idx: usize = f[1].parse().map_err(|_| "bad omap_icon idx")?;
                    if let Some((_, mk, _)) = journey.other_maps.get_mut(&idx) {
                        mk.icons.push(MapIcon {
                            picture: unesc(f[2]),
                            file: unesc(f[3]),
                            x: f[4].parse().map_err(|_| "bad icon x")?,
                            y: f[5].parse().map_err(|_| "bad icon y")?,
                        });
                    }
                }
                "kw" if f.len() >= 2 => {
                    kept_worlds.entry(unesc(f[1])).or_default();
                }
                "kw_var" if f.len() >= 4 => {
                    kept_worlds
                        .entry(unesc(f[1]))
                        .or_default()
                        .vars
                        .push((unesc(f[2]), unesc(f[3])));
                }
                "kw_gone" if f.len() >= 3 => {
                    kept_worlds
                        .entry(unesc(f[1]))
                        .or_default()
                        .gone
                        .insert(unesc(f[2]));
                }
                "kw_came" if f.len() >= 3 => {
                    kept_worlds
                        .entry(unesc(f[1]))
                        .or_default()
                        .came_in
                        .push(unesc(f[2]));
                }
                "kw_river" if f.len() >= 3 => {
                    kept_worlds
                        .entry(unesc(f[1]))
                        .or_default()
                        .rusted_rivers
                        .push(unesc(f[2]));
                }
                "kw_alt" if f.len() >= 4 => {
                    kept_worlds
                        .entry(unesc(f[1]))
                        .or_default()
                        .alt_lightmaps
                        .insert(unesc(f[2]), parse_bool(f[3]));
                }
                "kw_col" if f.len() >= 4 => {
                    if let Ok(v) = f[3].parse::<u32>() {
                        kept_worlds
                            .entry(unesc(f[1]))
                            .or_default()
                            .collision_overrides
                            .insert(unesc(f[2]), v);
                    }
                }
                "kw_home" if f.len() >= 4 => {
                    let pos = parse_f32_hex_or_dec::<3>(f[3])?;
                    kept_worlds
                        .entry(unesc(f[1]))
                        .or_default()
                        .custom_homes
                        .insert(unesc(f[2]), pos);
                }
                "kw_hidden" if f.len() >= 4 => {
                    kept_worlds
                        .entry(unesc(f[1]))
                        .or_default()
                        .plain_hidden
                        .insert(unesc(f[2]), parse_bool(f[3]));
                }
                "kw_pushed" if f.len() >= 5 => {
                    let pos = parse_f32_hex_or_dec::<3>(f[3])?;
                    let rot_flat = parse_f32_hex_or_dec::<9>(f[4])?;
                    let rotation = [
                        [rot_flat[0], rot_flat[1], rot_flat[2]],
                        [rot_flat[3], rot_flat[4], rot_flat[5]],
                        [rot_flat[6], rot_flat[7], rot_flat[8]],
                    ];
                    kept_worlds
                        .entry(unesc(f[1]))
                        .or_default()
                        .pushed_places
                        .insert(unesc(f[2]), Placement { rotation, position: pos });
                }
                "kw_accepts" if f.len() >= 4 => {
                    let all = parse_bool(f[3]);
                    let types = f[4..].iter().map(|s| unesc(s)).collect();
                    kept_worlds
                        .entry(unesc(f[1]))
                        .or_default()
                        .accepts_overrides
                        .insert(unesc(f[2]), crate::item::Accepts { all, types });
                }
                "kw_hp" if f.len() >= 4 => {
                    if let Ok(hp) = f[3].parse::<i64>() {
                        kept_worlds
                            .entry(unesc(f[1]))
                            .or_default()
                            .saved_health
                            .insert(unesc(f[2]), hp);
                    }
                }
                "kw_bmp" if f.len() >= 5 => {
                    let pairs: Vec<(String, String)> = f[3..]
                        .chunks_exact(2)
                        .map(|c| (unesc(c[0]), unesc(c[1])))
                        .collect();
                    if !pairs.is_empty() {
                        kept_worlds
                            .entry(unesc(f[1]))
                            .or_default()
                            .bmp_swaps
                            .insert(unesc(f[2]), pairs);
                    }
                }
                "kw_dither" if f.len() >= 4 => {
                    if let Ok(mode) = f[3].parse::<u8>() {
                        kept_worlds
                            .entry(unesc(f[1]))
                            .or_default()
                            .dither_overrides
                            .insert(unesc(f[2]), mode.min(3));
                    }
                }
                "kw_trans" if f.len() >= 4 => {
                    let n = parse_f32_bits(f[3])?;
                    kept_worlds
                        .entry(unesc(f[1]))
                        .or_default()
                        .translucency_overrides
                        .insert(unesc(f[2]), n);
                }
                "kw_grav" if f.len() >= 4 => {
                    kept_worlds
                        .entry(unesc(f[1]))
                        .or_default()
                        .gravity_overrides
                        .insert(unesc(f[2]), parse_bool(f[3]));
                }
                "kw_noturn" if f.len() >= 4 => {
                    kept_worlds
                        .entry(unesc(f[1]))
                        .or_default()
                        .no_turn_overrides
                        .insert(unesc(f[2]), parse_bool(f[3]));
                }
                "kw_alarm_spoken" if f.len() >= 3 => {
                    kept_worlds
                        .entry(unesc(f[1]))
                        .or_default()
                        .alarm_spoken
                        .insert(unesc(f[2]).to_ascii_lowercase());
                }
                "kw_must_flee" if f.len() >= 3 => {
                    kept_worlds
                        .entry(unesc(f[1]))
                        .or_default()
                        .must_flee
                        .insert(unesc(f[2]).to_ascii_lowercase());
                }
                "kw_swamp" if f.len() >= 5 => {
                    let last_touch = if f[4] == "-" {
                        None
                    } else {
                        Some(parse_f64_bits(f[4])?)
                    };
                    kept_worlds
                        .entry(unesc(f[1]))
                        .or_default()
                        .swamp_tiles
                        .push((unesc(f[2]), parse_bool(f[3]), last_touch));
                }
                "kw_haze" if f.len() >= 3 => {
                    kept_worlds
                        .entry(unesc(f[1]))
                        .or_default()
                        .saved_haze = Some(parse_f32_bits(f[2])?);
                }
                "kw_endloop" if f.len() >= 4 => {
                    kept_worlds
                        .entry(unesc(f[1]))
                        .or_default()
                        .end_loop_listeners
                        .insert(unesc(f[2]), unesc(f[3]));
                }
                "kw_notify" if f.len() >= 4 => {
                    let recipients: Vec<String> = f[3..].iter().map(|s| unesc(s)).collect();
                    if !recipients.is_empty() {
                        kept_worlds
                            .entry(unesc(f[1]))
                            .or_default()
                            .notify_listeners
                            .insert(unesc(f[2]), recipients);
                    }
                }
                "kw_active" if f.len() >= 4 => {
                    kept_worlds
                        .entry(unesc(f[1]))
                        .or_default()
                        .make_active_overrides
                        .insert(unesc(f[2]), parse_bool(f[3]));
                }
                "kw_gnear" if f.len() >= 4 => {
                    if let Ok(flags) = f[3].parse::<u32>() {
                        kept_worlds
                            .entry(unesc(f[1]))
                            .or_default()
                            .groups_near_overrides
                            .insert(unesc(f[2]), flags);
                    }
                }
                "kw_gfar" if f.len() >= 4 => {
                    if let Ok(flags) = f[3].parse::<u32>() {
                        kept_worlds
                            .entry(unesc(f[1]))
                            .or_default()
                            .groups_far_overrides
                            .insert(unesc(f[2]), flags);
                    }
                }
                "kw_state" if f.len() >= 9 => {
                    let pos = parse_f32_hex_or_dec::<3>(f[6])?;
                    let rot_flat = parse_f32_hex_or_dec::<9>(f[7])?;
                    let rotation = [
                        [rot_flat[0], rot_flat[1], rot_flat[2]],
                        [rot_flat[3], rot_flat[4], rot_flat[5]],
                        [rot_flat[6], rot_flat[7], rot_flat[8]],
                    ];
                    let collision_type = if f[8] == "-" { None } else { f[8].parse().ok() };
                    let hidden = f.get(9).and_then(|s| match *s {
                        "1" => Some(true),
                        "0" => Some(false),
                        _ => None,
                    });
                    let dying = f.get(10).is_some_and(|s| *s == "1");
                    let anim_file = f.get(11).and_then(|s| parse_opt_str(s));
                    kept_worlds.entry(unesc(f[1])).or_default().states.push(KeptState {
                        name: unesc(f[2]),
                        movement: unesc(f[3]),
                        phase: parse_f32_bits(f[4])?,
                        waiting: parse_opt_str(f[5]),
                        placement: Placement { rotation, position: pos },
                        collision_type,
                        hidden,
                        dying,
                        anim_file,
                    });
                }
                "kw_door" if f.len() >= 10 => {
                    let state_n: i32 = f[3].parse().map_err(|_| "bad door state")?;
                    let pos = parse_f32_hex_or_dec::<3>(f[7])?;
                    let rot_flat = parse_f32_hex_or_dec::<9>(f[8])?;
                    let rotation = [
                        [rot_flat[0], rot_flat[1], rot_flat[2]],
                        [rot_flat[3], rot_flat[4], rot_flat[5]],
                        [rot_flat[6], rot_flat[7], rot_flat[8]],
                    ];
                    let collision_type: u32 = f[9].parse().map_err(|_| "bad door collision_type")?;
                    kept_worlds.entry(unesc(f[1])).or_default().doors.push(KeptDoorState {
                        name: unesc(f[2]),
                        state: crate::door::DoorState::from_pers(state_n),
                        movement: unesc(f[4]),
                        phase: parse_f32_bits(f[5])?,
                        waiting: parse_opt_str(f[6]),
                        placement: Placement { rotation, position: pos },
                        collision_type,
                    });
                }
                "kw_chest" if f.len() >= 12 => {
                    let state_n: i32 = f[3].parse().map_err(|_| "bad chest state")?;
                    let pos = parse_f32_hex_or_dec::<3>(f[8])?;
                    let rot_flat = parse_f32_hex_or_dec::<9>(f[9])?;
                    let rotation = [
                        [rot_flat[0], rot_flat[1], rot_flat[2]],
                        [rot_flat[3], rot_flat[4], rot_flat[5]],
                        [rot_flat[6], rot_flat[7], rot_flat[8]],
                    ];
                    let collision_type: u32 = f[11].parse().map_err(|_| "bad chest collision_type")?;
                    kept_worlds.entry(unesc(f[1])).or_default().chests.push(KeptChestState {
                        name: unesc(f[2]),
                        state: crate::chest::ChestState::from_pers(state_n),
                        remembered: parse_opt_str(f[4]),
                        movement: unesc(f[5]),
                        phase: parse_f32_bits(f[6])?,
                        waiting: parse_opt_str(f[7]),
                        placement: Placement { rotation, position: pos },
                        hidden: parse_bool(f[10]),
                        collision_type,
                    });
                }
                "kw_witems_present" if f.len() >= 2 => {
                    kept_worlds
                        .entry(unesc(f[1]))
                        .or_default()
                        .world_items
                        .get_or_insert_with(Vec::new);
                }
                "kw_witem" if f.len() >= 11 => {
                    let item = ItemObject {
                        name: unesc(f[2]),
                        kind: unesc(f[3]),
                        quantity: f[4].parse().map_err(|_| "bad item quantity")?,
                        third: f[5].parse().map_err(|_| "bad item third")?,
                        place: parse_place(f[6])?,
                        hidden: parse_bool(f[7]),
                        script: parse_opt_str(f[8]),
                        do_not_point_at: parse_bool(f[9]),
                        added: f[10].parse().map_err(|_| "bad item added")?,
                    };
                    kept_worlds
                        .entry(unesc(f[1]))
                        .or_default()
                        .world_items
                        .get_or_insert_with(Vec::new)
                        .push(item);
                }
                "kw_music" if f.len() >= 3 => {
                    let stack = if f[2].is_empty() {
                        Vec::new()
                    } else {
                        f[2].split(',').map(unesc).collect()
                    };
                    kept_worlds.entry(unesc(f[1])).or_default().music_stack = Some(stack);
                }
                "kw_time" if f.len() >= 3 => {
                    kept_worlds.entry(unesc(f[1])).or_default().current_time =
                        Some(parse_f64_bits(f[2])?);
                }
                "kw_event" if f.len() >= 3 => {
                    kept_worlds
                        .entry(unesc(f[1]))
                        .or_default()
                        .pending_events
                        .push(unesc(f[2]));
                }
                "kw_corpse" if f.len() >= 8 => {
                    let pos = parse_f32_hex_or_dec::<3>(f[4])?;
                    let rot_flat = parse_f32_hex_or_dec::<9>(f[5])?;
                    let rotation = [
                        [rot_flat[0], rot_flat[1], rot_flat[2]],
                        [rot_flat[3], rot_flat[4], rot_flat[5]],
                        [rot_flat[6], rot_flat[7], rot_flat[8]],
                    ];
                    kept_worlds
                        .entry(unesc(f[1]))
                        .or_default()
                        .corpses
                        .push(crate::fight::Corpse {
                            name: unesc(f[2]),
                            shape: unesc(f[3]),
                            position: pos,
                            rotation,
                            loaded: parse_bool(f[6]),
                            solid: parse_bool(f[7]),
                        });
                }
                "kw_trap" if f.len() >= 4 => {
                    let visitors = parse_kw_trap_visitors(f[3]);
                    if !visitors.is_empty() {
                        kept_worlds
                            .entry(unesc(f[1]))
                            .or_default()
                            .trap_visitors
                            .push((unesc(f[2]), visitors));
                    }
                }
                "kw_trap_mask" if f.len() >= 4 => {
                    if let Ok(mask) = f[3].parse::<u32>() {
                        kept_worlds
                            .entry(unesc(f[1]))
                            .or_default()
                            .trap_masks
                            .push((unesc(f[2]), mask));
                    }
                }
                other => return Err(format!("unknown record '{other}' in kq8r_state.txt")),
            }
        }
        if world.is_empty() {
            return Err("missing world name in kq8r_state.txt".into());
        }
        Ok(SavedWorldSnapshot {
            world,
            connor_at,
            connor_pos,
            connor_anim,
            camera,
            rope: None,
            rope_climb: None,
            active_talk,
            tile3: None,
            journey,
            kept_worlds,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chest::ChestState;
    use crate::door::DoorState;
    use crate::magic_map::TELEPORT_MARKS;

    #[test]
    fn kq8r_snapshot_round_trips_connor_journey_and_kept_worlds() {
        let mut flags = BTreeMap::new();
        flags.insert("FoundCrystal".into(), true);
        let mut kept = KeptWorldSnapshot::default();
        kept.vars.push(("Daventry::Alchemist::BoardsUp".into(), "1".into()));
        kept.gone.insert("ax".into());
        kept.came_in.push("prhammer.kq".into());
        kept.rusted_rivers.push("river1".into());
        kept.alt_lightmaps.insert("mill".into(), true);
        kept.collision_overrides.insert("dragon".into(), 0x42 | 64);
        kept.custom_homes.insert("dragon".into(), [284973.0, 389349.0, 7395.0]);
        kept.plain_hidden.insert("snodecor".into(), true);
        kept.pushed_places.insert("girlbx.02".into(), Placement::at([69935.0, 66363.0, 889.0]));
        kept.accepts_overrides.insert(
            "snodecor".into(),
            crate::item::Accepts { all: false, types: vec!["INVITEM_DragonKey".into()] },
        );
        kept.saved_health.insert("dragon".into(), 42);
        kept.saved_health.insert("basket1".into(), 1);
        kept.bmp_swaps.insert(
            "snodecor".into(),
            vec![("cut2.bmp".into(), "rock.bmp".into()), ("a.bmp".into(), "b.bmp".into())],
        );
        kept.dither_overrides.insert("snodecor".into(), 1);
        kept.dither_overrides.insert("other".into(), 0);
        kept.translucency_overrides.insert("dragon".into(), 128.0);
        kept.translucency_overrides.insert("connor".into(), 192.0);
        kept.gravity_overrides.insert("dragon".into(), false);
        kept.no_turn_overrides.insert("dragon".into(), true);
        kept.alarm_spoken.insert("swmpwich".into());
        kept.must_flee.insert("slime1".into());
        kept.swamp_tiles.push(("tile02".into(), true, Some(12.5)));
        kept.swamp_tiles.push(("tile03".into(), false, None));
        kept.saved_haze = Some(12000.0);
        kept.end_loop_listeners.insert("dragon".into(), "snodecor".into());
        kept.notify_listeners.insert("dragon".into(), vec!["snodecor".into(), "guard1".into()]);
        kept.make_active_overrides.insert("dragon".into(), true);
        kept.groups_near_overrides.insert("snodecor".into(), 7);
        kept.groups_far_overrides.insert("snodecor".into(), 3);
        kept.states.push(KeptState {
            name: "door01".into(),
            movement: "open".into(),
            phase: 0.75,
            waiting: Some("idle".into()),
            placement: Placement::at([100.0, 200.0, 300.0]),
            collision_type: Some(0x20),
            hidden: Some(true),
            dying: true,
            anim_file: Some("dragqen2.anm".into()),
        });
        kept.doors.push(KeptDoorState {
            name: "Condoor".into(),
            state: DoorState::Opened,
            movement: "opened".into(),
            phase: 1.0,
            waiting: None,
            placement: Placement::at([151450.0, 179125.0, 6220.0]),
            collision_type: 0x05,
        });
        kept.chests.push(KeptChestState {
            name: "smlchst1".into(),
            state: ChestState::Open,
            remembered: Some("INVITEM_Coins".into()),
            movement: "open".into(),
            phase: 1.0,
            waiting: None,
            placement: Placement::at([150000.0, 180000.0, 6220.0]),
            hidden: false,
            collision_type: 0x05,
        });
        kept.world_items = Some(vec![ItemObject {
            name: "NoName9".into(),
            kind: "INVITEM_Coins".into(),
            quantity: 5,
            third: -1,
            place: Place::World {
                position: [150000.0, 180000.0, 6220.0],
                angles: [0.0, 0.0, 0.0],
            },
            hidden: false,
            script: None,
            do_not_point_at: false,
            added: 0,
        }]);
        kept.music_stack = Some(vec!["Daventry.mid".into()]);
        kept.current_time = Some(42.5);
        kept.pending_events.push("KQCueEvent Connor 45.0 2300 144 (null)".into());
        kept.corpses.push(crate::fight::Corpse {
            name: "goblin1".into(),
            shape: "gdead.kqs".into(),
            position: [152000.0, 181000.0, 6220.0],
            rotation: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            loaded: false,
            solid: false,
        });
        kept.trap_visitors.push(("portalt6".into(), vec!["Connor".into(), "Goblin".into()]));
        kept.trap_masks.push(("portrap2".into(), 4));
        let mut kept_worlds = BTreeMap::new();
        kept_worlds.insert("daventry".into(), kept);

        let snap = SavedWorldSnapshot {
            world: "Daventry".into(),
            connor_at: Some([193000.0, 193000.0, 3.1416]),
            connor_pos: Some(([193000.0, 193000.0, 6220.0], 3.1416)),
            connor_anim: Some(("stand".into(), 0.25)),
            camera: Some(SavedCameraState {
                position: [192500.0, 192200.0, 6600.0],
                heading: 3.1416,
                view_tilt: 0.1,
                tilt: -0.05,
                roll: 0.0,
                following: true,
                follow_object: Some("Connor".into()),
                range: (300.0, 1500.0),
                mode_fixed: false,
                first_person: false,
                can_change_fp_mode: true,
                hold: false,
                offset: [0.0, 0.0, 0.0],
                con_head_height: 1500.0,
                cam_height1: 1450.0,
                cam_height2: 3100.0,
                follow_height: 3100.0,
            }),
            rope: None,
            rope_climb: None,
            active_talk: vec![crate::talk::SavedTalkQueue {
                issuer: "Connor".into(),
                lines: vec![crate::talk::SavedTalkEntry {
                    tuple: kq8_data::msg::Tuple::new(1000, 1, 2, 3, 1),
                    first: kq8_data::msg::Tuple::new(1000, 1, 2, 3, 1),
                    last: true,
                    nofade: false,
                }],
            }],
            tile3: None,
            journey: Journey {
                from: "Daventry".into(),
                stats: Some(ConnorStats {
                    stats: Stats([20, 15, 2, 10, 42]),
                    level: 2,
                }),
                items: vec![ItemObject {
                    name: "NoName5".into(),
                    kind: "INVITEM_Crystal".into(),
                    quantity: 3,
                    third: -1,
                    place: Place::Carried("Connor".into()),
                    hidden: false,
                    script: Some("crystal.cs".into()),
                    do_not_point_at: true,
                    added: 12,
                }],
                hand: Some("NoName5".into()),
                weapon_ready: Some("ax".into()),
                weapon_mode: WeaponMode::Hand,
                last_away_ranged: false,
                projectile: Some("PRarrow.kq".into()),
                shoot_offset: [0.0, 10.0, 20.0],
                potions: vec![(Running::new("p1", "INVITEM_Strength", 20, 100), 15)],
                pickup_experience: vec![(0.3, 25, "INVITEM_Ashes".into())],
                flags,
                in_temple4: false,
                solved_tile3: false,
                saved_this_session: false,
                immunities: 0x04,
                raw_world_flags: Some(0x8),
                map_marks: ConnorMapMarks {
                    visited: [true, false, true, false, false, false, false, false, false, false, false, false, false, false, false, false],
                    teleport_earned: [true; TELEPORT_MARKS],
                    sage_gnome: true,
                },
                map_view: START_VIEW,
                other_maps: BTreeMap::new(),
                combat_level: 1.5,
                next_no_name: 42,
                helps_asked: BTreeSet::new(),
                connor_tips: [true, false],
                kill_tip: true,
                first_kill_remark: true,
                not_starting_help: 1,
                tip_bits: 0x15,
                god_mode: false,
                ai_off: true,
                allow_shadows: true,
                vars: vec![("Global::Flag".into(), "line1\nline2\tval".into())],
            },
            kept_worlds,
        };

        let text = snap.format_kq8r_state();
        let reparsed = SavedWorldSnapshot::parse_kq8r_state(text.as_bytes()).unwrap();
        assert_eq!(reparsed, snap);
    }

    #[test]
    fn old_kq8r_camera_line_defaults_heights_cleanly() {
        let old = format!(
            "KQ8R_SAVE_V1\nworld\tDaventry\ncamera\t{},{},{}\t{}\t{}\t{}\t{}\t1\tS:Connor\t{}\t{}\t0\t0\t0\t{},{},{}\t0\n",
            1.0f32.to_bits(),
            2.0f32.to_bits(),
            3.0f32.to_bits(),
            0.0f32.to_bits(),
            0.0f32.to_bits(),
            0.0f32.to_bits(),
            0.0f32.to_bits(),
            1000.0f32.to_bits(),
            4000.0f32.to_bits(),
            0.0f32.to_bits(),
            0.0f32.to_bits(),
            0.0f32.to_bits(),
        );
        let parsed = SavedWorldSnapshot::parse_kq8r_state(old.as_bytes()).unwrap();
        let cam = parsed.camera.unwrap();
        assert_eq!(cam.con_head_height, 1400.0);
        assert_eq!(cam.cam_height1, 1400.0);
        assert_eq!(cam.cam_height2, 2800.0);
        assert_eq!(cam.follow_height, 1400.0);
    }

    #[test]
    fn parses_original_worldvar_cs_and_binary_gamestate_kq() {
        let wv = format_world_var_cs(&[
            ("Daventry::Arrow1::Solved".into(), "1".into()),
            ("Daventry::Note".into(), "hello world".into()),
        ]);
        let parsed_wv = parse_world_var_cs(wv.as_bytes());
        assert_eq!(
            parsed_wv,
            vec![
                ("Daventry::Arrow1::Solved".into(), "1".into()),
                ("Daventry::Note".into(), "hello world".into()),
            ]
        );

        let text_gs = b"[GameState]\r\nnextNoName=17\r\ndifficultyFactor=1.50\r\n";
        assert_eq!(parse_game_state_kq(text_gs), Some((17, 1.5)));

        // Binary PERS blob ending with (u32 439, f32 0.66) like MASK/save/save1.vol.
        let mut pers = b"PERS\0\0\0\0KQGameState\0".to_vec();
        pers.extend_from_slice(&439u32.to_le_bytes());
        pers.extend_from_slice(&0.66f32.to_le_bytes());
        assert_eq!(parse_game_state_kq(&pers), Some((439, 0.66)));
    }
}
