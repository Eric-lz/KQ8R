//! World-specific puzzle and special interactions (tower skeleton, river paddle, boulder, rocks, swamp tiles).

use super::*;

impl Active {
    /// T-4a (`fighting.md` 7a): a `StateChange` to a tower skeleton: the
    /// greeting the first time Connor gets off a rope (4096), the ranged
    /// line when a weapon swap (32) ends with a ranged weapon ready.
    /// `false`: not a tower skeleton's.
    pub(super) fn tower_hears(&mut self, e: &Pending, from: &str) -> bool {
        use crate::tower_skeleton as ts;
        let Some(j) = self.world.character_index(&e.target) else { return false };
        let name = self.world.anims[j].player.name.clone();
        let ranged = self.world.weapon_mode == crate::weapons::WeaponMode::Ranged;
        let camera = self.world.camera_at;
        let (p, r) = (self.world.anims[j].player.base.position, self.world.anims[j].player.base.rotation);
        let Some(t) = self.world.anims[j].character.as_deref_mut().and_then(|c| c.tower.as_mut()) else { return false };
        let word = |k: usize| e.data.get(k).map(String::as_str).unwrap_or("");
        let at = format!("StateChange {} to {name}{from}", e.data.join(" "));
        let mut lines = Vec::new();
        let what = if !word(0).eq_ignore_ascii_case(CONNOR) {
            "not Connor's: nothing".to_string()
        } else if word(1) == ts::CONNOR_ROPE_STATE && word(2) != ts::CONNOR_ROPE_STATE && !t.greeted && t.fall.is_none() {
            t.greeted = true;
            t.greeting = true;
            t.camera_back = camera;
            let (n, v, c) = ts::GREETING;
            // Q195 c: third person, controls off, it plays `Stop`, the
            // camera cut to it + (0, -500, 1,200) in its own axes.
            let (behind, _) = ts::own_axes(&r);
            let cam = [p[0] + ts::GREET_CAMERA[1] * behind[0], p[1] + ts::GREET_CAMERA[1] * behind[1], p[2] + ts::GREET_CAMERA[2]];
            let (tilt, heading) = ts::look_angles(cam, p);
            lines.push("setThirdPerson".to_string());
            lines.push("handsOff 1".to_string());
            lines.push(format!("sendEvent 0 {name} KQAnimPlayEvent Stop"));
            lines.push(format!("move KQCamera 0 {:.0} {:.0} {:.0} {tilt:.4} 0 {heading:.4}", cam[0], cam[1], cam[2]));
            lines.push(format!("KQMonster::speak {name} Connor 2000 {n} {v} {c} 1 1"));
            format!("Connor gets off a rope the first time: the greeting (third person, controls off, 'Stop', the camera cut to ({:.0}, {:.0}, {:.0}) looking at it; the camera's place remembered: {})", cam[0], cam[1], cam[2], camera.map_or("unknown".to_string(), |c| format!("({:.0}, {:.0}, {:.0})", c[0], c[1], c[2])))
        } else if word(1) == ts::CONNOR_SWAP_STATE && ranged && t.fall.is_none() {
            let (n, v, c) = ts::RANGED_LINE;
            lines.push(format!("KQMonster::speak {name} Connor 2000 {n} {v} {c} 1 1"));
            "Connor readies a ranged weapon: its line".to_string()
        } else {
            "nothing (fighting.md 7a)".to_string()
        };
        self.world.fight_note(&name, format!("{at}: {what}"));
        for line in lines {
            let words: Vec<String> = line.split_whitespace().map(str::to_string).collect();
            self.world.note(format!("{at}: {line}"));
            if ScriptHost::world_command(&mut self.world, &words, &at).is_none() {
                self.world.note(format!("{at}: {line}: not a command this world knows; skipped"));
            }
        }
        true
    }

