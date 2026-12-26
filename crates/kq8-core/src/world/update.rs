//! Fixed 15 Hz world tick, event dispatch, traps, hazers, character gravity, and liquid/fire damage.

use super::*;

impl WorldState {
    /// `characters.md` rule 12 (M4 4d-9): the start-up runs before a
    /// character's first movement request (`why`), whatever its range.
    pub(crate) fn start_up_character(&mut self, i: usize, why: &str) {
        let now = self.now();
        let a = &mut self.anims[i];
        let Some(c) = a.character.as_mut() else { return };
        if let Some(line) = c.start_up(&mut a.player, now, why) {
            let name = a.player.name.clone();
            self.character_note(&name, line);
        }
    }

    /// Rule 12.2: each character's queued Wait, if due (after each pass
    /// over the event queue; whatever its range).
    fn characters_due(&mut self, now: f64) {
        for i in 0..self.anims.len() {
            if self.anims[i].gone {
                continue;
            }
            let a = &mut self.anims[i];
            let Some(c) = a.character.as_mut() else { continue };
            if let Some(line) = c.wait_due(&mut a.player, now) {
                let name = a.player.name.clone();
                self.character_note(&name, line);
            }
        }
    }

    /// `characters.md` rule 8 (M4 4d-6b-2): every character's mover, once
    /// per update after the characters' own update.
    ///
    /// M5 5a-3 (`character-movement.md` rules 6, 33–35, Q128): each
    /// character's move sees the terrain, the buildings (mask bit 0x8),
    /// and as obstacles the plain objects, the other characters (their
    /// cylinders where they stand now, while solid) and Connor whose type
    /// its mask covers in the bits of its own touch table; `colliderMask=0`
    /// sees nothing but the ground check.
    pub fn characters_gravity(&mut self, ground: &dyn crate::connor_mover::GroundLookup, buildings: &[crate::collide::BuildingCollider], objects: &[crate::collide::BoxCollider]) {
        use crate::collide::CylinderCollider;
        let now = self.now();
        // The objects each mask meets (most characters share 0x281F).
        let mut by_mask: BTreeMap<u32, Vec<crate::collide::BoxCollider>> = BTreeMap::new();
        for i in 0..self.anims.len() {
            if self.anims[i].gone {
                continue;
            }
            let Some(c) = self.anims[i].character.as_deref() else { continue };
            let (mask, hits_buildings) = (c.collision_mask, c.hits_buildings);
            let obstacle = |t: u32| mask & t & crate::character::OWN_TOUCH_OBSTACLES != 0;
            let objs = by_mask.entry(mask).or_insert_with(|| objects.iter().filter(|o| obstacle(o.kind.collision_type)).cloned().collect());
            // The others where they stand now (those already moved in this
            // pass, at their new place).
            let mut others: Vec<CylinderCollider> = Vec::new();
            let mut other_boxes: Vec<crate::collide::BoxCollider> = Vec::new();
            for (_, a) in self
                .anims
                .iter()
                .enumerate()
                .filter(|(j, a)| *j != i && !a.gone && self.characters_solid.contains(&a.player.name.to_ascii_lowercase()))
            {
                let Some(o) = a.character.as_deref() else { continue };
                let Some((min, max)) = o.bounds else { continue };
                if o.unborn || !obstacle(o.collision_type) {
                    continue;
                }
                if o.collision_shape == 1 {
                    others.push(CylinderCollider::from_box(&a.player.name, a.player.base.position, min, max, o.collision_type, o.collision_mask));
                } else {
                    other_boxes.push(crate::collide::BoxCollider {
                        name: a.player.name.clone(),
                        min,
                        max,
                        placement: a.player.base,
                        kind: crate::collide::ColliderKind {
                            collision_type: o.collision_type,
                            collision_mask: o.collision_mask,
                            ball_stack: false,
                            keep_on_ground: false,
                        },
                    });
                }
            }
            // Q132 (c) stand-in: Connor as the same cylinder, from his box.
            if let (true, Some(at)) = (obstacle(crate::collide::CONNOR_TYPE), self.connor_at) {
                let (min, max) = crate::connor_mover::CONNOR_BOX;
                others.push(CylinderCollider::from_box("Connor", at, min, max, crate::collide::CONNOR_TYPE, CONNOR_MASK));
            }
            let mut world = crate::connor_mover::Scene::new(ground, if hits_buildings { buildings } else { &[] }, if mask == 0 { &[] } else { objs });
            if mask != 0 {
                world.characters = &others;
                world.character_boxes = &other_boxes;
            }
            let a = &mut self.anims[i];
            let Some(c) = a.character.as_deref_mut() else { continue };
            let from = a.player.base.position;
            let stepped = c.walk.step != [0.0; 3];
            let trap_info = (!c.unborn).then_some((c.collision_type, c.bounds));
            let notes = c.gravity_step(&mut a.player, &world, now);
            let to = a.player.base.position;
            let name = a.player.name.clone();
            let at = a.player.placement();
            if let Some(k) = self.clickables.iter_mut().find(|k| k.name.eq_ignore_ascii_case(&name)) {
                k.placement = at;
            }
            for n in notes {
                self.character_note(&name, n);
            }
            if (to != from || stepped) && self.characters_solid.contains(&name.to_ascii_lowercase()) {
                if let Some((ctype, Some((min, max)))) = trap_info {
                    self.character_trap_moves.push((name, ctype, from, to, min, max));
                }
            }
        }
        self.update_character_colliders();
    }

    /// M4 4d-12-2: the characters solid for Connor, as cylinders where they
    /// stand now (`connor-collision.md` rules 2, 4, 18; `characters.md`
    /// rules 9, 16, 33): not deleted, with a box, not in Birth, its
    /// collider on, and Connor's mask covering its type (so he is told and
    /// it is a wall for him). Logs each change to solid / not solid.
    pub fn update_character_colliders(&mut self) {
        let mut now = Vec::new();
        let mut now_boxes = Vec::new();
        let mut why_not = Vec::new();
        for a in &self.anims {
            let Some(c) = a.character.as_deref() else { continue };
            let name = &a.player.name;
            let why = if a.gone {
                Some("deleted")
            } else if c.unborn {
                // characters.md rule 16; a sinking zombie stays solid
                // until its `hide` ends (character-movement.md rule 30).
                Some("underground (rule 16)")
            } else if !self.characters_solid.contains(&name.to_ascii_lowercase()) {
                Some("its collider is off (far, off or hidden, rule 33)")
            } else if CONNOR_MASK & !crate::trap::TRAP_TYPE & c.collision_type == 0 {
                // Rule 4: he ignores type 0x10 (traps).
                Some("Connor's mask does not cover its type (traps' 0x10 ignored)")
            } else {
                None
            };
            match (why, c.bounds) {
                (None, Some((min, max))) if c.collision_shape == 1 => {
                    now.push(crate::collide::CylinderCollider::from_box(name, a.player.base.position, min, max, c.collision_type, c.collision_mask));
                }
                (None, Some((min, max))) => {
                    now_boxes.push(crate::collide::BoxCollider {
                        name: name.clone(),
                        min,
                        max,
                        placement: a.player.base,
                        kind: crate::collide::ColliderKind {
                            collision_type: c.collision_type,
                            collision_mask: c.collision_mask,
                            ball_stack: false,
                            keep_on_ground: false,
                        },
                    });
                }
                (None, None) => why_not.push((name.clone(), "no box (rule 9)")),
                (Some(w), _) => why_not.push((name.clone(), w)),
            }
        }
        let was: Vec<String> = self
            .character_colliders
            .iter()
            .map(|c| c.name.clone())
            .chain(self.character_box_colliders.iter().map(|b| b.name.clone()))
            .collect();
        for c in now.iter().filter(|c| !was.contains(&c.name)) {
            let p = c.position;
            let line = format!(
                "solid for Connor: cylinder radius {:.0} (+ his ball radius), height {:.0} from ({:.0}, {:.0}, {:.0}); type {:#x} mask {:#x}{} (connor-collision.md rule 18)",
                c.radius,
                c.height,
                p[0],
                p[1],
                p[2],
                c.collision_type,
                c.collision_mask,
                if c.collision_type & crate::collide::CREATURE_BITS != 0 { "; a creature: starting inside is no hit" } else { "; not a creature: starting inside is a hit" }
            );
            self.character_note(&c.name.clone(), line);
        }
        for b in now_boxes.iter().filter(|b| !was.contains(&b.name)) {
            let p = b.placement.position;
            let line = format!(
                "solid for Connor: rotated box ({:.0}, {:.0}, {:.0})..({:.0}, {:.0}, {:.0}) at ({:.0}, {:.0}, {:.0}); type {:#x} mask {:#x} (connor-collision.md rules 17a-17b, Q224)",
                b.min[0], b.min[1], b.min[2], b.max[0], b.max[1], b.max[2], p[0], p[1], p[2], b.kind.collision_type, b.kind.collision_mask
            );
            self.character_note(&b.name.clone(), line);
        }
        for (name, why) in why_not.into_iter().filter(|(n, _)| was.contains(n)) {
            self.character_note(&name, format!("not solid for Connor: {why}"));
        }
        self.character_colliders = now;
        self.character_box_colliders = now_boxes;
    }

    /// Steps runtime-spawned still copies with `useGravity=1` (e.g. Dead City's
    /// `sclfthr.kq` riding `scalelt`/`scalert`, `connor-physics.md` "Other
    /// characters on the same mover"). Returns `(name, new_position)` for each
    /// copy whose position changed so the viewer updates its transform & collider.
    pub fn still_movers_gravity(
        &mut self,
        ground: &dyn crate::connor_mover::GroundLookup,
        buildings: &[crate::collide::BuildingCollider],
        objects: &[crate::collide::BoxCollider],
    ) -> Vec<(String, [f32; 3])> {
        let mut moved = Vec::new();
        for (name, mask, mover) in &mut self.still_movers {
            let m = *mask;
            let obstacle = |o: &crate::collide::BoxCollider| {
                !o.name.eq_ignore_ascii_case(name) && (m & o.kind.collision_type & crate::character::OWN_TOUCH_OBSTACLES != 0)
            };
            let objs: Vec<_> = objects.iter().filter(|o| obstacle(o)).cloned().collect();
            let hits_buildings = m & 0x8 != 0;
            let scene = crate::connor_mover::Scene::new(ground, if hits_buildings { buildings } else { &[] }, &objs);
            let before = mover.position;
            let _ = mover.update([0.0, 0.0, 0.0], &scene);
            if mover.position != before {
                if let Some(c) = self.clickables.iter_mut().find(|c| !c.gone && c.name.eq_ignore_ascii_case(name)) {
                    c.placement.position = mover.position;
                }
                moved.push((name.clone(), mover.position));
            }
        }
        moved
    }

