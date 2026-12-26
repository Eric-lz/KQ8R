//! Automated cutscene softlock watchdog and batch audit runner
//! (`docs/CUTSCENE-AUDIT.md`, Step 2).
//!
//! - `--turbo`: drives Bevy's virtual clock by a fixed `1/15` s per frame with
//!   VSync off, sound off, a compact window, and movie playback skipped so a
//!   30-second cutscene finishes in well under a second.
//! - `--audit-watchdog`: monitors a single run for quiescent deadlocks
//!   (`handsOff` locked with nothing in flight), stuck `walkTo` moves, script
//!   `ERROR` lines, timeouts, and clean exits.
//! - `--audit-file <path>`: reads an INI-style scenario manifest, runs each
//!   scenario back-to-back reloading worlds cleanly between scenarios, writes
//!   a scorecard to `kq8-artifacts/logs/cutscene-audit-run.log`, and exits
//!   with code `0` iff all scenarios pass.

use std::collections::VecDeque;
use std::path::Path;
use std::time::Instant;

use bevy::prelude::*;
use kq8_core::connor::Mode;
use kq8_core::connor_auto::AutoKind;
use kq8_core::connor_mover::State as MoverState;
use kq8_core::named_anim::NamedAnimPlayer;

use crate::connor_view::{ConnorSim, HoldIntent, JumpAt, StartAt, StartLift, TurnAt};
use crate::console::ConsoleAt;
use crate::door_view::{AiOff, AimAt, ClickAt, CommandAt, DoorSim, GodStart, HeldItem, SpecialAt, SwingAt};
use crate::game_camera::GameCam;
use crate::log::Log;
use crate::menu_view::MenuView;
use crate::world_build::WorldChange;
use crate::Shared;

/// Default deadlock quiescence window: 45 updates = 3.0 game seconds.
pub const QUIESCENT_LIMIT: u32 = 45;
/// Default stuck-walk window: 75 updates = 5.0 game seconds.
pub const WALK_STUCK_LIMIT: u32 = 75;
/// Updates to wait after `handsOff` clears before declaring `PASS (UNLOCK)`.
pub const SETTLE_UPDATES: u32 = 15;
/// Updates after the last scheduled trigger before declaring `FAIL (NO_TRIGGER)`.
pub const NO_TRIGGER_GRACE: u64 = 90;
/// Default per-scenario timeout in updates (120 game seconds * 15 Hz).
pub const DEFAULT_TIMEOUT_UPDATES: u64 = 120 * 15;

/// True when running with `--turbo` (fast-forward clock, movies skipped).
#[derive(Resource, Default, Clone, Copy)]
pub struct TurboMode(pub bool);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expect {
    Unlock,
    GoWorld,
    Death,
    Credits,
}