    /// T-4a, U-2 (Q195 c): the greeting's line has ended: the camera
    /// flies back to where it was (no time: distance / 5,000 a second),
    /// looking at it; the music 0.2 s later. The controls stay off until
    /// the flight's end sends Cue 201.
    pub(super) fn tower_greeting_step(&mut self) {
        use crate::tower_skeleton as ts;
        let now = self.world.now();
        let mut runs: Vec<(String, Vec<String>, String)> = Vec::new();
        for j in 0..self.world.anims.len() {
            let name = self.world.anims[j].player.name.clone();
            let talking = self.world.talk.is_talking(&name);
            let a = &mut self.world.anims[j];
            let p = a.player.base.position;
            let Some(t) = a.character.as_deref_mut().and_then(|c| c.tower.as_mut()) else { continue };
            if t.greeting && !talking {
                t.greeting = false;
                t.music_due = Some(now + ts::MUSIC_AFTER);
                let mut lines = Vec::new();
                let what = match t.camera_back {
                    Some(c) => {
                        lines.push(format!("KQCamera::addCamLoc {:.0} {:.0} {:.0} 1", c[0], c[1], c[2]));
                        lines.push(format!("KQCamera::flyToCamLoc {:.0} {:.0} {:.0}", p[0], p[1], p[2]));
                        format!("its line ended: the camera flies back to ({:.0}, {:.0}, {:.0}), looking at it; the music {} in {} s", c[0], c[1], c[2], ts::MUSIC, ts::MUSIC_AFTER)
                    }
                    None => {
                        // Ours: with no flight there is no Cue 201, so the
                        // controls come back here.
                        lines.push("handsOff 0".to_string());
                        format!("its line ended: the camera's place was not known: no flight back (so no Cue 201), controls on (ours); the music {} in {} s", ts::MUSIC, ts::MUSIC_AFTER)
                    }
                };
                runs.push((name, lines, what));
            } else if t.music_due.is_some_and(|d| now + 1e-6 >= d) {
                t.music_due = None;
                runs.push((name, vec![format!("KQMusic::push {}", ts::MUSIC)], format!("the music {}", ts::MUSIC)));
            }
        }
        for (name, lines, what) in runs {
            let at = format!("{name}'s greeting (fighting.md 7a)");
            self.world.fight_note(&name, format!("{at}: {what}"));
            self.run_lines(&lines, &at);
        }
    }

    /// U-2 (`fighting.md` 7a, Q195 a, d): Cue 201 to the tower skeleton.
    /// Before its greeting: nothing. After: the camera follows Connor,
    /// the controls and first person come back, its alarm radius becomes
    /// `realAlarm`; with Connor invisible it says 2000/16/0/98.
    pub(super) fn tower_cue201(&mut self, j: usize, from: &str) {
        let invisible = self.world.connor_invisible();
        let a = &mut self.world.anims[j];
        let name = a.player.name.clone();
        let Some(c) = a.character.as_deref_mut() else { return };
        let Some(t) = c.tower.as_ref() else { return };
        let at = format!("KQCueEvent 201 to {name}{from}");
        if !t.greeted || t.greeting {
            let why = if t.greeting { "its greeting is still under way" } else { "before its greeting" };
            self.world.fight_note(&name, format!("{at}: {why}: nothing (fighting.md 7a)"));
            return;
        }
        let real = t.real_alarm;
        let old = c.ai.as_mut().map(|ai| std::mem::replace(&mut ai.settings.alarm_radius, real));
        // The tower's one-time alarm speech is complete only after the return flight.
        self.world.alarm_spoken.insert(name.to_ascii_lowercase());
        let mut lines = vec!["KQCamera::follow Connor".to_string(), "handsOff 0".to_string(), "setThirdPerson".to_string()];
        if invisible {
            let (n, v, k) = crate::tower_skeleton::INVISIBLE_LINE;
            lines.push(format!("KQMonster::speak {name} Connor 2000 {n} {v} {k} 1 1"));
        }
        self.world.fight_note(&name, format!("{at}: after its greeting: the camera follows Connor, controls on, first person allowed; alarm radius {} -> {real} (realAlarm){} (fighting.md 7a)", old.map_or("unknown".to_string(), |o| o.to_string()), if invisible { "; Connor is invisible: its line 16/0/98" } else { "" }));
        self.run_lines(&lines, &at);
    }

    /// T-3: the lines the world queued for a tower skeleton's fall, as
    /// script commands.
    pub(super) fn run_tower_lines(&mut self) {
        for (line, at) in std::mem::take(&mut self.world.tower_lines) {
            let words: Vec<String> = line.split_whitespace().map(str::to_string).collect();
            self.world.note(format!("{at}: {line}"));
            if ScriptHost::world_command(&mut self.world, &words, &at).is_none() {
                self.world.note(format!("{at}: {line}: not a command this world knows; skipped"));
            }
        }
    }