    /// Removes a deleted or picked-up visitor from every trap (`traps.md` rules 8a–8b).
    /// Queues any resulting `Off` or `Cue 302` script call onto `calls_out`.
    pub(crate) fn trap_visitor_deleted(&mut self, name: &str, why: &str) -> Vec<String> {
        let mut calls = Vec::new();
        for i in 0..self.traps.len() {
            let shrunk_before = self.traps[i].shrunk;
            let Some(args) = self.traps[i].remove_visitor(name) else { continue };
            let t = &self.traps[i];
            let trap_name = t.settings.name.clone();
            let script = t.settings.script.clone();
            let inside_list = t.inside.join(", ");
            let change = if !shrunk_before && t.shrunk { "; shrinks again" } else { "" };
            let was = std::mem::replace(&mut self.in_trap, true);
            self.note(format!("trap {trap_name}: {} ({why}, traps.md rules 8a-8b){change}; inside now: [{inside_list}]", args.join(" ")));
            self.in_trap = was;
            if let Some(script) = script {
                let mut all = vec![trap_name.clone()];
                all.extend(args.iter().cloned());
                self.calls_out.push((script, all));
            }
            calls.push(format!("{trap_name} {}", args.join(" ")));
        }
        calls
    }

    /// Tests a world item just placed at a position for immediate overlap with matching
    /// traps (`traps.md` rule 8b). Queues any resulting `On` or `Cue 301` call onto `calls_out`.
    pub(crate) fn item_placed_in_traps(&mut self, name: &str, why: &str) -> Vec<String> {
        let Some(o) = self.items.get(name).cloned() else { return Vec::new() };
        let Place::World { position, .. } = o.place else { return Vec::new() };
        if o.hidden {
            return Vec::new();
        }
        let (min, max) = self.items.click_box(&o).unwrap_or(([0.0; 3], [0.0; 3]));
        let balls = if min == max {
            crate::collide::BallStack { radius: 0.0, heights: vec![0.0] }
        } else {
            crate::collide::BallStack::from_box(min, max)
        };
        let v = Visitor {
            name: &o.name,
            collision_type: crate::item::ITEM_TYPE,
            from: position,
            position,
            min,
            max,
            balls: &balls,
        };
        let mut calls = Vec::new();
        for i in 0..self.traps.len() {
            let shrunk_before = self.traps[i].shrunk;
            let c = self.traps[i].check(&v);
            if !c.notes.is_empty() {
                let trap_name = self.traps[i].settings.name.clone();
                let was = std::mem::replace(&mut self.in_trap, true);
                for note in &c.notes {
                    self.note(format!("trap {trap_name}: {note} ({why})"));
                }
                self.in_trap = was;
            }
            let Some(args) = c.call else { continue };
            let t = &self.traps[i];
            let trap_name = t.settings.name.clone();
            let script = t.settings.script.clone();
            let gone = t.gone;
            let inside_list = t.inside.join(", ");
            let change = match (shrunk_before, t.shrunk) {
                (true, false) => "; grows to full",
                (false, true) => "; shrinks again",
                _ => "",
            };
            let was = std::mem::replace(&mut self.in_trap, true);
            self.note(format!(
                "trap {trap_name}: {} ({why}, traps.md rule 8b) at ({:.0}, {:.0}, {:.0}): touching {}, box ({:.0}, {:.0}, {:.0})..({:.0}, {:.0}, {:.0}){change}; inside now: [{inside_list}]",
                args.join(" "),
                position[0],
                position[1],
                position[2],
                c.touching,
                c.min[0],
                c.min[1],
                c.min[2],
                c.max[0],
                c.max[1],
                c.max[2],
            ));
            if gone {
                self.note(format!("trap {trap_name}: one-shot, deleted after its On (rule 11)"));
            }
            self.in_trap = was;
            if let Some(script) = script {
                let mut all = vec![trap_name.clone()];
                all.extend(args.iter().cloned());
                self.calls_out.push((script, all));
            }
            calls.push(format!("{trap_name} {}", args.join(" ")));
        }
        calls
    }

    /// A play-once movement of `name` ended (`clicking.md` rule 21): the
    /// object cues itself (3333 = `EndLoop`, through the queue) if it has a
    /// script, and its `getEndLoop` listener gets `Cue 300 0 <movement>`.
    fn movement_ended(&mut self, name: &str, movement: &str, has_script: bool) {
        self.report_end(name, movement, has_script);
    }

    /// The end of a movement: `EndLoop` to the object itself if `end_loop`
    /// (it has a script and is not a `KQAnimOnce`), and `Cue 300` to its
    /// `getEndLoop` listener.
    pub(super) fn report_end(&mut self, name: &str, movement: &str, end_loop: bool) {
        let has_script = end_loop;
        let now = self.now();
        let at = format!("{name}: '{movement}' ended");
        if has_script {
            self.queue.send(now, 0.0, name, "KQCueEvent", &[CUE_END_LOOP.into(), "0".into(), movement.into()], &at);
            self.note(format!("{name}: movement '{movement}' ended: cues itself {CUE_END_LOOP} (EndLoop {movement}, through the queue)"));
        }
        if let Some(to) = self.end_loop_listeners.get(&name.to_ascii_lowercase()).cloned() {
            self.queue.send(now, 0.0, &to, "KQCueEvent", &[CUE_HEARD_END.into(), "0".into(), movement.into()], &at);
            self.note(format!("{name}: movement '{movement}' ended: tells {to} (getEndLoop: Cue {CUE_HEARD_END} 0 {movement})"));
        }
    }

    /// Evaluates Connor at `pos` against all `KQHazer` zones (`object-lighting.md` rules 23a–23d).
    pub(crate) fn hazers_check(&mut self, pos: [f32; 3], why: &str) {
        use crate::hazer::HazerEvent;
        for i in 0..self.hazers.len() {
            let current = self.current_haze_distance;
            let Some(ev) = self.hazers[i].step(pos, current) else { continue };
            let name = self.hazers[i].name.clone();
            match ev {
                HazerEvent::Entered(h) => {
                    let orig = self.hazers[i].orig_haze_edge;
                    self.note(format!(
                        "hazer {name}: entered ({why}) at ({:.0}, {:.0}, {:.0}); saved origHazeEdge {orig:.0}, target haze {h:.0} (object-lighting.md rule 23b)",
                        pos[0], pos[1], pos[2]
                    ));
                    if (h - self.current_haze_distance).abs() >= 0.5 {
                        self.current_haze_distance = h;
                        self.requests.push(Request::SetHaze {
                            haze: h,
                            at: format!("hazer {name} entered (object-lighting.md rule 23b)"),
                            quiet: false,
                        });
                    }
                }
                HazerEvent::Updated(h) => {
                    if (h - self.current_haze_distance).abs() >= 1.0 {
                        self.current_haze_distance = h;
                        self.requests.push(Request::SetHaze {
                            haze: h,
                            at: format!("hazer {name} ramp ({why}) -> {h:.0} (object-lighting.md rule 23c)"),
                            quiet: true,
                        });
                    }
                }
                HazerEvent::Exited(orig) => {
                    self.note(format!(
                        "hazer {name}: exited ({why}) at ({:.0}, {:.0}, {:.0}); restored origHazeEdge {orig:.0} (object-lighting.md rule 23c)",
                        pos[0], pos[1], pos[2]
                    ));
                    if (orig - self.current_haze_distance).abs() >= 0.5 {
                        self.current_haze_distance = orig;
                        self.requests.push(Request::SetHaze {
                            haze: orig,
                            at: format!("hazer {name} exited -> {orig:.0} (object-lighting.md rule 23c)"),
                            quiet: false,
                        });
                    }
                }
            }
        }
    }
}

impl Active {
    /// A scripted pushable was pushed (`pushing.md` rules 3, 10): its
    /// script runs with `$1` = its name, `$2` = `Push`. Returns `false`
    /// when it is still a pushable afterwards (its script didn't take
    /// control, or it has none): the caller makes its later touches wall
    /// hits ("Do not reproduce").
    /// `connor-collision.md` rules 7-10 (D-10a): Connor's move touched
    /// object `name` (its own `colliderMask` is `mask`) with the surface
    /// direction `normal` (from the object toward him). With a script,
    /// `conCollisionAction` and a mask covering Connor's type 4, it runs
    /// `ConnorCollision <n>`, unless the last touch in that direction was
    /// 0.2 s ago or less; every touch sets that direction's time. `None`
    /// when it is not such an object.
    pub fn connor_touch(&mut self, name: &str, normal: [f32; 3], mask: u32) -> Option<String> {
        let key = name.to_ascii_lowercase();
        if let Some(tile) = self.world.swamp_tiles.get(&key).cloned() {
            let now = self.world.now();
            let prev = tile.last_touch;
            if let Some(t) = self.world.swamp_tiles.get_mut(&key) {
                t.last_touch = Some(now);
            }
            let safe = self.is_swamp_tile_safe(&key);
            let armed = self.swamp_tile_armed();
            let ready = prev.is_none_or(|t| now - t > crate::swamp_tile::TOUCH_COOLDOWN);
            let line = if safe {
                format!("{name}: KQSwampTile touch: safe tile (fiensafe.cs): no gas (tile-puzzle.md rule 40)")
            } else if !armed {
                format!("{name}: KQSwampTile touch: unsafe tile, PowerOn/SwitchOn off: no gas (tile-puzzle.md rule 40)")
            } else if !ready {
                format!("{name}: KQSwampTile touch: {:.3} s since last touch (<= {:.1} s), cooldown reset: no gas (tile-puzzle.md rule 40)", now - prev.unwrap_or(now), crate::swamp_tile::TOUCH_COOLDOWN)
            } else {
                let gas_note = if let Some(p) = self.world.place_of(name) {
                    let spawned = self.world.spawn_swamp_gas(tile.height_num, p.position, &format!("KQSwampTile {name} touch"));
                    format!("spawns {spawned} at z+{:.0}", crate::swamp_tile::gas_z_offset(tile.height_num))
                } else {
                    "no placement: no gas".to_string()
                };
                let dmg_note = if self.world.god_mode {
                    "damage skipped (god mode on)"
                } else if self.world.connor_dying {
                    "damage skipped (Connor dying)"
                } else if self.world.connor_roping {
                    "damage skipped (Connor roping)"
                } else {
                    if let Some(mut c) = self.world.connor_stats {
                        let delta = crate::swamp_tile::touch_health_delta(c.level, tile.dam_factor);
                        let before = c.stats.0[0];
                        c.stats.0[0] = (c.stats.0[0] + delta).min(10 * c.level);
                        let after = c.stats.0[0];
                        self.world.connor_stats = Some(c);
                        self.world.connor_stats_events += 1;
                        self.world.fight_note("Connor", format!("KQSwampTile {name} (damFactor {}): health {before} -> {after} ({delta}, direct; tile-puzzle.md rule 40)", tile.dam_factor));
                    }
                    self.world.hit_connor_full(name, 1, crate::fight::HitKind::Fire, false, false);
                    "direct health drop + 1 Fire hit"
                };
                format!("{name}: unsafe armed KQSwampTile touch: {gas_note}; {dmg_note} (tile-puzzle.md rule 40)")
            };
            self.world.note(format!("game time {now:.3} s: {line}"));
            if !self.world.con_collision.contains(&key) {
                return Some(line);
            }
        }
        if !self.world.con_collision.contains(&key) {
            return None;
        }
        let n = direction_number(normal);
        let now = self.world.now();
        let times = self.world.con_touch_times.entry(key).or_insert([0.0; 6]);
        let last = std::mem::replace(&mut times[n - 1], now);
        let line = if mask & CONNOR_TYPE == 0 {
            format!("{name}: Connor touch, direction {n}: its mask {mask:#x} has no 4, not told (rule 7)")
        } else if now - last <= CON_TOUCH_REPEAT {
            format!("{name}: Connor touch, direction {n}: {:.3} s after the last in that direction, not more than {CON_TOUCH_REPEAT}: no call (rule 10)", now - last)
        } else if self.call_named(name, &["ConnorCollision", &n.to_string()]) {
            format!("{name}: Connor touch, direction {n} (surface ({:.2}, {:.2}, {:.2})): ConnorCollision {n} (rules 7-10)", normal[0], normal[1], normal[2])
        } else {
            format!("{name}: Connor touch, direction {n}: no script; nothing (rule 7)")
        };
        self.world.note(format!("game time {now:.3} s: {line}"));
        Some(line)
    }