impl Expect {
    fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "unlock" => Ok(Expect::Unlock),
            "goworld" | "world" => Ok(Expect::GoWorld),
            "death" | "die" => Ok(Expect::Death),
            "credits" => Ok(Expect::Credits),
            other => Err(format!("unknown expect value '{other}' (expected unlock|goworld|death|credits)")),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Scenario {
    pub name: String,
    pub world: String,
    pub begin: bool,
    pub no_ai: bool,
    pub god: bool,
    pub at: Option<[f32; 3]>,
    pub item: Option<String>,
    pub cmds: Vec<(String, u64)>,
    pub clicks: Vec<(String, u64)>,
    pub holds: Vec<([i8; 3], u64, Option<u64>)>,
    pub expect: Expect,
    pub timeout_updates: u64,
    pub save_reload: bool,
}

impl Scenario {
    /// Highest update number of any scheduled trigger, or `0` if none.
    pub fn last_trigger_update(&self) -> u64 {
        let c = self.cmds.iter().map(|(_, u)| *u).max().unwrap_or(0);
        let k = self.clicks.iter().map(|(_, u)| *u).max().unwrap_or(0);
        let h = self.holds.iter().map(|(_, from, to)| to.unwrap_or(*from)).max().unwrap_or(0);
        c.max(k).max(h)
    }
}

/// Parses an INI-style audit manifest (`[scenario_name]` sections).
pub fn parse_manifest(text: &str) -> Result<Vec<Scenario>, String> {
    let mut out = Vec::new();
    let mut current: Option<ScenarioBuilder> = None;

    for (idx, raw) in text.lines().enumerate() {
        let lineno = idx + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(rest) = line.strip_prefix('[') {
            let Some(name) = rest.strip_suffix(']') else {
                return Err(format!("line {lineno}: unclosed section header '{line}'"));
            };
            let name = name.trim();
            if name.is_empty() {
                return Err(format!("line {lineno}: empty scenario name"));
            }
            if let Some(b) = current.take() {
                out.push(b.finish()?);
            }
            current = Some(ScenarioBuilder::new(name.to_string(), lineno));
            continue;
        }
        let Some((key, val)) = line.split_once('=') else {
            return Err(format!("line {lineno}: expected 'key = value', got '{line}'"));
        };
        let key = key.trim().to_ascii_lowercase();
        let val = val.trim();
        let Some(b) = current.as_mut() else {
            return Err(format!("line {lineno}: '{key}' outside any [scenario] section"));
        };
        match key.as_str() {
            "world" => {
                if val.is_empty() {
                    return Err(format!("line {lineno}: empty world name"));
                }
                b.world = Some(val.to_string());
            }
            "begin" => b.begin = parse_bool(val, lineno)?,
            "no_ai" => b.no_ai = parse_bool(val, lineno)?,
            "god" => b.god = parse_bool(val, lineno)?,
            "save_reload" => b.save_reload = parse_bool(val, lineno)?,
            "item" => {
                if val.is_empty() {
                    return Err(format!("line {lineno}: empty item name"));
                }
                b.item = Some(val.to_string());
            }
            "at" => {
                let parts: Vec<&str> = val.split(',').map(str::trim).collect();
                if parts.len() != 3 {
                    return Err(format!("line {lineno}: at needs X,Y,H, got '{val}'"));
                }
                let x = parts[0].parse::<f32>().map_err(|_| format!("line {lineno}: bad at X"))?;
                let y = parts[1].parse::<f32>().map_err(|_| format!("line {lineno}: bad at Y"))?;
                let h = parts[2].parse::<f32>().map_err(|_| format!("line {lineno}: bad at H"))?;
                b.at = Some([x, y, h]);
            }
            "cmd" => {
                let Some((u_str, cmd)) = val.split_once(':') else {
                    return Err(format!("line {lineno}: cmd needs '<update>: <command>', got '{val}'"));
                };
                let u = u_str.trim().parse::<u64>().map_err(|_| format!("line {lineno}: bad cmd update '{u_str}'"))?;
                let cmd = cmd.trim();
                if cmd.is_empty() {
                    return Err(format!("line {lineno}: empty cmd"));
                }
                b.cmds.push((cmd.to_string(), u));
            }
            "click" => {
                let Some((u_str, obj)) = val.split_once(':') else {
                    return Err(format!("line {lineno}: click needs '<update>: <object>', got '{val}'"));
                };
                let u = u_str.trim().parse::<u64>().map_err(|_| format!("line {lineno}: bad click update '{u_str}'"))?;
                let obj = obj.trim();
                if obj.is_empty() {
                    return Err(format!("line {lineno}: empty click target"));
                }
                b.clicks.push((obj.to_string(), u));
            }
            "hold" => {
                let Some((span, intent)) = val.split_once(':') else {
                    return Err(format!("line {lineno}: hold needs '<from>..<to>: F,T,R', got '{val}'"));
                };
                let Some((from_s, to_s)) = span.split_once("..") else {
                    return Err(format!("line {lineno}: hold span needs '<from>..<to>', got '{span}'"));
                };
                let from = from_s.trim().parse::<u64>().map_err(|_| format!("line {lineno}: bad hold start"))?;
                let to = to_s.trim().parse::<u64>().map_err(|_| format!("line {lineno}: bad hold end"))?;
                let parts: Vec<&str> = intent.split(',').map(str::trim).collect();
                if parts.len() != 3 {
                    return Err(format!("line {lineno}: hold intent needs F,T,R, got '{intent}'"));
                }
                let f = parts[0].parse::<i8>().map_err(|_| format!("line {lineno}: bad hold F"))?;
                let t = parts[1].parse::<i8>().map_err(|_| format!("line {lineno}: bad hold T"))?;
                let r = parts[2].parse::<i8>().map_err(|_| format!("line {lineno}: bad hold R"))?;
                b.holds.push(([f, t, r], from, Some(to)));
            }
            "expect" => b.expect = Expect::parse(val).map_err(|e| format!("line {lineno}: {e}"))?,
            "timeout" => {
                let secs = val.parse::<u64>().map_err(|_| format!("line {lineno}: bad timeout '{val}'"))?;
                b.timeout_updates = secs.saturating_mul(15);
            }
            other => return Err(format!("line {lineno}: unknown key '{other}'")),
        }
    }
    if let Some(b) = current.take() {
        out.push(b.finish()?);
    }
    Ok(out)
}

fn parse_bool(val: &str, lineno: usize) -> Result<bool, String> {
    match val.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Ok(true),
        "false" | "0" | "no" | "off" => Ok(false),
        other => Err(format!("line {lineno}: expected true|false, got '{other}'")),
    }
}

struct ScenarioBuilder {
    name: String,
    lineno: usize,
    world: Option<String>,
    begin: bool,
    no_ai: bool,
    god: bool,
    at: Option<[f32; 3]>,
    item: Option<String>,
    cmds: Vec<(String, u64)>,
    clicks: Vec<(String, u64)>,
    holds: Vec<([i8; 3], u64, Option<u64>)>,
    expect: Expect,
    timeout_updates: u64,
    save_reload: bool,
}

impl ScenarioBuilder {
    fn new(name: String, lineno: usize) -> Self {
        ScenarioBuilder {
            name,
            lineno,
            world: None,
            begin: false,
            no_ai: true,
            god: true,
            at: None,
            item: None,
            cmds: Vec::new(),
            clicks: Vec::new(),
            holds: Vec::new(),
            expect: Expect::Unlock,
            timeout_updates: DEFAULT_TIMEOUT_UPDATES,
            save_reload: false,
        }
    }