    /// T-3 (`fighting.md` 7a "Dying", steps 2-5): a stage of the tower
    /// skeleton's fall ended; the next starts. Camera spots are in its own
    /// axes ("behind" its +Y, "side" its +X: our reading).
    pub(super) fn tower_fall_next(&mut self, i: usize, now: f64) {
        use crate::tower_skeleton as ts;
        let a = &mut self.world.anims[i];
        let name = a.player.name.clone();
        let (p, r) = (a.player.base.position, a.player.base.rotation);
        let Some(c) = a.character.as_deref_mut() else { return };
        let Some(t) = c.tower.as_mut() else { return };
        let (behind, side) = ts::own_axes(&r);
        let at = |k: f32, v: [f32; 3]| -> [f32; 3] { [p[0] + k * v[0], p[1] + k * v[1], p[2] + k * v[2]] };
        let mut lines: Vec<String> = Vec::new();
        let mut moved = None;
        let (next, note) = match t.fall {
            Some(ts::FallStage::Teeter) => {
                // Step 2: the shot from below, Cue 50 2.18 s later, `die`.
                let mut cam = at(ts::SHOT1_BEHIND, behind);
                cam[2] -= ts::SHOT1_BELOW;
                let look = [cam[0] + ts::SHOT1_LOOK_SHARE * (p[0] - cam[0]), cam[1] + ts::SHOT1_LOOK_SHARE * (p[1] - cam[1]), cam[2] + ts::SHOT1_LOOK_SHARE * (p[2] - cam[2])];
                let (tilt, heading) = ts::look_angles(cam, look);
                lines.push(format!("move KQCamera 0 {:.0} {:.0} {:.0} {tilt:.4} 0 {heading:.4}", cam[0], cam[1], cam[2]));
                lines.push(format!("sendEvent {} {name} KQCueEvent {} 0", ts::CUE50_AFTER_TEETER, ts::CUE_FALL));
                (ts::FallStage::Die, format!("'teeter' ended: camera from below at ({:.0}, {:.0}, {:.0}); Cue 50 in {} s; 'die'", cam[0], cam[1], cam[2], ts::CUE50_AFTER_TEETER))
            }
            Some(ts::FallStage::Die) => {
                // Step 3 (Q196): the shot from its side; moved 600 behind,
                // 3,000 above the camera spot; `fallend` up there.
                let mut g = at(ts::GROUND_BEHIND, behind);
                g[2] = t.fall_ground;
                let cam = [g[0] + ts::SHOT2_SIDE * side[0], g[1] + ts::SHOT2_SIDE * side[1], g[2] + ts::SHOT2_UP];
                let (tilt, heading) = ts::look_angles(cam, g);
                lines.push(format!("move KQCamera 0 {:.0} {:.0} {:.0} {tilt:.4} 0 {heading:.4}", cam[0], cam[1], cam[2]));
                let mut to = at(ts::FALLEND_BACK, behind);
                to[2] = cam[2] + ts::FALLEND_ABOVE_CAMERA;
                moved = Some(to);
                (ts::FallStage::Fallend, format!("'die' ended: camera at ({:.0}, {:.0}, {:.0}) looking at the ground point ({:.0}, {:.0}, {:.0}); moved to ({:.0}, {:.0}, {:.0}), {:.0} above that ground; 'fallend'", cam[0], cam[1], cam[2], g[0], g[1], g[2], to[0], to[1], to[2], to[2] - g[2]))
            }
            Some(ts::FallStage::Fallend) => {
                // Step 4: on the ground 1,400 behind (and 5,000 down);
                // it drops what it carries; `die2` there.
                let mut to = at(ts::LAND_BACK, behind);
                to[2] = t.fall_ground;
                moved = Some(to);
                (ts::FallStage::Die2, format!("'fallend' ended: on the ground at ({:.0}, {:.0}, {:.0}), {:.0} down; drops what it carries; 'die2'", to[0], to[1], to[2], p[2] - to[2]))
            }
            Some(ts::FallStage::Die2) => {
                // Step 5: hidden (not drawn, not solid); Cue 50 3 s later.
                c.unborn = true;
                lines.push(format!("sendEvent {} {name} KQCueEvent {} 0", ts::CUE50_AFTER_LAST, ts::CUE_FALL));
                (ts::FallStage::Waiting, format!("'die2' ended: hidden (not drawn, not solid); Cue 50 in {} s", ts::CUE50_AFTER_LAST))
            }
            _ => return,
        };
        t.fall = Some(next);
        if let Some(to) = moved {
            a.player.base.position = to;
            if let Some(m) = c.mover.as_mut() {
                m.position = to;
            }
        }
        if let Some(f) = c.fight.as_mut() {
            f.dying = Some(next.movement().map(str::to_string));
        }
        let started = next.movement().map(|mv| (mv, a.player.start(mv).unknown));
        let at_line = format!("{name} falls (fighting.md 7a)");
        self.world.fight_note(&name, format!("{note}{}", started.filter(|(_, u)| *u).map_or(String::new(), |(mv, _)| format!(" ('{mv}' not in its list: movement 0)"))));
        if next == ts::FallStage::Die2 {
            let before = self.world.items.objects.len();
            self.world.drop_items(i);
            if self.world.items.objects.len() > before {
                if let Some(t) = self.world.anims[i].character.as_deref_mut().and_then(|c| c.tower.as_mut()) {
                    t.dropped = self.world.items.objects.last().map(|o| o.name.clone());
                }
            }
        }
        for line in lines {
            let words: Vec<String> = line.split_whitespace().map(str::to_string).collect();
            self.world.note(format!("{at_line}: {line}"));
            if ScriptHost::world_command(&mut self.world, &words, &at_line).is_none() {
                self.world.note(format!("{at_line}: {line}: not a command this world knows; skipped"));
            }
        }
        let _ = now;
    }