    /// `KQAttackEvent <attacker> <kind> <damage> <flag>` (batch 2 D-11):
    /// on Connor the shared hurt rule (`connor-collision.md` rules 16-17,
    /// `fighting.md` rules 16-18); on an ordinary object its hit
    /// (`sound.md` rule 41, `doors.md` rules 19-20; its ouch sound is not
    /// played yet, no data sends one to an object). Kind 0 normal, 1
    /// projectile, 2 fire, 3 ice; the flag is not used. On a character:
    /// (U-5, `fighting.md` rule 29a) the ordinary hit.
    fn attack_event(&mut self, e: &Pending, from: &str) {
        let word = |k: usize| e.data.get(k).map(String::as_str).unwrap_or("");
        let attacker = word(0).to_string();
        let damage = number_value(word(2)) as i64;
        let kind = match number_value(word(1)) as i64 {
            1 => crate::fight::HitKind::Projectile,
            2 => crate::fight::HitKind::Fire,
            3 => crate::fight::HitKind::Ice,
            _ => crate::fight::HitKind::Normal,
        };
        let at = format!("KQAttackEvent {} to {}{from}", e.data.join(" "), e.target);
        if e.target.eq_ignore_ascii_case(CONNOR) {
            self.world.fight_note("Connor", format!("{at}: kind {} damage {damage} (connor-collision.md rules 16-17)", kind.name()));
            self.world.hit_connor(&attacker, damage, kind);
        } else if let Some(j) = self.world.anims.iter().position(|a| !a.gone && a.character.is_some() && a.player.name.eq_ignore_ascii_case(&e.target)) {
            // fighting.md rule 29a (Q190, U-5): the ordinary hit; damage 0
            // with a script runs `ProjImmune`; any kind but 1-3 counts as
            // Normal (rule 32a "Do not reproduce").
            if damage == 0 && self.call_named(&e.target, &["ProjImmune"]) {
                self.world.fight_note(&e.target, format!("{at}: damage 0: its script gets ProjImmune (fighting.md rule 29a)"));
            } else {
                self.world.fight_note(&e.target, format!("{at}: kind {} damage {damage}: the ordinary hit (fighting.md rule 29a)", kind.name()));
                self.world.hit_character(j, &attacker, damage, kind);
            }
        } else {
            let line = self.world.object_takes(&e.target, damage, kind);
            self.world.note(format!("{at}: kind {} damage {damage}: {line} (sound.md rule 41; its ouch sound: not built)", kind.name()));
        }
    }

    /// `traps.md` rule 4: checks moving characters against `KQTrap` boxes
    /// after `characters_gravity`.
    pub fn characters_after_gravity(&mut self) {
        for (name, collision_type, from, to, min, max) in std::mem::take(&mut self.world.character_trap_moves) {
            let balls = crate::collide::BallStack::from_box(min, max);
            let v = Visitor { name: &name, collision_type, from, position: to, min, max, balls: &balls };
            for call in self.traps_check(&v, false) {
                self.world.character_note(&name, format!("trap: {call} (traps.md rule 4)"));
            }
        }
    }

    /// U-7 (`water.md` "Liquid damage", Q191): after Connor's move, the
    /// damage of the square under him (or `on_fire` from `KQObject::lightOnFire`,
    /// which counts as poison + fire `0x240` everywhere per `water.md` rule 4).
    /// Applies even when standing still (user check in original; `Q216`); deep
    /// (or `ontop` or `on_fire`); the timer from the world's variables; an
    /// ordinary hit with no ouch, `poison<n>.aud` at most every 2.5 s instead.
    pub fn connor_liquid(&mut self, s: crate::water::LiquidSample) {
        use crate::water as w;
        if self.world.connor_dying {
            return;
        }
        let on_fire = self.world.on_fire.contains("connor");
        const ON_FIRE_FLAGS: u32 = kq8_data::envinfo::POISON | kq8_data::envinfo::FIRE;
        let flags = (s.flags | if on_fire { ON_FIRE_FLAGS } else { 0 }) & !u32::from(self.world.connor_immunities);
        let Some(timer) = w::timer_name(flags) else { return };
        let ontop = flags & kq8_data::envinfo::ONTOP != 0 && s.surface >= s.feet - w::ONTOP_BELOW;
        if !on_fire && !ontop && !w::deep(flags, s.surface, s.feet) {
            return;
        }
        let Some(level) = self.world.connor_stats.map(|c| c.level) else { return };
        let value = self.scripts.vars.get(timer).map(number_value);
        let now = self.world.now();
        let k = w::place_in_second(now);
        let d = w::damage(value, level, k);
        if d == 0 {
            return;
        }
        let kind = match w::kind_number(flags) {
            2 => crate::fight::HitKind::Fire,
            3 => crate::fight::HitKind::Ice,
            _ => crate::fight::HitKind::Normal,
        };
        let sinking = if ontop { "; an `ontop` square: his keep-on-ground and gravity would go off and he would sink 15 (not built)" } else { "" };
        self.world.fight_note(
            "Connor",
            format!(
                "liquid damage (water.md \"Liquid damage\"): flags {flags:#x}, surface {:.0} above his feet; {timer} = {}; level {level}, k {k}: damage {d}, kind {}{sinking}",
                s.surface - s.feet,
                value.map_or("not set".to_string(), |v| v.to_string()),
                kind.name()
            ),
        );
        if now + 1e-6 >= self.world.poison_sound_at + w::POISON_SOUND_EVERY {
            self.world.poison_sound_at = now;
            let n = 1 + (self.world.fight_rng.fraction() * 3.0).floor().min(2.0) as u32;
            let line = format!("KQSound::play poison{n}.aud");
            self.world.note(format!("liquid damage: {line} (water.md rule 7; which of the three: ours, a roll)"));
            self.run_lines(&[line], "liquid damage");
        }
        self.world.hit_connor_full("the ground", d, kind, false, true);
    }

    /// Drains `world.calls_out` (trap `On`/`Off`/`Cue`, `loadKQ` `Init`, etc.) when called outside `scripts.call`.
    pub(super) fn flush_calls(&mut self) {
        for _ in 0..64 {
            let calls = ScriptHost::take_calls(&mut self.world);
            if calls.is_empty() {
                break;
            }
            for (script, args) in calls {
                self.world.note(format!("immediate call: {script} {}", args.join(" ")));
                self.scripts.call(&script, &args, &mut self.world);
            }
        }
    }

    /// Runs `lines` as script commands, each logged with `at`.
    pub(super) fn run_lines(&mut self, lines: &[String], at: &str) {
        for line in lines {
            let words: Vec<String> = line.split_whitespace().map(str::to_string).collect();
            self.world.note(format!("{at}: {line}"));
            if ScriptHost::world_command(&mut self.world, &words, at).is_none() {
                self.world.note(format!("{at}: {line}: not a command this world knows; skipped"));
            }
            self.flush_calls();
        }
    }

    /// `KQStatsChangeRequestEvent` (`anim-scripts.md` rule 19,
    /// `clicking.md` rule 24): the five numbers are added. An object other
    /// than Connor whose health drops below 0 gets `Die`.
    pub(super) fn stats_change(&mut self, e: &Pending, from: &str) {
        let (mut d, problems) = Stats::parse(&e.data);
        // Rule 19: the event's own fourth number is cut to at most 100
        // when read (negative values stay).
        d.0[3] = d.0[3].min(crate::stats::FOURTH_CAP);
        let head = format!("KQStatsChangeRequestEvent {} to {}{from}", e.data.join(" "), e.target);
        for p in problems {
            self.world.note(format!("{head}: {p}"));
        }
        if e.target.eq_ignore_ascii_case("Connor") {
            let Some(c) = self.world.connor_stats.as_mut() else {
                self.world.note(format!("{head}: Connor's stats unknown (no Connor.kq); nothing"));
                return;
            };
            let before = *c;
            // Rule 19: "below 0" is checked right after the adding,
            // before the cap and any level-up heal.
            let dies = {
                let mut t = c.stats;
                t.add(d);
                t.dead()
            };
            let level = c.change(d);
            let after = *c;
            self.world.connor_stats_events += 1;
            self.world.note(format!(
                "{head}: Connor {:?} level {} -> {:?} level {} (health / second / third / fourth / experience){}",
                before.stats.0,
                before.level,
                after.stats.0,
                after.level,
                level.map_or(String::new(), |l| format!("; {l}"))
            ));
            if dies {
                self.world.note(format!("{head}: Connor's health is below 0: he would die (his Die state, M5; not done)"));
            }
            return;
        }
        let key = e.target.to_ascii_lowercase();
        let known = self.world.stats.contains_key(&key);
        let s = self.world.stats.entry(key).or_default();
        let before = *s;
        s.add(d);
        let after = *s;
        let start = if known { "" } else { " (no stats= line: started from 0 0 0 0 0, Q86 d stand-in)" };
        self.world.note(format!("{head}: {:?} -> {:?}{start}", before.0, after.0));
        if after.dead() {
            self.world.note(format!("{head}: health below 0: its script gets Die {DIE_KIND} (rules 19-20)"));
            if !self.call_named(&e.target, &["Die", DIE_KIND]) {
                self.world.note(format!("{}: no script by that name; Die not called", e.target));
            }
        }
    }