    fn finish(self) -> Result<Scenario, String> {
        let Some(world) = self.world else {
            return Err(format!("line {}: scenario '{}' is missing required 'world'", self.lineno, self.name));
        };
        Ok(Scenario {
            name: self.name,
            world,
            begin: self.begin,
            no_ai: self.no_ai,
            god: self.god,
            at: self.at,
            item: self.item,
            cmds: self.cmds,
            clicks: self.clicks,
            holds: self.holds,
            expect: self.expect,
            timeout_updates: self.timeout_updates,
            save_reload: self.save_reload,
        })
    }
}

/// Snapshot passed to the pure watchdog transition function each update.
#[derive(Clone, Debug)]
pub struct WatchSample {
    pub updates: u64,
    pub hands_off: bool,
    pub connor_free: bool,
    pub connor_talking: bool,
    pub camera_following: bool,
    pub quiescent: bool,
    /// Horizontal distance to `walkTo` target, if `AutoKind::Walk` is active.
    pub walk_dist: Option<f32>,
    pub new_error: Option<String>,
    pub expect: Expect,
    pub timeout_updates: u64,
    pub last_trigger_update: u64,
    pub require_trigger: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Pass(&'static str, String),
    Fail(&'static str, String),
}

/// Pure per-update watchdog state machine (easy to unit-test without Bevy).
#[derive(Default, Clone, Debug)]
pub struct WatchdogState {
    pub saw_hands_off: bool,
    pub hands_off_updates: u64,
    pub quiescent_updates: u32,
    pub settle_updates: u32,
    pub walk_best_dist: Option<f32>,
    pub walk_stalled_updates: u32,
}

impl WatchdogState {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn tick(&mut self, s: &WatchSample) -> Option<Verdict> {
        if let Some(err) = &s.new_error {
            return Some(Verdict::Fail("ERROR", err.clone()));
        }
        if s.updates > s.timeout_updates {
            return Some(Verdict::Fail(
                "TIMEOUT",
                format!("exceeded {} updates (hands_off={}, saw_hands_off={})", s.timeout_updates, s.hands_off, self.saw_hands_off),
            ));
        }

        if s.hands_off {
            self.saw_hands_off = true;
            self.hands_off_updates += 1;
            self.settle_updates = 0;

            if let Some(d) = s.walk_dist {
                match self.walk_best_dist {
                    Some(best) if d + 5.0 < best => {
                        self.walk_best_dist = Some(d);
                        self.walk_stalled_updates = 0;
                    }
                    None => {
                        self.walk_best_dist = Some(d);
                        self.walk_stalled_updates = 0;
                    }
                    Some(_) => {
                        self.walk_stalled_updates += 1;
                        if self.walk_stalled_updates >= WALK_STUCK_LIMIT {
                            return Some(Verdict::Fail(
                                "WALK_STUCK",
                                format!("walkTo made no progress for {WALK_STUCK_LIMIT} updates (dist={d:.1})"),
                            ));
                        }
                    }
                }
            } else {
                self.walk_best_dist = None;
                self.walk_stalled_updates = 0;
            }

            if s.quiescent {
                self.quiescent_updates += 1;
                if self.quiescent_updates >= QUIESCENT_LIMIT {
                    return Some(Verdict::Fail(
                        "SOFTLOCK",
                        format!("handsOff locked and quiescent for {QUIESCENT_LIMIT} updates"),
                    ));
                }
            } else {
                self.quiescent_updates = 0;
            }
            return None;
        }

        // Not hands_off.
        self.quiescent_updates = 0;
        self.walk_best_dist = None;
        self.walk_stalled_updates = 0;

        if s.expect == Expect::Unlock {
            if self.saw_hands_off {
                if s.connor_free {
                    self.settle_updates += 1;
                    if self.settle_updates >= SETTLE_UPDATES {
                        let note = if s.camera_following {
                            format!("unlocked after {} locked updates", self.hands_off_updates)
                        } else {
                            format!("unlocked after {} locked updates (WARN: camera not following Connor)", self.hands_off_updates)
                        };
                        return Some(Verdict::Pass("UNLOCK", note));
                    }
                } else {
                    self.settle_updates = 0;
                }
            } else if !s.connor_talking && s.require_trigger && s.updates > s.last_trigger_update + NO_TRIGGER_GRACE {
                return Some(Verdict::Fail(
                    "NO_TRIGGER",
                    format!("handsOff never engaged by update {}", s.updates),
                ));
            }
        }
        None
    }
}

#[derive(Clone, Debug)]
enum SaveReloadPhase {
    None,
    WaitingReload { seen_gen: u64, start_update: u64 },
    Settling { remaining: u32 },
}

#[derive(Clone, Debug)]
struct RunRecord {
    name: String,
    world: String,
    passed: bool,
    tag: &'static str,
    updates: u64,
    elapsed_ms: u128,
    detail: String,
}

#[derive(Resource)]
pub struct AuditRunner {
    batch: bool,
    scenarios: Vec<Scenario>,
    index: usize,
    active_gen: Option<u64>,
    watchdog: WatchdogState,
    error_baseline: usize,
    scenario_started: Instant,
    run_started: Instant,
    save_reload: SaveReloadPhase,
    records: Vec<RunRecord>,
    log: Option<Log>,
    finished: bool,
    /// True once the current scenario's inputs have been injected for its world generation.
    inputs_applied_gen: Option<u64>,
    /// True when the single-run watchdog saw no explicit trigger (wait passively for handsOff).
    require_trigger: bool,
    /// Tracks whether `menu.state.open` was open at startup (not treated as `kill_game`).
    menu_was_open: bool,
    /// Pending scenario reload delay to allow logs/resources to flush cleanly.
    pending_advance: bool,
    last_updates: u64,
}

impl AuditRunner {
    pub fn single(world: String, last_trigger_update: u64, begin: bool, require_trigger: bool) -> Self {
        let log = Log::create("cutscene-audit-run").ok();
        let scenario = Scenario {
            name: format!("single:{world}"),
            world,
            begin,
            no_ai: true,
            god: true,
            at: None,
            item: None,
            cmds: Vec::new(),
            clicks: Vec::new(),
            holds: Vec::new(),
            expect: Expect::Unlock,
            timeout_updates: DEFAULT_TIMEOUT_UPDATES,
            save_reload: false,
        };
        // Adjust last trigger via a synthetic cmd marker? Store explicitly in field instead.
        let mut s = scenario;
        if last_trigger_update > 0 {
            s.cmds.push((String::new(), last_trigger_update));
        }
        let now = Instant::now();
        AuditRunner {
            batch: false,
            scenarios: vec![s],
            index: 0,
            active_gen: None,
            watchdog: WatchdogState::default(),
            error_baseline: 0,
            scenario_started: now,
            run_started: now,
            save_reload: SaveReloadPhase::None,
            records: Vec::new(),
            log,
            finished: false,
            inputs_applied_gen: Some(u64::MAX), // single mode keeps CLI resources as passed
            require_trigger,
            menu_was_open: false,
            pending_advance: false,
            last_updates: 0,
        }
    }

    pub fn from_file(path: &Path) -> Result<(Self, Scenario), String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read audit manifest '{}': {e}", path.display()))?;
        let scenarios = parse_manifest(&text)?;
        if scenarios.is_empty() {
            return Err(format!("audit manifest '{}' has no [scenario] sections", path.display()));
        }
        let first = scenarios[0].clone();
        let mut log = Log::create("cutscene-audit-run").ok();
        if let Some(l) = log.as_mut() {
            l.summary(format!(
                "cutscene-audit-run: {} scenario(s) from {}",
                scenarios.len(),
                path.display()
            ));
        }
        let now = Instant::now();
        Ok((
            AuditRunner {
                batch: true,
                scenarios,
                index: 0,
                active_gen: None,
                watchdog: WatchdogState::default(),
                error_baseline: 0,
                scenario_started: now,
                run_started: now,
                save_reload: SaveReloadPhase::None,
                records: Vec::new(),
                log,
                finished: false,
                inputs_applied_gen: None,
                require_trigger: true,
                menu_was_open: false,
                pending_advance: false,
                last_updates: 0,
            },
            first,
        ))
    }

    fn current(&self) -> &Scenario {
        &self.scenarios[self.index]
    }

    fn say(&mut self, line: impl AsRef<str>) {
        let s = line.as_ref();
        if let Some(l) = self.log.as_mut() {
            l.summary(s);
        } else {
            println!("{s}");
        }
    }

    fn detail(&mut self, line: impl AsRef<str>) {
        if let Some(l) = self.log.as_mut() {
            l.detail(line);
        }
    }

    fn record_verdict(
        &mut self,
        verdict: Verdict,
        updates: u64,
        diag: Option<Diagnostic>,
        shared: &Shared,
    ) {
        let sc = self.current().clone();
        let elapsed_ms = self.scenario_started.elapsed().as_millis();
        let (passed, tag, detail) = match verdict {
            Verdict::Pass(t, d) => (true, t, d),
            Verdict::Fail(t, d) => (false, t, d),
        };
        if !passed {
            shared.audit_failed.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let status = if passed { "PASS" } else { "FAIL" };
        let line = format!(
            "audit: [{status}] {} ({}) tag={tag} updates={updates} real_ms={elapsed_ms} -- {detail}",
            sc.name, sc.world
        );
        self.say(&line);
        shared.log.lock().unwrap().summary(&line);
        if let Some(d) = diag {
            let dump = format!(
                "  diag: update={} hands_off_updates={} connor_mode={:?} pos=({:.0},{:.0},{:.0}) end_loop={:?} notify={:?}",
                d.updates, d.hands_off_updates, d.connor_mode, d.pos[0], d.pos[1], d.pos[2], d.end_loop, d.notify
            );
            self.detail(&dump);
            shared.log.lock().unwrap().summary(&dump);
            for l in &d.recent {
                self.detail(format!("    last: {l}"));
            }
        }
        self.records.push(RunRecord {
            name: sc.name,
            world: sc.world,
            passed,
            tag,
            updates,
            elapsed_ms,
            detail,
        });
        self.pending_advance = true;
    }

    fn finish_or_next(
        &mut self,
        world_change: &mut WorldChange,
        exit: &mut MessageWriter<AppExit>,
        shared: &Shared,
    ) {
        self.pending_advance = false;
        if self.batch && self.index + 1 < self.scenarios.len() {
            self.index += 1;
            let next = self.current().clone();
            self.watchdog.reset();
            self.save_reload = SaveReloadPhase::None;
            self.active_gen = None;
            self.inputs_applied_gen = None;
            self.scenario_started = Instant::now();
            self.error_baseline = 0;
            world_change.start_audit_world(
                next.world.clone(),
                next.at,
                !next.begin,
                next.item.clone(),
                format!("audit scenario {}", next.name),
            );
            return;
        }
        self.finished = true;
        let passed = self.records.iter().filter(|r| r.passed).count();
        let failed = self.records.len().saturating_sub(passed);
        let total_ms = self.run_started.elapsed().as_millis();
        self.detail("\n=== SCORECARD ===");
        for r in self.records.clone() {
            let st = if r.passed { "PASS" } else { "FAIL" };
            self.detail(format!(
                "  [{st}] {:<32} ({:<8}) {:<18} updates={:<5} ms={:<5} {}",
                r.name, r.world, r.tag, r.updates, r.elapsed_ms, r.detail
            ));
        }
        let summary = format!(
            "audit: DONE {passed} passed, {failed} failed, total real_ms={total_ms}"
        );
        self.say(&summary);
        shared.log.lock().unwrap().summary(&summary);
        if failed == 0 {
            exit.write(AppExit::Success);
        } else {
            shared.audit_failed.store(true, std::sync::atomic::Ordering::Relaxed);
            exit.write(AppExit::error());
        }
    }
}

struct Diagnostic {
    updates: u64,
    hands_off_updates: u64,
    connor_mode: Mode,
    pos: [f32; 3],
    end_loop: Vec<(String, String)>,
    notify: Vec<(String, Vec<String>)>,
    recent: Vec<String>,
}

fn player_playing_once(p: &NamedAnimPlayer) -> bool {
    if !p.playing {
        return false;
    }
    p.detached_current
        .as_ref()
        .or_else(|| p.movements.get(p.current))
        .is_some_and(|m| !m.repeat)
}

fn has_busy_scripted_anim(sim: &DoorSim, connor: &ConnorSim) -> bool {
    for actor_lc in sim.active.world.end_loop_listeners.keys() {
        if actor_lc == "connor" {
            if connor.walker.mode == Mode::Special {
                return true;
            }
            continue;
        }
        if sim
            .active
            .world
            .doors
            .iter()
            .any(|d| d.door.player.name.eq_ignore_ascii_case(actor_lc) && player_playing_once(&d.door.player))
        {
            return true;
        }
        if sim
            .active
            .world
            .objects
            .iter()
            .any(|o| o.player.name.eq_ignore_ascii_case(actor_lc) && player_playing_once(&o.player))
        {
            return true;
        }
        if sim
            .active
            .world
            .anims
            .iter()
            .any(|a| !a.gone && a.player.name.eq_ignore_ascii_case(actor_lc) && player_playing_once(&a.player))
        {
            return true;
        }
    }
    // Also treat any live scripted door/object/anim playing a play-once
    // movement as busy: they fire `EndLoop` to their own script without
    // needing `getEndLoop` (including characters running `KQAnimPlayEvent` in
    // `State::Wait` or dying in `State::Die`). Unscripted wandering monsters
    // have `script.is_none()`.
    if sim
        .active
        .world
        .doors
        .iter()
        .any(|d| d.script.is_some() && player_playing_once(&d.door.player))
    {
        return true;
    }
    if sim
        .active
        .world
        .objects
        .iter()
        .any(|o| o.script.is_some() && player_playing_once(&o.player))
    {
        return true;
    }
    if sim
        .active
        .world
        .anims
        .iter()
        .any(|a| !a.gone && a.script.is_some() && player_playing_once(&a.player))
    {
        return true;
    }
    false
}

fn build_diag(sim: &DoorSim, connor: &ConnorSim, updates: u64, hands_off_updates: u64) -> Diagnostic {
    let recent_start = sim.recent_log.len().saturating_sub(15);
    Diagnostic {
        updates,
        hands_off_updates,
        connor_mode: connor.walker.mode,
        pos: connor.mover.position,
        end_loop: sim
            .active
            .world
            .end_loop_listeners
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        notify: sim
            .active
            .world
            .notify
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        recent: sim.recent_log.iter().skip(recent_start).cloned().collect(),
    }
}

/// Clears and populates per-scenario test input resources when a batch world loads.
#[allow(clippy::too_many_arguments)]
fn apply_scenario_inputs(
    runner: &mut AuditRunner,
    generation: u64,
    console_at: &mut ConsoleAt,
    click_at: &mut ClickAt,
    hold_intent: &mut HoldIntent,
    command_at: &mut CommandAt,
    special_at: &mut SpecialAt,
    jump_at: &mut JumpAt,
    turn_at: &mut TurnAt,
    start_lift: &mut StartLift,
    start_at: &mut StartAt,
    aim_at: &mut AimAt,
    swing_at: &mut SwingAt,
    held_item: &mut HeldItem,
    ai_off: &mut AiOff,
    god_start: &mut GodStart,
) {
    if !runner.batch || runner.inputs_applied_gen == Some(generation) {
        return;
    }
    let sc = runner.current().clone();
    console_at.0 = sc.cmds;
    click_at.0 = sc.clicks;
    hold_intent.0 = sc.holds;
    command_at.0.clear();
    special_at.0 = None;
    jump_at.0.clear();
    turn_at.0 = None;
    start_lift.0 = None;
    start_at.0 = sc.at;
    aim_at.0.clear();
    swing_at.0.clear();
    held_item.0 = None;
    held_item.1 = None;
    ai_off.0 = sc.no_ai;
    god_start.0 = sc.god;
    runner.inputs_applied_gen = Some(generation);
}

/// FixedUpdate watchdog step (runs after `anim_step` and `gui_step`).
#[allow(clippy::too_many_arguments)]
pub fn audit_step(
    runner: Option<ResMut<AuditRunner>>,
    sim: Option<Res<DoorSim>>,
    connor: Option<Res<ConnorSim>>,
    game_cam: Option<Res<GameCam>>,
    mut world_change: ResMut<WorldChange>,
    mut console_at: ResMut<ConsoleAt>,
    (mut click_at, mut hold_intent, mut command_at, mut special_at): (
        ResMut<ClickAt>,
        ResMut<HoldIntent>,
        ResMut<CommandAt>,
        ResMut<SpecialAt>,
    ),
    (mut jump_at, mut turn_at, mut start_lift, mut start_at, mut aim_at, mut swing_at, mut held_item, mut ai_off, mut god_start): (
        ResMut<JumpAt>,
        ResMut<TurnAt>,
        ResMut<StartLift>,
        ResMut<StartAt>,
        ResMut<AimAt>,
        ResMut<SwingAt>,
        ResMut<HeldItem>,
        ResMut<AiOff>,
        ResMut<GodStart>,
    ),
    shared: Res<Shared>,
) {
    let (Some(mut runner), Some(sim), Some(connor)) = (runner, sim, connor) else { return };
    if runner.finished || runner.pending_advance {
        return;
    }

    let gen = world_change.generation;
    // Handle `save_reload` reload completion separately.
    if let SaveReloadPhase::WaitingReload { seen_gen, start_update } = runner.save_reload.clone() {
        if gen != seen_gen {
            runner.save_reload = SaveReloadPhase::Settling { remaining: SETTLE_UPDATES };
            runner.active_gen = Some(gen);
            return;
        }
        if sim.active.world.updates > start_update + 90 {
            let diag = build_diag(&sim, &connor, sim.active.world.updates, runner.watchdog.hands_off_updates);
            runner.record_verdict(
                Verdict::Fail("RELOAD_TIMEOUT", "save/reload did not switch world generation".into()),
                sim.active.world.updates,
                Some(diag),
                &shared,
            );
        }
        return;
    }
    if let SaveReloadPhase::Settling { remaining } = runner.save_reload.clone() {
        if connor.hands_off || sim.active.world.connor_hands_off {
            let diag = build_diag(&sim, &connor, sim.active.world.updates, runner.watchdog.hands_off_updates);
            runner.record_verdict(
                Verdict::Fail("RELOAD_LOCKED", "handsOff stayed or became true after save/reload".into()),
                sim.active.world.updates,
                Some(diag),
                &shared,
            );
            return;
        }
        if remaining <= 1 {
            let locked = runner.watchdog.hands_off_updates;
            runner.record_verdict(
                Verdict::Pass("UNLOCK+SAVE/RELOAD", format!("unlocked after {locked} locked updates and stayed unlocked after reload")),
                sim.active.world.updates,
                None,
                &shared,
            );
            return;
        }
        runner.save_reload = SaveReloadPhase::Settling { remaining: remaining - 1 };
        return;
    }

    if runner.active_gen != Some(gen) {
        runner.active_gen = Some(gen);
        runner.error_baseline = sim.error_log.len();
        runner.watchdog.reset();
        runner.scenario_started = Instant::now();
        apply_scenario_inputs(
            &mut runner,
            gen,
            &mut console_at,
            &mut click_at,
            &mut hold_intent,
            &mut command_at,
            &mut special_at,
            &mut jump_at,
            &mut turn_at,
            &mut start_lift,
            &mut start_at,
            &mut aim_at,
            &mut swing_at,
            &mut held_item,
            &mut ai_off,
            &mut god_start,
        );
    }

    let updates = sim.active.world.updates;
    runner.last_updates = updates;
    let sc = runner.current().clone();
    let hands_off = connor.hands_off || sim.active.world.connor_hands_off;

    // `Expect::GoWorld`: capture target request before `world_change_step` runs it.
    if sc.expect == Expect::GoWorld {
        if let Some(req) = world_change.asked.take() {
            runner.record_verdict(
                Verdict::Pass("GOWORLD", format!("world change requested -> {}", req.world)),
                updates,
                None,
                &shared,
            );
            return;
        }
    }

    // `Expect::Death`: check Connor mover state.
    if sc.expect == Expect::Death && connor.mover.state == MoverState::Dead {
        runner.record_verdict(Verdict::Pass("DEATH", "Connor reached State::Dead".into()), updates, None, &shared);
        return;
    }

    let new_error = sim.error_log.get(runner.error_baseline).cloned();
    let quiescent = sim.active.world.queue.is_empty()
        && !sim.active.world.talk.is_busy()
        && !game_cam.as_ref().is_some_and(|c| c.is_flying())
        && connor.walker.auto.is_none()
        && !has_busy_scripted_anim(&sim, &connor);
    let walk_dist = connor.walker.auto.as_ref().and_then(|a| {
        if matches!(a.kind, AutoKind::Walk { .. }) {
            let dx = a.target[0] - connor.mover.position[0];
            let dy = a.target[1] - connor.mover.position[1];
            Some((dx * dx + dy * dy).sqrt())
        } else {
            None
        }
    });
    let sample = WatchSample {
        updates,
        hands_off,
        connor_free: connor.walker.mode == Mode::Free,
        connor_talking: connor.walker.mode == Mode::Talk || sim.active.world.talk.is_busy(),
        camera_following: game_cam.as_ref().is_some_and(|c| c.following),
        quiescent,
        walk_dist,
        new_error,
        expect: sc.expect,
        timeout_updates: sc.timeout_updates,
        last_trigger_update: sc.last_trigger_update(),
        require_trigger: runner.require_trigger,
    };

    if let Some(verdict) = runner.watchdog.tick(&sample) {
        if matches!(verdict, Verdict::Pass("UNLOCK", _)) && sc.save_reload {
            console_at.0.push(("save audit_tmp".into(), updates + 1));
            console_at.0.push(("load audit_tmp".into(), updates + 6));
            runner.save_reload = SaveReloadPhase::WaitingReload { seen_gen: gen, start_update: updates };
            return;
        }
        let diag = if matches!(verdict, Verdict::Fail(..)) {
            Some(build_diag(&sim, &connor, updates, runner.watchdog.hands_off_updates))
        } else {
            None
        };
        runner.record_verdict(verdict, updates, diag, &shared);
    }
}

/// Update step that catches modal pauses (`Expect::Credits`, death menu,
/// unexpected Main Menu, portal Yes/No prompt) and drives transitions between
/// batch scenarios.
pub fn audit_advance_step(
    runner: Option<ResMut<AuditRunner>>,
    mut menu: Option<ResMut<MenuView>>,
    sim: Option<Res<DoorSim>>,
    mut world_change: ResMut<WorldChange>,
    mut exit: MessageWriter<AppExit>,
    shared: Res<Shared>,
) {
    let Some(mut runner) = runner else { return };
    if runner.finished {
        return;
    }

    if !runner.pending_advance {
        let sc = runner.current().clone();
        if let Some(m) = menu.as_deref() {
            let opened = m.state.open && !runner.menu_was_open;
            if sc.expect == Expect::Credits && (m.credits_state.is_some() || m.pending_credits || opened) {
                let u = runner.last_updates;
                runner.record_verdict(
                    Verdict::Pass("CREDITS", "credits/killGame triggered".into()),
                    u,
                    None,
                    &shared,
                );
            } else if opened {
                let u = runner.last_updates;
                if sc.expect == Expect::Death {
                    runner.record_verdict(
                        Verdict::Pass("DEATH", "death menu opened".into()),
                        u,
                        None,
                        &shared,
                    );
                } else {
                    runner.record_verdict(
                        Verdict::Fail("DIED_OR_MENU", "Main Menu opened unexpectedly during scenario".into()),
                        u,
                        None,
                        &shared,
                    );
                }
            }
            runner.menu_was_open = m.state.open;
        }
        if !runner.pending_advance && sim.as_deref().is_some_and(|s| s.active.world.portal_asking()) {
            let u = runner.last_updates;
            if sc.expect == Expect::GoWorld {
                runner.record_verdict(
                    Verdict::Pass("PORTAL_ASK", "portal Yes/No popup opened".into()),
                    u,
                    None,
                    &shared,
                );
            } else {
                runner.record_verdict(
                    Verdict::Fail("PORTAL_POPUP", "portal Yes/No popup paused the game".into()),
                    u,
                    None,
                    &shared,
                );
            }
        }
    }

    if runner.pending_advance {
        if let Some(m) = menu.as_deref_mut() {
            m.state.open = false;
            m.credits_state = None;
            m.pending_credits = false;
        }
        runner.menu_was_open = false;
        runner.finish_or_next(&mut world_change, &mut exit, &shared);
    }
}

/// Also keeps `WorldChange::asked` watched in Update if a `goworld` request happens outside FixedUpdate.
pub fn audit_batch_input_sync(
    runner: Option<ResMut<AuditRunner>>,
    world_change: Res<WorldChange>,
    mut console_at: ResMut<ConsoleAt>,
    (mut click_at, mut hold_intent, mut command_at, mut special_at): (
        ResMut<ClickAt>,
        ResMut<HoldIntent>,
        ResMut<CommandAt>,
        ResMut<SpecialAt>,
    ),
    (mut jump_at, mut turn_at, mut start_lift, mut start_at, mut aim_at, mut swing_at, mut held_item, mut ai_off, mut god_start): (
        ResMut<JumpAt>,
        ResMut<TurnAt>,
        ResMut<StartLift>,
        ResMut<StartAt>,
        ResMut<AimAt>,
        ResMut<SwingAt>,
        ResMut<HeldItem>,
        ResMut<AiOff>,
        ResMut<GodStart>,
    ),
) {
    let Some(mut runner) = runner else { return };
    if runner.batch && !runner.finished && world_change.is_playing() {
        apply_scenario_inputs(
            &mut runner,
            world_change.generation,
            &mut console_at,
            &mut click_at,
            &mut hold_intent,
            &mut command_at,
            &mut special_at,
            &mut jump_at,
            &mut turn_at,
            &mut start_lift,
            &mut start_at,
            &mut aim_at,
            &mut swing_at,
            &mut held_item,
            &mut ai_off,
            &mut god_start,
        );
    }
}

/// Keep unused-import-free placeholder for VecDeque if needed by callers.
#[allow(dead_code)]
fn _unused(_: VecDeque<String>) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_manifest_supports_multiple_sections_and_options() {
        let txt = "
# comment
[intro]
world = Daventry
begin = true
timeout = 90
expect = unlock

[masktrap_no_armor]
world = temple2
no_ai = true
god = true
at = 87500,86167,-1.61
item = Ladle
cmd = 5: sendEvent 0 gldchest KQCueEvent 10 0 On
click = 10: gldchest
hold = 12..30: 1,0,0
save_reload = true
expect = unlock
";
        let list = parse_manifest(txt).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "intro");
        assert!(list[0].begin);
        assert_eq!(list[0].timeout_updates, 90 * 15);
        assert_eq!(list[1].name, "masktrap_no_armor");
        assert_eq!(list[1].world, "temple2");
        assert_eq!(list[1].at, Some([87500.0, 86167.0, -1.61]));
        assert_eq!(list[1].item.as_deref(), Some("Ladle"));
        assert_eq!(list[1].cmds, vec![("sendEvent 0 gldchest KQCueEvent 10 0 On".into(), 5)]);
        assert_eq!(list[1].clicks, vec![("gldchest".into(), 10)]);
        assert_eq!(list[1].holds, vec![([1, 0, 0], 12, Some(30))]);
        assert!(list[1].save_reload);
    }