    /// T-3: Cue 50 during the fall: the first says the scream's second
    /// part; the second brings the camera back to Connor with the controls
    /// on, gives the dropped item `chainmal.cs` and finishes the death
    /// (rule 32).
    pub(super) fn tower_cue50(&mut self, j: usize, from: &str) {
        let now = self.world.now();
        let a = &mut self.world.anims[j];
        let name = a.player.name.clone();
        let Some(t) = a.character.as_deref_mut().and_then(|c| c.tower.as_mut()) else { return };
        t.cue50s += 1;
        let (first, dropped) = (t.cue50s == 1, t.dropped.clone());
        let at = format!("KQCueEvent 50 to {name}{from}");
        let lines: Vec<String> = if first {
            vec![format!("KQMonster::speak {name} {name} 2000 16 12 22 2 2")]
        } else {
            // Q195 b, Q197: a cut to Connor + (0, -5,000, 1,000) in his own axes,
            // looking at him; then the camera follows him; controls on, first
            // person allowed, and `KQMusic::pop mtower.aud` queued 0.2 s later.
            let (h, c) = (self.world.connor_heading, self.world.connor_at.unwrap_or([0.0; 3]));
            let (o, up) = (crate::tower_skeleton::BACK_TO_CONNOR[1], crate::tower_skeleton::BACK_TO_CONNOR[2]);
            let cam = [c[0] - o * h.sin(), c[1] + o * h.cos(), c[2] + up];
            let (tilt, heading) = crate::tower_skeleton::look_angles(cam, c);
            vec![
                format!("move KQCamera 0 {:.0} {:.0} {:.0} {tilt:.4} 0 {heading:.4}", cam[0], cam[1], cam[2]),
                "KQCamera::follow Connor".to_string(),
                "handsOff 0".to_string(),
                "setThirdPerson".to_string(),
                format!("KQMusic::pop {}", crate::tower_skeleton::MUSIC),
            ]
        };
        self.world.fight_note(&name, format!("{at}: {}", if first { "the scream's second part (fighting.md 7a step 2)" } else { "the camera cut to Connor + (0, -5,000, 1,000) in his axes, then follows him; controls on, first person allowed; KQMusic::pop mtower.aud queued 0.2 s later; its death finishes (7a step 5, rule 32, Q197)" }));
        for line in lines {
            let words: Vec<String> = line.split_whitespace().map(str::to_string).collect();
            self.world.note(format!("{at}: {line}"));
            if ScriptHost::world_command(&mut self.world, &words, &at).is_none() {
                self.world.note(format!("{at}: {line}: not a command this world knows; skipped"));
            }
        }
        if !first {
            if let Some(d) = dropped {
                if let Some(o) = self.world.items.objects.iter_mut().find(|o| o.name.eq_ignore_ascii_case(&d)) {
                    o.script = Some(crate::tower_skeleton::DROP_SCRIPT.to_string());
                    self.world.fight_note(&name, format!("its dropped {d} gets the script {} (7a)", crate::tower_skeleton::DROP_SCRIPT));
                }
            }
            if let Some(t) = self.world.anims[j].character.as_deref_mut().and_then(|c| c.tower.as_mut()) {
                t.fall = None;
            }
            self.world.death_ended(j, now);
        }
    }