    /// Runs object `i`'s script with `args` (`$1` is its name).
    pub(super) fn call_object(&mut self, i: usize, args: &[&str]) -> bool {
        let o = &self.world.objects[i];
        let name = o.name().to_string();
        let mut all = vec![name.clone()];
        all.extend(args.iter().map(|a| a.to_string()));
        match o.script.clone() {
            Some(script) => {
                self.world.note(format!("script {script} {}", all.join(" ")));
                self.scripts.call(&script, &all, &mut self.world);
                true
            }
            None => {
                self.world.note(format!("object {name} has no script; {} not called", all.join(" ")));
                false
            }
        }
    }

    /// Runs chest `i`'s script with `args` (`$1` is the chest's name).
    pub(super) fn call_chest(&mut self, i: usize, args: &[&str]) {
        let c = &self.world.chests[i];
        let name = c.chest.name.clone();
        let mut all = vec![name.clone()];
        all.extend(args.iter().map(|a| a.to_string()));
        match c.script.clone() {
            Some(script) => {
                self.world.note(format!("script {script} {}", all.join(" ")));
                self.scripts.call(&script, &all, &mut self.world);
            }
            None => self.world.note(format!("chest {name} has no script; {} not called", all.join(" "))),
        }
    }

    /// Runs trap `i`'s script with `args` (`$1` is the trap's name); its
    /// lines go to the trap log.
    pub(super) fn call_trap(&mut self, i: usize, args: &[&str]) {
        let was = std::mem::replace(&mut self.world.in_trap, true);
        let t = &self.world.traps[i];
        let name = t.settings.name.clone();
        let mut all = vec![name.clone()];
        all.extend(args.iter().map(|a| a.to_string()));
        match t.settings.script.clone() {
            Some(script) => {
                self.world.note(format!("script {script} {}", all.join(" ")));
                self.scripts.call(&script, &all, &mut self.world);
            }
            None => self.world.note(format!("trap {name} has no script; {} not called", all.join(" "))),
        }
        self.world.in_trap = was;
    }

    /// After an object's move (Connor's, in this step): every trap checks
    /// it and runs its script for `On`, `Off` or `Cue` (traps.md rules
    /// 6-9). Returns the calls made, as `<trap> <args>`.
    pub fn connor_moved(&mut self, v: &Visitor) -> Vec<String> {
        let calls = self.traps_check(v, false);
        self.world.hazers_check(v.position, "moved");
        calls
    }

    /// After another moving object's step (a pushed box or boulder,
    /// `traps.md` rules 4-6): every trap checks it and runs its script for
    /// `On`, `Off` or `Cue`. Returns the calls made, as `<trap> <args>`.
    pub fn object_moved(&mut self, v: &Visitor) -> Vec<String> {
        self.traps_check(v, false)
    }

    /// After a script's `move Connor` (traps.md rule 5 "Placed by a
    /// script", Q102 b): every trap he is inside runs its stay test at the
    /// new spot, so the one he was taken out of gets `Off` (or `Cue 302`)
    /// now; no trap is entered (that waits for his next ordinary move).
    pub fn connor_placed(&mut self, v: &Visitor) -> Vec<String> {
        let calls = self.traps_check(v, true);
        self.world.hazers_check(v.position, "placed");
        calls
    }

    /// One Connor update against all traps (`temple4-flames.md` rules 8–9,
    /// `traps.md` rules 6–7, Q216):
    /// - Visitors not yet inside test entry on `intended` (full across-pass
    ///   sweep before solid-wall pull-back), falling back to the committed
    ///   move if `committed_move` is true.
    /// - Visitors already inside only run the stay/leave check when
    ///   `committed_move` is true (position delta ≥ `0.1` or heading delta
    ///   ≥ `0.0001` rad).
    #[allow(clippy::too_many_arguments)]
    pub fn connor_step_traps(
        &mut self,
        committed_from: [f32; 3],
        committed_to: [f32; 3],
        intended: Option<([f32; 3], [f32; 3])>,
        committed_move: bool,
        name: &str,
        min: [f32; 3],
        max: [f32; 3],
        balls: &crate::collide::BallStack,
    ) -> Vec<String> {
        let mut calls = Vec::new();
        for i in 0..self.world.traps.len() {
            let shrunk_before = self.world.traps[i].shrunk;
            let was_inside = self.world.traps[i].has_visitor(name);
            let (check, pos, via_intended) = if !was_inside {
                if let Some((ifrom, ito)) = intended {
                    let iv = Visitor { name, collision_type: crate::collide::CONNOR_TYPE, from: ifrom, position: ito, min, max, balls };
                    let c = self.world.traps[i].enter_check(&iv);
                    if self.world.traps[i].has_visitor(name) || !c.notes.is_empty() || !committed_move {
                        (Some(c), ito, true)
                    } else {
                        let cv = Visitor { name, collision_type: crate::collide::CONNOR_TYPE, from: committed_from, position: committed_to, min, max, balls };
                        (Some(self.world.traps[i].enter_check(&cv)), committed_to, false)
                    }
                } else if committed_move {
                    let cv = Visitor { name, collision_type: crate::collide::CONNOR_TYPE, from: committed_from, position: committed_to, min, max, balls };
                    (Some(self.world.traps[i].enter_check(&cv)), committed_to, false)
                } else {
                    (None, committed_to, false)
                }
            } else if committed_move {
                let cv = Visitor { name, collision_type: crate::collide::CONNOR_TYPE, from: committed_from, position: committed_to, min, max, balls };
                (Some(self.world.traps[i].stay_check(&cv)), committed_to, false)
            } else {
                (None, committed_to, false)
            };
            if let Some(c) = check {
                self.finish_trap_check(i, shrunk_before, c, name, pos, false, via_intended, &mut calls);
            }
        }
        if committed_move {
            self.world.hazers_check(committed_to, "moved");
        }
        calls
    }