    #[test]
    fn parse_manifest_rejects_invalid_entries() {
        assert!(parse_manifest("[no_world]\nbegin = true\n").is_err());
        assert!(parse_manifest("[bad]\nworld = Daventry\nexpect = maybe\n").is_err());
        assert!(parse_manifest("[bad]\nworld = Daventry\nhold = 1-5: 1,0,0\n").is_err());
    }

    fn base_sample(updates: u64) -> WatchSample {
        WatchSample {
            updates,
            hands_off: false,
            connor_free: true,
            connor_talking: false,
            camera_following: true,
            quiescent: false,
            walk_dist: None,
            new_error: None,
            expect: Expect::Unlock,
            timeout_updates: 1800,
            last_trigger_update: 5,
            require_trigger: true,
        }
    }

    #[test]
    fn watchdog_detects_softlock_unlock_no_trigger_timeout_and_error() {
        // Quiescent softlock
        let mut wd = WatchdogState::default();
        let mut res = None;
        for u in 1..=QUIESCENT_LIMIT as u64 {
            let mut s = base_sample(u);
            s.hands_off = true;
            s.quiescent = true;
            res = wd.tick(&s);
        }
        assert!(matches!(res, Some(Verdict::Fail("SOFTLOCK", _))));

        // Clean unlock after settle
        let mut wd = WatchdogState::default();
        let mut s = base_sample(5);
        s.hands_off = true;
        assert!(wd.tick(&s).is_none());
        let mut res = None;
        for u in 6..=6 + SETTLE_UPDATES as u64 {
            res = wd.tick(&base_sample(u));
        }
        assert!(matches!(res, Some(Verdict::Pass("UNLOCK", _))));

        // No trigger
        let mut wd = WatchdogState::default();
        assert!(matches!(
            wd.tick(&base_sample(5 + NO_TRIGGER_GRACE + 1)),
            Some(Verdict::Fail("NO_TRIGGER", _))
        ));

        // No trigger deferred while Connor is talking (conversation-first cutscenes)
        let mut wd = WatchdogState::default();
        let mut talking = base_sample(5 + NO_TRIGGER_GRACE + 10);
        talking.connor_talking = true;
        assert!(wd.tick(&talking).is_none());
        let mut done_talking = base_sample(5 + NO_TRIGGER_GRACE + 11);
        done_talking.connor_talking = false;
        assert!(matches!(wd.tick(&done_talking), Some(Verdict::Fail("NO_TRIGGER", _))));

        // Walk stuck
        let mut wd = WatchdogState::default();
        let mut res = None;
        for u in 1..=(WALK_STUCK_LIMIT as u64 + 1) {
            let mut s = base_sample(u);
            s.hands_off = true;
            s.walk_dist = Some(500.0);
            res = wd.tick(&s);
        }
        assert!(matches!(res, Some(Verdict::Fail("WALK_STUCK", _))));

        // Script error & timeout
        let mut wd = WatchdogState::default();
        let mut s = base_sample(10);
        s.new_error = Some("ERROR boom".into());
        assert!(matches!(wd.tick(&s), Some(Verdict::Fail("ERROR", _))));
        let s = base_sample(1801);
        assert!(matches!(wd.tick(&s), Some(Verdict::Fail("TIMEOUT", _))));
    }
}