    /// A `KQPaddleObject`'s push (`pushing.md` rules 11a–11g, Q173): no
    /// `Push` call; at once, in the rule's order, the steps the class
    /// takes, run as the matching script commands: controls and view,
    /// Connor put beside the paddle by his side of it, the camera, the
    /// collision types, his push movement, then `padpush.cs` /
    /// `padpush2.cs` with `$1` = the paddle.
    pub(crate) fn paddle_push(&mut self, name: &str) {
        let Some(paddle) = self.world.live_clickable(name).map(|i| self.world.clickables[i].placement) else { return };
        let at = format!("{name} ({PADDLE_CLASS} push, pushing.md rule 11)");
        let Some(connor) = self.world.connor_at else {
            self.world.note(format!("{at}: Connor's place not known; nothing"));
            return;
        };
        let p = paddle.position;
        let turn = kq8_data::objects::angles_of(paddle.rotation)[2];
        // Rule 11c, plainly ("Do not reproduce"): which side of the line
        // through the paddle along its facing (turn 0 looks along +y);
        // exactly on it is side A.
        let facing = [-turn.sin(), turn.cos()];
        let to = [connor[0] - p[0], connor[1] - p[1]];
        let side_a = facing[0] * to[1] - facing[1] * to[0] >= 0.0;
        // Rule 11d's table: fixed world offsets by side and pedestal pair.
        let west = p[0] < PADDLE_WEST_OF;
        let ((dx, dy), cam_dx, quarter) = match (side_a, west) {
            (true, true) => ((-600.0, -570.0), 2000.0, PADDLE_QUARTER),
            (true, false) => ((600.0, 570.0), -2000.0, PADDLE_QUARTER),
            (false, true) => ((570.0, -510.0), -2000.0, -PADDLE_QUARTER),
            (false, false) => ((-570.0, 510.0), 2000.0, -PADDLE_QUARTER),
        };
        let place = [p[0] + dx, p[1] + dy, p[2]];
        // Rule 11g: the movement by side and `Used`.
        let used = self.scripts.vars.get("DeadCity::Paddle::Used").map_or(0.0, number_value);
        let last = used == 3.0;
        let (movement, script) = match (side_a, last) {
            (true, false) => ("pushccw", "padpush.cs"),
            (true, true) => ("pushoff", "padpush.cs"),
            (false, false) => ("pushcw", "padpush2.cs"),
            (false, true) => ("pushoff2", "padpush2.cs"),
        };
        self.world.note(format!(
            "{at}: Connor at ({:.0}, {:.0}), the paddle at ({:.0}, {:.0}, {:.0}) turned {turn:.3}: side {} (11c), {} pedestal; DeadCity::Paddle::Used {used}: {movement}, then {script} (11g)",
            connor[0],
            connor[1],
            p[0],
            p[1],
            p[2],
            if side_a { "A" } else { "B" },
            if west { "west" } else { "east" }
        ));
        // Rule 11f: the paddle's type to 0x21, every live pedestal's to 0
        // (as `collisionType` takes bits away).
        let mut types = Vec::new();
        if let Some(t) = self.world.collision_type_of(name).filter(|t| t & !PADDLE_TYPE_AFTER != 0) {
            types.push(format!("KQObject::collisionType {name} -{}", t & !PADDLE_TYPE_AFTER));
        }
        for pedestal in PADDLE_PEDESTALS {
            if let Some(t) = self.world.collision_type_of(pedestal).filter(|t| *t != 0) {
                types.push(format!("KQObject::collisionType {pedestal} -{t}"));
            }
        }
        let mut lines = vec![
            // Rule 11b.
            "handsOff 1".to_string(),
            "setThirdPerson".to_string(),
            "KQMonster::setState Connor Wait".to_string(),
            // Rule 11d.
            format!("move Connor 0 {} {} {} 0 0 {}", place[0], place[1], place[2], turn + quarter),
            // Rule 11e (ours: `follow Connor` sets both switches on; in
            // normal play they are on already).
            format!("KQCamera::addCamLoc {} {} {} 1", p[0] + cam_dx, p[1], p[2]),
            format!("KQCamera::cutToCamLoc {} {} {} 0", place[0], place[1], place[2]),
            "KQCamera::follow Connor".to_string(),
        ];
        lines.extend(types);
        // Rule 11g.
        lines.push(format!("KQMonster::setState Connor Special AnimList=padpush.anm,AnimListOn,{movement}"));
        for line in lines {
            let words: Vec<String> = line.split_whitespace().map(str::to_string).collect();
            if ScriptHost::world_command(&mut self.world, &words, &at).is_none() {
                self.world.note(format!("{at}: {line}: not a command this world knows; skipped"));
            }
        }
        self.run_script(script, &[name.to_string()]);
    }