    pub(super) fn traps_check(&mut self, v: &Visitor, placed: bool) -> Vec<String> {
        let mut calls = Vec::new();
        for i in 0..self.world.traps.len() {
            let shrunk_before = self.world.traps[i].shrunk;
            let c = if placed { self.world.traps[i].stay_check(v) } else { self.world.traps[i].check(v) };
            self.finish_trap_check(i, shrunk_before, c, v.name, v.position, placed, false, &mut calls);
        }
        calls
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_trap_check(
        &mut self,
        i: usize,
        shrunk_before: bool,
        c: crate::trap::Check,
        visitor_name: &str,
        pos: [f32; 3],
        placed: bool,
        via_intended: bool,
        calls: &mut Vec<String>,
    ) {
        if !c.notes.is_empty() {
            let name = self.world.traps[i].settings.name.clone();
            let was = std::mem::replace(&mut self.world.in_trap, true);
            for note in &c.notes {
                self.world.note(format!("trap {name}: {note}"));
            }
            self.world.in_trap = was;
        }
        let Some(args) = c.call else { return };
        let t = &self.world.traps[i];
        let (name, gone) = (t.settings.name.clone(), t.gone);
        let change = match (shrunk_before, t.shrunk) {
            (true, false) => "; grows to full",
            (false, true) => "; shrinks again",
            _ => "",
        };
        let tag = if placed {
            " (stay test right after a script's move, rule 5)"
        } else if via_intended {
            " (intended across-pass sweep before pull-back, Q216)"
        } else {
            ""
        };
        let line = format!(
            "trap {name}: {}{tag} at ({:.0}, {:.0}, {:.0}): touching {}, box centre inside {}, {} box ({:.0}, {:.0}, {:.0})..({:.0}, {:.0}, {:.0}){change}; inside now: [{}]",
            args.join(" "),
            pos[0],
            pos[1],
            pos[2],
            c.touching,
            c.centre_inside,
            if shrunk_before { "inner (shrunk)" } else { "full" },
            c.min[0],
            c.min[1],
            c.min[2],
            c.max[0],
            c.max[1],
            c.max[2],
            t.inside.join(", ")
        );
        let was = std::mem::replace(&mut self.world.in_trap, true);
        self.world.note(line);
        if gone {
            self.world.note(format!("trap {name}: one-shot, deleted after its On (rule 11)"));
        }
        self.world.in_trap = was;
        calls.push(format!("{name} {}", args.join(" ")));
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        self.call_trap(i, &refs);
        // traps.md "Spirit traps" (D-9b): Connor coming in first while
        // a spirit is passing.
        let t = &self.world.traps[i];
        if let (Some(damage), Some("On")) = (t.settings.spirit_damage, args.first().map(String::as_str)) {
            if visitor_name.eq_ignore_ascii_case(CONNOR) {
                if t.spirit_here {
                    self.world.spirit_drain(&name, damage, "Connor came in while a spirit is passing");
                } else {
                    self.trap_note(format!("spirit trap {name}: Connor came in, no spirit passing: nothing"));
                }
            }
        }
    }

    fn trap_note(&mut self, line: String) {
        let was = std::mem::replace(&mut self.world.in_trap, true);
        self.world.note(line);
        self.world.in_trap = was;
    }

    /// Runs the script of the object called `name` (door, chest, scripted
    /// object, clickable, building or trap) with `args`. `false`: no such
    /// object with a script.
    pub fn call_named(&mut self, name: &str, args: &[&str]) -> bool {
        let w = &self.world;
        if let Some(i) = w.door_index(name).filter(|&i| w.doors[i].script.is_some()) {
            self.call_door(i, args);
        } else if let Some(i) = w.chest_index(name).filter(|&i| w.chests[i].script.is_some()) {
            self.call_chest(i, args);
        } else if let Some(i) = w.object_index(name).filter(|&i| w.objects[i].script.is_some()) {
            self.call_object(i, args);
        } else if let Some(i) = w.clickables.iter().position(|c| c.script.is_some() && c.name.eq_ignore_ascii_case(name)) {
            self.call_clickable(i, args);
        } else if let Some(i) = w.trap_index(name).filter(|&i| w.traps[i].settings.script.is_some()) {
            self.call_trap(i, args);
        } else if let Some((n, script)) = w.anim_index(name).and_then(|i| Some((w.anims[i].player.name.clone(), w.anims[i].script.clone()?))) {
            let mut all = vec![n];
            all.extend(args.iter().map(|a| a.to_string()));
            self.world.note(format!("script {script} {}", all.join(" ")));
            self.scripts.call(&script, &all, &mut self.world);
        } else if let Some(b) = w.buildings.iter().find(|b| b.name.eq_ignore_ascii_case(name)).and_then(|b| Some((b.name.clone(), b.script.clone()?))) {
            let mut all = vec![b.0];
            all.extend(args.iter().map(|a| a.to_string()));
            self.world.note(format!("script {} {}", b.1, all.join(" ")));
            self.scripts.call(&b.1, &all, &mut self.world);
        } else if let Some((n, script)) = w.monsters.iter().find(|m| m.name.eq_ignore_ascii_case(name)).and_then(|m| Some((m.name.clone(), m.script.clone()?))) {
            // A monster's script (M4 4a-2: only for TalkComplete; monsters
            // don't get Init yet, M5).
            let mut all = vec![n];
            all.extend(args.iter().map(|a| a.to_string()));
            self.world.note(format!("script {script} {}", all.join(" ")));
            self.scripts.call(&script, &all, &mut self.world);
        } else {
            return false;
        }
        true
    }

    /// Runs door `i`'s script with `args` (`$1` is the door's name).
    pub(super) fn call_door(&mut self, i: usize, args: &[&str]) -> bool {
        let d = &self.world.doors[i];
        let name = d.door.name.clone();
        let mut all = vec![name.clone()];
        all.extend(args.iter().map(|a| a.to_string()));
        match d.script.clone() {
            Some(script) => {
                self.world.note(format!("script {script} {}", all.join(" ")));
                self.scripts.call(&script, &all, &mut self.world);
                true
            }
            None => {
                self.world.note(format!("{name} has no script; {} not called", all.join(" ")));
                false
            }
        }
    }

    /// traps.md rule 15a (D-9a): the trap posts itself the lookup notice
    /// through the event queue (delay 0: after what is running now).
    pub(super) fn post_lookup(&mut self, i: usize, why: &str) {
        let name = self.world.traps[i].settings.name.clone();
        let now = self.world.now();
        self.world.queue.send(now, 0.0, &name, TRAP_LOOKUP, &[], &format!("trap {name} entered the world ({why}; traps.md rule 15a)"));
    }

    /// The events due by `now`, in time order, until none is left: what
    /// they send with delay 0 is handled in the same pass (`anim-scripts.md`
    /// rule 8, Q119).
    fn handle_due(&mut self, now: f64) -> usize {
        let mut handled = 0;
        while let Some(e) = self.world.queue.take_due(now) {
            self.handle(e);
            handled += 1;
            if handled > 1000 {
                self.world.note("more than 1000 events in one update; the rest wait (a guard of ours)");
                break;
            }
        }
        handled
    }

    /// The viewer has handed over `name`, which a script's `loadKQ` brought
    /// in (after the update that loaded it, before drawing): the events
    /// held for it are handled now, in send order, then what they sent
    /// with delay 0.
    pub fn loaded(&mut self, name: &str) {
        let lower = name.to_ascii_lowercase();
        if !self.world.loading.remove(&lower) {
            return;
        }
        let (held, rest): (Vec<Pending>, Vec<Pending>) = std::mem::take(&mut self.world.held_for_load).into_iter().partition(|e| e.target.eq_ignore_ascii_case(name));
        self.world.held_for_load = rest;
        for e in held {
            self.world.note(format!("event {} {} to {name}: handed over now, the held event is handled", e.kind, e.data.join(" ")));
            self.handle(e);
        }
        self.handle_due(self.world.now());
    }

    /// Scripts run before `handle_due` (M3 3l-2): a trigger cue must fire
    /// at the very tick it arrives, not wait one frame for delayed handling.
    pub fn update(&mut self) {
        let now = self.world.now();
        self.run_tower_lines();
        self.tower_greeting_step();
        self.handle_due(now);
        self.world.characters_due(now);
        self.talk_step(now);
        self.river_dip_step(now);
        // M5 5g-2: the potions' whole seconds (potions.md rule 33).
        crate::connor_inventory::timers(&mut self.world);
        // M5 5g-9: what the characters are told (potions.md rule 26).
        self.world.note_connor_report();
        // M6 6a-1: the hook icon (ropeandhook.md rule 7).
        self.world.rope_icon_step();
        // M5 5g-7: Clarity's Reveal calls (potions.md rule 31; tile-puzzle.md rule 38 for KQSwampTile).
        for (name, on) in std::mem::take(&mut self.world.reveal_calls) {
            let key = name.to_ascii_lowercase();
            if let Some(tile) = self.world.swamp_tiles.get(&key).cloned() {
                let safe = self.is_swamp_tile_safe(&key);
                if on {
                    if safe {
                        let pairs = crate::swamp_tile::reveal_pairs(tile.height_num);
                        if !pairs.is_empty() {
                            let vec_pairs: Vec<(String, String)> = pairs.iter().map(|&(a, b)| (a.to_string(), b.to_string())).collect();
                            if let Some(t) = self.world.swamp_tiles.get_mut(&key) {
                                t.revealed = true;
                            }
                            self.world.bmp_swaps.insert(key, vec_pairs);
                        }
                        self.world.item_note(format!(
                            "clarity: KQSwampTile {name} (safe, heightNum {}): Reveal True -> green highlights ON (tile-puzzle.md rule 38)",
                            tile.height_num
                        ));
                    } else {
                        self.world.item_note(format!("clarity: KQSwampTile {name} (unsafe): Reveal True -> no highlight (tile-puzzle.md rule 38)"));
                    }
                } else {
                    if let Some(t) = self.world.swamp_tiles.get_mut(&key) {
                        t.revealed = false;
                    }
                    if self.world.bmp_swaps.remove(&key).is_some() {
                        self.world.item_note(format!("clarity: KQSwampTile {name}: Reveal False -> original textures restored (tile-puzzle.md rule 38)"));
                    } else {
                        self.world.item_note(format!("clarity: KQSwampTile {name}: Reveal False -> unchanged (tile-puzzle.md rule 38)"));
                    }
                }
                continue;
            }
            let word = if on { "True" } else { "False" };
            let line = if self.call_named(&name, &["Reveal", word]) { format!("{name}: its script gets Reveal {word}") } else { format!("{name}: no script: Reveal {word} not called") };
            self.world.item_note(format!("clarity: {line} (potions.md rule 31)"));
        }
        self.drain_swamp_tile_hits();
        self.drain_bolt_die_calls();
        let dt = (1.0 / crate::UPDATES_PER_SECOND) as f32;
        for i in 0..self.world.doors.len() {
            let a = self.world.doors[i].door.advance(dt);
            let d = &self.world.doors[i].door;
            let name = d.name.clone();
            if a.from != a.to {
                let line = format!(
                    "door {name}: movement {} phase {:.4} -> {:.4} frame {} turn {:.2} deg state {}",
                    a.finished_movement.as_deref().unwrap_or(d.movement_name()),
                    a.from,
                    a.to,
                    d.movement().map_or(0, |m| m.frame_at(a.to)),
                    turn_degrees(&d.movement().map_or_else(crate::door::identity, |m| m.turn_at_frame(m.frame_at(a.to)))),
                    d.state.name()
                );
                self.world.note(line);
            }
            let at = self.world.doors[i].door.player.base.position;
            for cue in &a.cues {
                let what = self.world.cue_action(&name, &format!("door {name}"), cue, at);
                self.world.note(format!("door {name}: cue '{cue}' fires ({what})"));
            }
            if let Some(st) = &a.started {
                let line = started_line(&format!("door {name}"), st, &self.world.doors[i].door.player.movements, "rule 8: the movement before it ended");
                self.world.note(line);
            }
            if let Some(p) = &a.problem {
                self.world.note(format!("door {name}: {p}"));
            }
            if let Some(m) = &a.finished_movement {
                let d = &self.world.doors[i].door;
                self.world.note(format!(
                    "door {name}: movement '{m}' finished; state {}, shows '{}' (frame {}, turn {:.2} deg){}",
                    d.state.name(),
                    d.movement_name(),
                    d.frame(),
                    turn_degrees(&d.turn()),
                    a.finished.map_or(String::new(), |c| format!("; calls its script with {c}"))
                ));
            }
            if let Some(call) = a.finished {
                self.call_door(i, &[call]);
            }
            // clicking.md rule 21: after Open/Close, EndLoop through the queue.
            if let Some(m) = &a.finished_movement {
                let has_script = self.world.doors[i].script.is_some();
                self.world.movement_ended(&name, m, has_script);
            }
        }
        for i in 0..self.world.chests.len() {
            let a = self.world.chests[i].chest.advance(dt);
            let c = &self.world.chests[i].chest;
            let name = c.name.clone();
            if a.from != a.to {
                let line = format!("chest {name}: movement {} phase {:.4} -> {:.4} frame {}", c.movement_name(), a.from, a.to, c.frame());
                self.world.note(line);
            }
            let at = self.world.chests[i].chest.placement().position;
            for cue in &a.cues {
                let what = self.world.cue_action(&name, &format!("chest {name}"), cue, at);
                self.world.note(format!("chest {name}: cue '{cue}' fires ({what})"));
            }
            if let Some(st) = &a.started {
                let why = if a.finished.is_some() { "rule 8: the movement before it ended" } else { "rule 3: no current movement name" };
                let line = started_line(&format!("chest {name}"), st, &self.world.chests[i].chest.player.movements, why);
                self.world.note(line);
            }
            if let Some(m) = a.finished {
                // chests.md rule 6, clicking.md rule 21: EndLoop through the queue.
                let after = if a.started.is_some() { "the waiting movement plays" } else { "stays on its last frame" };
                self.world.note(format!("chest {name}: movement '{m}' finished; {after}"));
                let has_script = self.world.chests[i].script.is_some();
                self.world.movement_ended(&name, &m, has_script);
            }
        }
        for i in 0..self.world.objects.len() {
            // U-3 (object-lighting.md rule 37): frozen far or off.
            if self.world.frozen.contains(&self.world.objects[i].player.name.to_ascii_lowercase()) {
                continue;
            }
            let a = self.world.objects[i].player.advance(dt);
            if self.world.objects[i].player.loops_move_base {
                if let Some(own) = a.travel.filter(|_| a.started.is_none() || a.finished.is_some()) {
                    let r = self.world.objects[i].player.base.rotation;
                    for j in 0..3 {
                        self.world.objects[i].player.base.position[j] += (0..3).map(|k| own[k] * r[k][j]).sum::<f32>();
                    }
                }
            }
            let p = &self.world.objects[i].player;
            let name = p.name.clone();
            if a.from != a.to {
                let line = format!("object {name}: movement {} phase {:.4} -> {:.4} frame {}", p.movement_name(), a.from, a.to, p.frame());
                self.world.note(line);
            }
            let at = self.world.objects[i].player.placement().position;
            for cue in &a.cues {
                let what = self.world.cue_action(&name, &format!("object {name}"), cue, at);
                self.world.note(format!("object {name}: cue '{cue}' fires ({what})"));
            }
            if let Some(st) = &a.started {
                let why = if a.finished.is_some() { "rule 8: the movement before it ended" } else { "rule 3: no current movement name" };
                let line = started_line(&format!("object {name}"), st, &self.world.objects[i].player.movements, why);
                self.world.note(line);
            }
            if let Some(m) = a.finished {
                if self.world.objects[i].player.once {
                    self.anim_once_ended(i, &m);
                    continue;
                }
                // anim-scripts.md rule 8, clicking.md rule 21: EndLoop
                // through the queue, naming the movement that ended.
                let after = if a.started.is_some() { "the waiting movement plays" } else { "stays on its last frame" };
                self.world.note(format!("object {name}: movement '{m}' finished; {after}"));
                let has_script = self.world.objects[i].script.is_some();
                self.world.movement_ended(&name, &m, has_script);
            }
        }
        // The other animated objects (3i-4): only starts, cues and ends
        // are logged here (their phases go to anim.log).
        let now = self.world.now();
        let update = self.world.updates;
        for i in 0..self.world.anims.len() {
            if self.world.anims[i].gone {
                continue;
            }
            // A character (M4 4d-3): its states drive the player, and only
            // while near or far (characters.md rule 11).
            // U-3: updated only with the tick (near), not when far.
            let lower = self.world.anims[i].player.name.to_ascii_lowercase();
            let in_range = self.world.characters_in_range.contains(&lower) && !self.world.frozen.contains(&lower);
            let boulder_frozen = self.world.anims[i].boulder.is_some_and(|b| b.frozen);
            if self.world.anims[i].character.is_none() && (self.world.frozen.contains(&lower) || boulder_frozen) {
                continue;
            }
            let connor_at = self.world.connor_at.map(|p| [p[0], p[1]]);
            let obj = &mut self.world.anims[i];
            let was_tree_base = obj
                .character
                .as_deref()
                .is_some_and(|c| c.mandragore_tree.is_some())
                .then_some((obj.player.base.position, obj.player.base.rotation));
            let (a, notes) = match obj.character.as_deref_mut() {
                Some(c) => {
                    c.in_range = in_range;
                    c.connor_at = connor_at;
                    let step = c.update_with_alts(&mut obj.player, now, dt, update, &self.world.alt_anms);
                    match step.played {
                        Some(a) => (a, step.notes),
                        None => continue,
                    }
                }
                None => {
                    let a = obj.player.advance(dt);
                    if obj.player.loops_move_base {
                        if let Some(own) = a.travel.filter(|_| a.started.is_none() || a.finished.is_some()) {
                            let r = &obj.player.base.rotation;
                            for j in 0..3 {
                                obj.player.base.position[j] += (0..3).map(|k| own[k] * r[k][j]).sum::<f32>();
                            }
                        }
                    }
                    (a, Vec::new())
                }
            };
            if let Some((old_pos, old_rot)) = was_tree_base {
                let now_base = self.world.anims[i].player.base;
                if now_base.position != old_pos || now_base.rotation != old_rot {
                    self.world.sync_mandragore_roots(i);
                }
            }
            let who = self.world.anims[i].player.name.clone();
            for n in notes {
                // M5 5c: the character's own fight lines go to fight.log too.
                match n.strip_prefix("fight: ") {
                    Some(f) => self.world.fight_note(&who, f),
                    None => self.world.character_note(&who, n),
                }
            }
            // A character's click box (or loops_move_base object like KQLavaTile) is where it is.
            if self.world.anims[i].character.is_some() || self.world.anims[i].player.loops_move_base {
                let now_at = self.world.anims[i].player.placement();
                if let Some(c) = self.world.clickables.iter_mut().find(|c| c.name.eq_ignore_ascii_case(&who)) {
                    c.placement = now_at;
                }
            }
            let p = &self.world.anims[i].player;
            let (name, at) = (p.name.clone(), p.placement().position);
            for cue in &a.cues {
                // fighting.md rule 13 (M5 5c): a fighter's `Do` cue.
                if cue.trim().eq_ignore_ascii_case("do") && self.world.anims[i].character.as_deref().is_some_and(|c| c.fight.is_some()) {
                    self.world.character_do(i);
                    continue;
                }
                let what = self.world.cue_action(&name, &format!("object {name}"), cue, at);
                self.world.note(format!("object {name}: cue '{cue}' fires ({what})"));
            }
            if let Some(st) = &a.started {
                let why = if a.finished.is_some() { "rule 8: the movement before it ended" } else { "rule 3: no current movement name" };
                let line = started_line(&format!("object {name}"), st, &self.world.anims[i].player.movements, why);
                self.world.note(line);
            }
            if let Some(m) = a.finished {
                // anim-scripts.md rule 11 (M5 5d-1; Q215): a KQAnimOnce's end
                // sends its loaded shape filename (when known) as `$5` on Cue 300.
                if self.world.anims[i].player.once {
                    self.world.note(format!("object {name} (KQAnimOnce): movement '{m}' finished: its script gets Die {DIE_KIND} (rules 11, 20)"));
                    if !self.call_named(&name, &["Die", DIE_KIND]) {
                        self.world.note(format!("object {name} (KQAnimOnce): no script; Die not called"));
                    }
                    let reported = self.world.anims[i]
                        .player
                        .movement()
                        .map(|mv| mv.shape.as_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or(&m)
                        .to_string();
                    self.world.report_end(&name, &reported, false);
                    if self.world.anims[i].player.delete_when_done {
                        let at = format!("{name}: KQAnimOnce done");
                        if self.world.delete_one(&name, &at) {
                            self.world.note(format!("object {name} (KQAnimOnce): deleted (setDeleteWhenDone, rule 11.3)"));
                        }
                    }
                    continue;
                }
                let after = if a.started.is_some() { "the waiting movement plays" } else { "stays on its last frame" };
                self.world.note(format!("object {name}: movement '{m}' finished; {after}"));
                let w = &self.world;
                let has_script = w.anims[i].script.is_some() || w.clickables.iter().any(|c| c.script.is_some() && c.name.eq_ignore_ascii_case(&name));
                self.world.movement_ended(&name, &m, has_script);
                if self.world.anims[i].lava_tile.is_some() {
                    self.world.lava_tile_end_loop(i, &m, now);
                    continue;
                }
                if self.world.anims[i].push_tile.is_some() {
                    self.world.push_tile_end_loop(i, &m, now);
                    continue;
                }
                // T-3 (fighting.md 7a "Dying"): a stage of the tower
                // skeleton's fall ended: the next one.
                let stage = self.world.anims[i].character.as_deref().and_then(|c| c.tower.as_ref()).and_then(|t| t.fall);
                if stage.and_then(|f| f.movement()).is_some_and(|f| f.eq_ignore_ascii_case(&m)) {
                    self.tower_fall_next(i, now);
                    continue;
                }
                // fighting.md 7b (B3-4): root sinking (`Die`) enters underground wait;
                // root `Birth` resurfaces or enters permanent death if tree died.
                if m.eq_ignore_ascii_case("Die") && self.world.mandragore_root_die_ended(i, now) {
                    continue;
                }
                if m.eq_ignore_ascii_case("Birth") && self.world.mandragore_root_resurfaced(i, now) {
                    continue;
                }
                if m.eq_ignore_ascii_case("rebirth") && self.world.dragon_head_rebirth_ended(i, now) {
                    continue;
                }
                // fighting.md rule 32 (M5 5c-7): its die movement ended.
                let dying = self.world.anims[i].character.as_deref().and_then(|c| c.fight.as_ref()).and_then(|f| f.dying.clone());
                if dying.flatten().is_some_and(|d| d.eq_ignore_ascii_case(&m)) {
                    self.world.death_ended(i, now);
                }
            }
        }
        // fighting.md rules 31, 31a: `NewInvItem` is the item a death made
        // last (before the `Die` calls that may read it).
        if let Some(item) = self.world.new_inv_item.take() {
            self.world.note(format!("NewInvItem = {item} (made by a death, fighting.md rules 31, 31a)"));
            self.scripts.vars.set("NewInvItem", item);
        }
        // Rule 32.3: the dead's scripts get `Die <kind>`.
        for (name, kind) in std::mem::take(&mut self.world.die_calls) {
            if !self.call_named(&name, &["Die", kind]) {
                self.world.fight_note(&name, format!("no script: Die {kind} not called (rule 32)"));
            }
            // anim-scripts.md rule 38 (Q162): a dead character is removed
            // after its own `Die`; its corpse has no name of its own.
            if self.world.anims.iter().any(|a| a.gone && a.character.is_some() && a.player.name.eq_ignore_ascii_case(&name)) {
                self.world.deleted.insert(name.to_ascii_lowercase());
            }
        }
        for name in std::mem::take(&mut self.world.immune_calls) {
            if !self.call_named(&name, &["ProjImmune"]) {
                self.world.fight_note(&name, "no script: ProjImmune not called (ranged-weapons.md rule 30)");
            }
        }
        // azriel-hammer.md rule 8 (M6 6b-2): the hammer on the lever.
        for name in std::mem::take(&mut self.world.hammer_calls) {
            if !self.call_named(&name, &["ConnorAction"]) {
                self.world.fight_note(&name, "no script: ConnorAction from the hammer not called (azriel-hammer.md rule 8)");
            }
        }
        // characters.md rule 15 (Q156): state changes, handled below.
        self.world.state_changes();
        // Thrown items fly after the characters' movers (M5 5e-1:
        // `World::flights_step`, called with the buildings and objects).
        // Q119: nothing sent with delay 0 waits for the next update.
        let late = self.handle_due(now);
        if late > 0 {
            self.world.note(format!("{late} event(s) sent with delay 0 during this update handled before drawing (anim-scripts.md rule 8, Q119)"));
        }
        self.world.characters_due(now);
        self.world.updates += 1;
    }

    /// A `KQAnimOnce`'s movement ended (`anim-scripts.md` rule 11, `Q215`):
    /// its script gets `Die`, its listener `Cue 300 0 <shapeFilename>`
    /// (falling back to the movement name if unset), then it is deleted if
    /// `setDeleteWhenDone` asked. No `EndLoop`, no waiting movement.
    fn anim_once_ended(&mut self, i: usize, movement: &str) {
        let name = self.world.objects[i].name().to_string();
        let reported = self.world.objects[i]
            .player
            .movement()
            .map(|mv| mv.shape.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(movement)
            .to_string();
        self.world.note(format!("object {name} (KQAnimOnce): movement '{movement}' finished: its script gets Die {DIE_KIND} (rules 11, 20)"));
        self.call_object(i, &["Die", DIE_KIND]);
        self.world.report_end(&name, &reported, false);
        if self.world.objects[i].delete_when_done {
            let at = format!("{name}: KQAnimOnce done");
            if self.world.delete_one(&name, &at) {
                self.world.note(format!("object {name} (KQAnimOnce): deleted (setDeleteWhenDone, rule 11.3)"));
            } else {
                self.world.note(format!("object {name} (KQAnimOnce): setDeleteWhenDone, but already deleted (by its script)"));
            }
        }
    }

    fn handle(&mut self, e: Pending) {
        let from = if e.from.is_empty() { String::new() } else { format!(" (sent by {})", e.from) };
        // sound.md rule 57f: a script's push or pop, now due.
        if e.target == MUSIC_TARGET {
            let name = e.data.first().cloned().unwrap_or_default();
            let req = if e.kind == "KQMusic::push" { MusicRequest::Push(name) } else { MusicRequest::Pop(name) };
            self.world.note(format!("{} now due{from}: handed to the music", req.describe()));
            self.world.music.push(req);
            return;
        }
        // talking.md rule 13: a notify group's TalkComplete, a moment after
        // the line ended.
        if e.kind == "TalkComplete" {
            let line = if self.world.is_gone(&e.target) {
                "deleted; dropped".to_string()
            } else {
                let mut args = vec!["TalkComplete"];
                args.extend(e.data.iter().map(String::as_str));
                if self.call_named(&e.target, &args) { "its script ran".to_string() } else { "no object with a script by that name; dropped".to_string() }
            };
            let line = format!("TalkComplete {} to {}{from}: {line}", e.data.join(" "), e.target);
            self.world.talk.log.push(format!("t {:8.3}: {line}", self.world.now()));
            self.world.note(line);
            return;
        }
        // T-4a (fighting.md 7a): the tower skeleton hears Connor's state
        // changes itself (it has no script).
        if e.kind == "StateChange" && self.tower_hears(&e, &from) {
            return;
        }
        // characters.md rule 15 (Q156): `$3` who changed, `$4` old, `$5` new.
        if e.kind == "StateChange" {
            let line = if self.world.is_gone(&e.target) {
                "deleted; dropped".to_string()
            } else {
                let mut args = vec!["StateChange"];
                args.extend(e.data.iter().map(String::as_str));
                if self.call_named(&e.target, &args) { "its script ran".to_string() } else { "no object with a script by that name; dropped".to_string() }
            };
            self.world.note(format!("StateChange {} to {}{from}: {line}", e.data.join(" "), e.target));
            return;
        }
        // clicking.md rule 21: reserved cue numbers.
        if e.kind == "KQCueEvent" && !self.world.is_gone(&e.target) {
            match e.data.first().map(String::as_str) {
                Some(CUE_END_LOOP) => {
                    let m = e.data.get(2).cloned().unwrap_or_default();
                    self.world.note(format!("KQCueEvent {CUE_END_LOOP} to {}{from}: EndLoop {m}", e.target));
                    if !self.call_named(&e.target, &["EndLoop", &m]) {
                        self.world.note(format!("{}: no object with a script by that name; EndLoop dropped", e.target));
                    }
                    return;
                }
                Some(CUE_PROJECTILE) => {
                    let n2 = e.data.get(1).and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
                    self.world.launch_object_projectile(&e.target, n2, &format!("KQCueEvent {CUE_PROJECTILE}{from}"));
                    // ranged-weapons.md rule 34 (Q200 a): falls through so the object's script receives `Cue 500 ...`.
                }
                _ => {}
            }
        }
        if let Some(i) = self.world.trap_index(&e.target) {
            let was = std::mem::replace(&mut self.world.in_trap, true);
            if e.kind == TRAP_LOOKUP {
                // traps.md rule 15a (D-9a).
                let t = &self.world.traps[i].settings;
                if t.lookup_call && t.script.is_some() {
                    self.world.note(format!("trap {}: lookup notice{from}: lookupCall=1: Lookup (traps.md rule 15a)", e.target));
                    self.call_trap(i, &["Lookup"]);
                } else {
                    self.world.note(format!("trap {}: lookup notice{from}: {}; nothing", e.target, if t.lookup_call { "no script" } else { "no lookupCall" }));
                }
            } else if e.kind == "KQCueEvent" {
                // traps.md "Spirit traps" (D-9b): Cue 1 a spirit is passing,
                // Cue 0 it has left; Cue 2 also counts as left (the user's
                // choice 2026-10-31: the data never sends 0).
                if let Some(damage) = self.world.traps[i].settings.spirit_damage {
                    let cue = e.data.first().map(String::as_str).unwrap_or("");
                    let t = &mut self.world.traps[i];
                    let connor_in = t.inside.iter().any(|n| n.eq_ignore_ascii_case(CONNOR));
                    match cue {
                        "1" => {
                            t.spirit_here = true;
                            self.world.note(format!("spirit trap {}: Cue 1: a spirit is passing; Connor inside: {connor_in}", e.target));
                            if connor_in {
                                self.world.spirit_drain(&e.target, damage, "a spirit came while Connor is inside");
                            }
                        }
                        "0" | "2" => {
                            t.spirit_here = false;
                            let ours = if cue == "2" { " (Cue 2 counted as left: the user's choice, not the original)" } else { "" };
                            self.world.note(format!("spirit trap {}: Cue {cue}: the spirit has left{ours}", e.target));
                        }
                        _ => self.world.note(format!("spirit trap {}: Cue {cue}: not a spirit cue; nothing", e.target)),
                    }
                }
                // traps.md rule 14, as doors (rule 23).
                let args = cue_args(&e.data);
                self.world.note(format!("KQCueEvent {} to trap {}{from}", e.data.join(" "), e.target));
                let refs: Vec<&str> = args.iter().map(String::as_str).collect();
                self.call_trap(i, &refs);
            } else {
                self.world.note(format!("event {} {} to trap {}{from}: not handled for traps", e.kind, e.data.join(" "), e.target));
            }
            self.world.in_trap = was;
            return;
        }
        if self.world.is_gone(&e.target) {
            self.world.note(format!("event {} {} to {}{from}: deleted; dropped", e.kind, e.data.join(" "), e.target));
            return;
        }
        if self.world.loading.contains(&e.target.to_ascii_lowercase()) {
            self.world.note(format!("event {} {} to {}{from}: loaded by loadKQ, handed over after this update: held until then (objects.md \"Where a world's objects come from\" rule 6)", e.kind, e.data.join(" "), e.target));
            self.world.held_for_load.push(e);
            return;
        }
        if e.kind == "KQStatsChangeRequestEvent" {
            self.stats_change(&e, &from);
            return;
        }
        if e.kind == "KQAttackEvent" {
            self.attack_event(&e, &from);
            return;
        }
        // emitters.md "KQPuzzleCommand" (Batch 6): controls a KQTerrainAnimator step-by-step.
        if e.kind == "KQPuzzleCommand" {
            let cmd = e.data.first().map(|s| number_value(s) as i32).unwrap_or(0);
            let at = format!("KQPuzzleCommand {cmd} to {}{from}", e.target);
            self.world.note(format!("{at}: handed to ground animators (emitters.md \"KQPuzzleCommand\")"));
            self.world.requests.push(Request::GroundAnimPuzzle {
                name: e.target,
                cmd,
                at,
            });
            return;
        }
        // fighting.md 7c (Batch 6): Cue 300 from dl_cut/dr_cut.kqs on KQDragonHead.
        if e.kind == "KQCueEvent" && e.data.first().map(String::as_str) == Some(CUE_HEARD_END) {
            if let Some(j) = self.world.character_index(&e.target).filter(|&j| {
                self.world.anims[j].character.as_deref().is_some_and(|c| c.dragon_head.is_some())
            }) {
                let now = self.world.now();
                self.world.dragon_head_cut_ended(j, now);
                self.flush_calls();
                return;
            }
        }
        // fighting.md 7a (Q195, U-2): the end of a camera flight sends
        // Cue 201 to Connor; unless he is in a Tile state he passes it on
        // to every object on his state-change list.
        if e.kind == "KQCueEvent" && e.target.eq_ignore_ascii_case(CONNOR) && e.data.first().map(String::as_str) == Some(crate::tower_skeleton::CUE_REAL_ALARM) {
            let tile = self.world.connor_state == Some(crate::character::state_number::TILE);
            let to: Vec<String> = self.world.notify.get("connor").cloned().unwrap_or_default().into_iter().filter(|r| !r.eq_ignore_ascii_case(CONNOR)).collect();
            if tile {
                self.world.note(format!("KQCueEvent 201 to Connor{from}: he is in a Tile state: not passed on (fighting.md 7a)"));
            } else {
                self.world.note(format!("KQCueEvent 201 to Connor{from}: passed on to his state-change list: {} (fighting.md 7a)", if to.is_empty() { "nobody".to_string() } else { to.join(", ") }));
                let now = self.world.now();
                for r in to {
                    self.world.queue.send(now, 0.0, &r, "KQCueEvent", &e.data, "Connor passes Cue 201 on");
                }
            }
            return;
        }
        // barren-startup.md rules 4-7 (Q223 a): KQCueEvent 3456 on Connor
        // unconditionally runs his normal speech routine for Barren's arrival
        // remark (5000/0/0/45/1..0, no turn, normal fade).
        if e.kind == "KQCueEvent"
            && e.target.eq_ignore_ascii_case(CONNOR)
            && e.data.first().map(String::as_str) == Some("3456")
        {
            let at = format!("KQCueEvent 3456 to Connor{from}");
            self.run_lines(&["KQMonster::speak Connor Connor 5000 0 0 45 1 0".to_string()], &at);
            return;
        }
        // T-3 (fighting.md 7a "Dying"): Cue 50 during its fall.
        if e.kind == "KQCueEvent" && e.data.first().map(String::as_str) == Some(crate::tower_skeleton::CUE_FALL) {
            if let Some(j) = self.world.anims.iter().position(|a| a.player.name.eq_ignore_ascii_case(&e.target) && a.character.as_deref().and_then(|c| c.tower.as_ref()).is_some_and(|t| t.fall.is_some())) {
                self.tower_cue50(j, &from);
                return;
            }
        }
        // fighting.md 7a (T-1; U-2, Q195): Cue 201 after its greeting:
        // the camera follows Connor, controls and first person back, its
        // real alarm radius; its line if Connor is invisible.
        if e.kind == "KQCueEvent" && e.data.first().map(String::as_str) == Some(crate::tower_skeleton::CUE_REAL_ALARM) {
            if let Some(j) = self.world.character_index(&e.target) {
                if self.world.anims[j].character.as_deref().is_some_and(|c| c.tower.is_some()) {
                    self.tower_cue201(j, &from);
                    return;
                }
            }
        }
        // pushing.md rule 12c (B4-3): KQBoulder pauses on Cue 50 sent 0.5 s after add.
        if e.kind == "KQCueEvent" && e.data.first().map(String::as_str) == Some("50") {
            if let Some(i) = self.world.anim_index(&e.target).filter(|&i| !self.world.anims[i].gone && self.world.anims[i].boulder.is_some()) {
                let name = self.world.anims[i].player.name.clone();
                if let Some(b) = self.world.anims[i].boulder.as_mut() {
                    b.forced_active = false;
                    b.frozen = true;
                }
                self.world.frozen.insert(name.to_ascii_lowercase());
                self.world.make_active_overrides.insert(name.to_ascii_lowercase(), false);
                self.world.requests.push(Request::MakeActive {
                    name: name.clone(),
                    on: false,
                    at: format!("KQCueEvent 50{from}"),
                });
                self.world.note(format!(
                    "KQCueEvent 50 to KQBoulder {name}{from}: forced active cleared, animation frozen (pushing.md rule 12c)"
                ));
                return;
            }
        }
        if self.deliver_lava_tile(&e, &from) {
            return;
        }
        // objects.md "Loops that move the whole object" rule 3 (batch 2,
        // D-1): on an object it is a `move` with the same flag bits; only
        // 7 numbers are read after the flags (the 8th is ignored). Also
        // handles `KQMoveEvent` targeting `Connor` (`tiletps.cs`/`tiletpn.cs`)
        // or `KQCamera` by forwarding to `move_command`.
        if e.kind == "KQMoveEvent" {
            let is_actor = !e.target.eq_ignore_ascii_case(CONNOR) && !e.target.eq_ignore_ascii_case("KQCamera");
            if is_actor {
                // Q176 (answered; I-2 not built, the user's choice
                // 2026-10-31): in the original a relative move from the
                // object's own cue nearly cancels its loop's leftover (the
                // death-hall stones keep +0.011 a cycle, about 18 units an
                // hour). We draw a loop's pose from its phase, so there is no
                // leftover and the stones stay level; the move is not applied.
                let own_cue = e.from.eq_ignore_ascii_case(&format!("a cue of {}", e.target));
                if own_cue && e.data.first().is_some_and(|f| number_value(f) as u32 & 1 != 0) {
                    self.world.note(format!("KQMoveEvent {} to {}{from}: a relative move from its own loop's cue: not applied, our loops leave no leftover (stand-in, Q176)", e.data.join(" "), e.target));
                    return;
                }
            }
            let mut words = vec!["move".to_string(), e.target.clone()];
            words.extend(e.data.iter().take(7).cloned());
            let at = format!("KQMoveEvent{from}");
            self.world.move_command(&words, &at);
            return;
        }
        // anim-scripts.md rules 4-5: Connor takes the request as every
        // animated object does; his walker is the viewer's.
        if e.kind == "KQAnimPlayEvent" && e.target.eq_ignore_ascii_case(CONNOR) {
            let movement = e.data.first().cloned().unwrap_or_default();
            self.world.note(format!("KQAnimPlayEvent {movement} to Connor{from}: handed to his walker (anim-scripts.md rules 4-5)"));
            self.world.requests.push(Request::ConnorAnim { movement, at: format!("KQAnimPlayEvent{from}") });
            return;
        }
        // anim-scripts.md rule 4 for the other animated objects (3i-4).
        if let Some(i) = self.world.anim_index(&e.target).filter(|_| e.kind == "KQAnimPlayEvent") {
            self.world.start_up_character(i, &format!("KQAnimPlayEvent {}", e.data.join(" ")));
            let line = anim_request(&mut self.world.anims[i].player, &e.data, &format!("object {}", e.target), &from);
            self.world.note(line);
            return;
        }
        // A cue to a character (or another animated object) with a script:
        // its own script gets `Cue …`, as for objects (anim-scripts.md
        // rule 37: the ravens' `Cue 10`; Daventry's Shadow gets `Cue 10`
        // from `sdwtrap1.cs`).
        if e.kind == "KQCueEvent" && self.world.anim_index(&e.target).is_some_and(|i| self.world.anims[i].script.is_some()) {
            let args = cue_args(&e.data);
            self.world.note(format!("KQCueEvent {} to {}{from}", e.data.join(" "), e.target));
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            self.call_named(&e.target, &refs);
            return;
        }
        if let Some(i) = self.world.clickables.iter().position(|c| c.script.is_some() && c.name.eq_ignore_ascii_case(&e.target)) {
            if e.kind == "KQCueEvent" {
                let args = cue_args(&e.data);
                self.world.note(format!("KQCueEvent {} to {}{from}", e.data.join(" "), e.target));
                let refs: Vec<&str> = args.iter().map(String::as_str).collect();
                self.call_clickable(i, &refs);
            } else {
                // Their animation belongs to the viewer's anim_view (3f).
                self.world.note(format!("event {} {} to {}{from}: not handled for this object (its animation isn't run here yet)", e.kind, e.data.join(" "), e.target));
            }
            return;
        }
        if let Some(i) = self.world.object_index(&e.target) {
            match e.kind.as_str() {
                "KQAnimPlayEvent" => {
                    let line = anim_request(&mut self.world.objects[i].player, &e.data, &format!("object {}", e.target), &from);
                    self.world.note(line);
                }
                "KQCueEvent" => {
                    let args = cue_args(&e.data);
                    self.world.note(format!("KQCueEvent {} to object {}{from}", e.data.join(" "), e.target));
                    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
                    self.call_object(i, &refs);
                }
                other => self.world.note(format!("event {other} {} to object {}{from}: not handled for scripted objects", e.data.join(" "), e.target)),
            }
            return;
        }
        if let Some(i) = self.world.chest_index(&e.target) {
            if e.kind == "KQCueEvent" {
                let args = cue_args(&e.data);
                self.world.note(format!("KQCueEvent {} to chest {}{from}", e.data.join(" "), e.target));
                let refs: Vec<&str> = args.iter().map(String::as_str).collect();
                self.call_chest(i, &refs);
            } else if e.kind == "KQAnimPlayEvent" {
                // anim-scripts.md rule 4: chests are ordinary animated objects.
                let line = anim_request(&mut self.world.chests[i].chest.player, &e.data, &format!("chest {}", e.target), &from);
                self.world.note(line);
            } else {
                self.world.note(format!("event {} {} to chest {}{from}: not handled for chests (not in chests.md)", e.kind, e.data.join(" "), e.target));
            }
            return;
        }
        let Some(i) = self.world.door_index(&e.target) else {
            let why = if e.kind == "KQStatsChangeRequestEvent" { "stats are M5" } else { "object kind not implemented yet" };
            self.world.note(format!("event {} {} to {}{from}: not handled ({why})", e.kind, e.data.join(" "), e.target));
            return;
        };
        match e.kind.as_str() {
            "KQDoorEvent" => {
                let value = match e.data.first() {
                    None => None,
                    Some(v) => match v.parse::<i64>() {
                        Ok(n) => Some(n),
                        Err(_) => {
                            self.world.note(format!("KQDoorEvent value '{v}' is not a whole number; counts as no number (toggle)"));
                            None
                        }
                    },
                };
                let door = &mut self.world.doors[i].door;
                let (before, note) = door.door_event(value);
                let (after, name) = (door.state, door.name.clone());
                self.world.note(format!(
                    "KQDoorEvent {} to {name}{from}: state {} -> {}: {note}",
                    value.map_or("(no number)".to_string(), |v| v.to_string()),
                    before.name(),
                    after.name()
                ));
            }
            "KQAnimPlayEvent" => {
                // anim-scripts.md rule 4 (doors.md rule 6: the state stays).
                let door = &mut self.world.doors[i].door;
                let what = format!("door {} (state {})", door.name, door.state.name());
                let line = anim_request(&mut door.player, &e.data, &what, &from);
                self.world.note(line);
            }
            "KQCueEvent" => {
                // Rule 23: Cue, $3, $4, and $5 only if non-zero.
                let args = cue_args(&e.data);
                self.world.note(format!("KQCueEvent {} to {}{from}", e.data.join(" "), e.target));
                let refs: Vec<&str> = args.iter().map(String::as_str).collect();
                self.call_door(i, &refs);
            }
            other => self.world.note(format!("event {other} {} to {}{from}: not handled for doors", e.data.join(" "), e.target)),
        }
    }

    /// Advances queued help popups for this update (`interface.md` rules 53–58).
    pub fn tick_help(&mut self, hands_off: bool, wait_or_move: bool) {
        let now = self.world.now();
        let speaking = self.world.talk.is_talking(crate::talk::CONNOR);
        let portal = self.world.portal_asking();
        let logs = self.world.help.tick(now, hands_off, wait_or_move, speaking, portal);
        for line in logs {
            self.world.note(line);
        }
    }

}