    /// Updates a `KQBoulder` when physically pushed (`pushing.md` rule 12c):
    /// updates its position, and when Connor is in `Push` and it moved by at
    /// least `1e-6`, queues a `KQMoveEvent` `0.1 s` later facing `yaw + π` and
    /// advances `pushston.kqs` by one update while staying frozen.
    pub fn boulder_pushed(&mut self, name: &str, new_pos: [f32; 3], connor_pos: [f32; 3], connor_in_push: bool) {
        let Some(i) = self.world.anim_index(name).filter(|&i| !self.world.anims[i].gone && self.world.anims[i].boulder.is_some()) else {
            return;
        };
        let canonical = self.world.anims[i].player.name.clone();
        self.world.anims[i].player.base.position = new_pos;
        if !connor_in_push {
            return;
        }
        let Some(prev) = self.world.anims[i].boulder.map(|b| b.prev_pos) else {
            return;
        };
        if (0..3).all(|k| (new_pos[k] - prev[k]).abs() < 1e-6) {
            return;
        }
        let yaw = crate::connor_auto::heading_towards(connor_pos, [prev[0], prev[1]]);
        let rot_z = yaw + std::f32::consts::PI;
        if let Some(b) = self.world.anims[i].boulder.as_mut() {
            b.prev_pos = new_pos;
            b.frozen = false;
        }
        let lower = canonical.to_ascii_lowercase();
        self.world.frozen.remove(&lower);
        let step = self.world.anims[i].player.advance(1.0 / crate::UPDATES_PER_SECOND as f32);
        self.world.frozen.insert(lower);
        if let Some(b) = self.world.anims[i].boulder.as_mut() {
            b.frozen = true;
        }
        let now = self.world.now();
        let data = [
            "1".to_string(),
            "0".to_string(),
            "0".to_string(),
            "0".to_string(),
            "0".to_string(),
            "0".to_string(),
            format!("{rot_z:.6}"),
        ];
        self.world.queue.send(now, 0.1, &canonical, "KQMoveEvent", &data, "KQBoulder push (pushing.md rule 12c)");
        let (phase, frame) = (self.world.anims[i].player.phase, self.world.anims[i].player.frame());
        self.world.note(format!(
            "KQBoulder {canonical}: pushed ({:.1}, {:.1}, {:.1}) -> ({:.1}, {:.1}, {:.1}); yaw+pi {rot_z:.4}, advanced phase {:.4} -> {phase:.4} (frame {frame}) (pushing.md rule 12c)",
            prev[0], prev[1], prev[2], new_pos[0], new_pos[1], new_pos[2], step.from
        ));
    }

    /// U-9c (`ranged-weapons.md` 8a): a world click with the rock in hand.
    /// `picked`: what the click line met first; `point`: where. An object
    /// that accepts the rock and is nearer than the rock's `maxDistance`
    /// (to the nearest point of its box) is aimed at (its position) and
    /// gets "Connor used this item on you" at once (its script asks for
    /// `ThrowRock`); otherwise he throws at the point. Either way the rock
    /// leaves the pointer. Returns the log line.
    pub fn rock_click(&mut self, picked: Option<&str>, point: [f32; 3], feet: [f32; 3]) -> String {
        let Some(rock) = self.world.hand.take() else { return "no rock in hand: nothing".to_string() };
        let kind = self.world.items.get(&rock).map(|o| o.kind.clone()).unwrap_or_default();
        let kind_name = self.world.items.kind(&kind).map_or(kind.clone(), |t| t.name.clone());
        let file = self.world.items.kind(&kind).and_then(|t| t.extra.clone()).unwrap_or_default();
        let max = self.world.projectiles.get(&file.to_ascii_lowercase()).map_or(2500.0, |k| k.max_distance);
        let head = format!("rock click with {rock} ({kind_name})");
        if let Some(name) = picked {
            let types = self.world.items.types.clone();
            let accepts = self.world.accepts_of(name).takes(&kind_name, &types);
            let reach = self.world.box_distance(name, feet);
            if accepts {
                match reach {
                    Some(d) if d < max => {
                        let aim = self.world.place_of(name).map_or(point, |p| p.position);
                        self.world.rock_aim = Some(aim);
                        let line = format!("{head}: {name} accepts it, {d:.0} away (under {max}): aimed at its position ({:.0}, {:.0}, {:.0}); ConnorAction {rock} {kind_name} to it (ranged-weapons.md 8a)", aim[0], aim[1], aim[2]);
                        self.world.fight_note("Connor", line.clone());
                        let ran = self.call_named(name, &["ConnorAction", &rock, &kind_name]);
                        if self.world.swamp_tiles.contains_key(&name.to_ascii_lowercase()) {
                            let aim = self.world.rock_aim.take().unwrap_or(aim);
                            self.world.requests.push(Request::ClickTurn { name: name.to_string(), target: [aim[0], aim[1]], at: head.clone() });
                            self.world.requests.push(Request::ConnorThrowRock { aim: Some(aim), at: head.clone() });
                            self.world.fight_note("Connor", format!("{head}: KQSwampTile {name} -> ThrowRock at tile position ({:.0}, {:.0}, {:.0}) (tile-puzzle.md rule 37)", aim[0], aim[1], aim[2]));
                        } else if !ran {
                            self.world.rock_aim = None;
                            self.world.fight_note("Connor", format!("{head}: {name} has no script: nothing more"));
                        }
                        return line;
                    }
                    d => self.world.fight_note("Connor", format!("{head}: {name} accepts it but is {} away (not under {max}): thrown at the point, no remark (8a step 3)", d.map_or("an unknown distance".to_string(), |d| format!("{d:.0}")))),
                }
            }
        }
        let line = format!("{head}: thrown at the clicked point ({:.0}, {:.0}, {:.0}){} (ranged-weapons.md 8a step 3)", point[0], point[1], point[2], picked.map_or(String::new(), |n| format!(" (the line met {n})")));
        self.world.fight_note("Connor", line.clone());
        self.world.requests.push(Request::ConnorThrowRock { aim: Some(point), at: head });
        line
    }

    /// U-9b (`ranged-weapons.md` 8d, `traps.md` 8a–8b): after the bolts'
    /// step, each thrown rock's move is shown to the traps (type 1: the
    /// plates' traps get `On`); each landing runs `rockHit.cs` (`dropItem
    /// Connor INVITEM_Rock` at the landing point, entering any plate as `Cue
    /// 301` before `Prrock.kq` is deleted and leaves with `Cue 302` or `Off`).
    pub fn rocks_after_flight(&mut self) {
        use crate::collide::BallStack;
        let point = BallStack { radius: 0.0, heights: vec![0.0] };
        for (name, from, to) in std::mem::take(&mut self.world.rock_moves) {
            let v = Visitor { name: &name, collision_type: kq8_data::characters::PROJECTILE_TYPE, from, position: to, min: [0.0; 3], max: [0.0; 3], balls: &point };
            for call in self.traps_check(&v, false) {
                self.world.fight_note("Connor", format!("{name}: {call} (traps.md 8a)"));
            }
        }
        for (name, p, script) in std::mem::take(&mut self.world.rock_landings) {
            let at = format!("{name} Die ({})", script.as_deref().unwrap_or("no script"));
            if script.as_deref().is_some_and(|s| s.eq_ignore_ascii_case("rockHit.cs")) {
                // Ours: its two lines run here, with the landing point as
                // `$KQObject::loc` (the rock is no object our getLoc finds).
                self.world.fight_note("Connor", format!("{at}: KQMonster::dropItem Connor {} at the landing point (ranged-weapons.md 8f; rockHit.cs's lines, ours)", crate::fight::ROCK_ITEM));
                let line = format!("KQMonster::dropItem Connor {} {:.0} {:.0} {:.0}", crate::fight::ROCK_ITEM, p[0], p[1], p[2]);
                self.run_lines(&[line], &at);
            } else {
                self.world.fight_note("Connor", format!("{at}: not rockHit.cs: nothing run (ours)"));
            }
            for call in self.world.trap_visitor_deleted(&name, "rock projectile deleted at Die") {
                self.world.fight_note("Connor", format!("{name}: {call} (traps.md 8a, ranged-weapons.md 8d)"));
            }
            self.flush_calls();
        }
    }

    /// One update (15 per second): events due, then the doors move; then
    /// the events sent meanwhile with delay 0 (the ends of movements,
    /// `EndLoop`, `Cue 300`, scripts' `sendEvent 0`), before the frame is
    /// drawn (`anim-scripts.md` rule 8, Q119; M4 4e-10).
    pub(super) fn swamp_tile_armed(&self) -> bool {
        crate::swamp_tile::is_truthy(self.scripts.vars.get("Swamp::Tile::PowerOn"))
            && crate::swamp_tile::is_truthy(self.scripts.vars.get("Swamp::Tile::SwitchOn"))
    }

    pub(super) fn is_swamp_tile_safe(&self, key: &str) -> bool {
        self.world
            .clickables
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(key))
            .is_some_and(|c| crate::swamp_tile::is_safe(c.script.as_deref()))
    }

    /// Drains 0-damage projectile/rock hits on `KQSwampTile`s (`tile-puzzle.md` rule 39).
    pub fn drain_swamp_tile_hits(&mut self) {
        for (name, shooter) in std::mem::take(&mut self.world.swamp_tile_hits) {
            let key = name.to_ascii_lowercase();
            let Some(tile) = self.world.swamp_tiles.get(&key).cloned() else { continue };
            if self.is_swamp_tile_safe(&key) {
                self.world.fight_note(&shooter, format!("hit on KQSwampTile {name}: safe tile (fiensafe.cs): no gas (tile-puzzle.md rule 39)"));
                continue;
            }
            if !self.swamp_tile_armed() {
                self.world.fight_note(&shooter, format!("hit on KQSwampTile {name}: unsafe tile, PowerOn/SwitchOn off: no gas (tile-puzzle.md rule 39)"));
                continue;
            }
            let Some(p) = self.world.place_of(&name) else { continue };
            let at = format!("KQSwampTile {name} projectile hit");
            let spawned = self.world.spawn_swamp_gas(tile.height_num, p.position, &at);
            self.world.fight_note(
                &shooter,
                format!(
                    "hit on unsafe armed KQSwampTile {name} (heightNum {}): spawns auto-deleted {} {spawned} at z+{:.0} (tile-puzzle.md rule 39)",
                    tile.height_num,
                    crate::swamp_tile::GAS_FILE,
                    crate::swamp_tile::gas_z_offset(tile.height_num),
                ),
            );
        }
    }

    /// Calls `Die Normal` on projectiles whose `script=` (`swmpfrbl.cs` etc.)
    /// ran to impact, `maxDistance`, or floor end (`ranged-weapons.md` rule 37, Q200).
    pub fn drain_bolt_die_calls(&mut self) {
        for (name, script, pos) in std::mem::take(&mut self.world.bolt_die_calls) {
            self.world.dead_bolt_pos = Some((name.clone(), pos));
            self.run_script(&script, &[name, "Die".into(), "Normal".into()]);
            self.world.dead_bolt_pos = None;
        }
    }

    /// One of Connor's play-once movements ended (`plain` name, e.g.
    /// `push`): his `getEndLoop` listener gets `Cue 300 0 <movement>`
    /// (`clicking.md` rule 21, `anim-scripts.md` rule 16). He has no
    /// script, so no `EndLoop`.
    pub fn connor_movement_ended(&mut self, movement: &str) {
        self.world.report_end("Connor", movement, false);
        if movement.eq_ignore_ascii_case("out") && self.world.river_dip.is_some() {
            let now = self.world.now();
            if matches!(self.world.river_dip.as_ref().map(|d| &d.stage), Some(RiverStage::WaitingPart2 { .. })) {
                self.finish_river_part2(now);
            }
            if matches!(self.world.river_dip.as_ref().map(|d| &d.stage), Some(RiverStage::WaitingOut)) {
                let dip = self.world.river_dip.take().unwrap();
                let river = self.world.river_controls[dip.river].name.clone();
                let at = format!("RiverControl {river} 'out' ended");
                self.world.note(format!("{at}: RiverControl dip ends; handsOff 0 (objects.md rule 3, U-10)"));
                self.world.requests.push(Request::HandsOff { on: false, at: at.clone() });
                self.world.force_third_person_pop(dip.was_fp, &at);
            }
        }
    }

    /// A scripted turn or walk of Connor ended (`anim-scripts.md` rules
    /// 24–25): `KQCueEvent <c> <d>` to the object the script named.
    pub fn connor_auto_cue(&mut self, cue: &crate::connor_auto::Cue, why: &str) {
        let now = self.world.now();
        let at = format!("Connor's scripted movement ({why})");
        self.world.note(format!("{at}: KQCueEvent {} {} to {}", cue.c, cue.d, cue.who));
        self.world.queue.send(now, 0.0, &cue.who, "KQCueEvent", &[cue.c.clone(), cue.d.clone()], &at);
    }

}
