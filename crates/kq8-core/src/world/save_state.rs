//! Saving and restoring world state (kept states, doors, chests, tiles, dragons, events).

use super::*;

impl WorldState {
    /// The objects that have left this world (M6 6e-8, `world-change.md`
    /// rule 12: deleted objects are not in the kept world): deleted ones,
    /// items carried by Connor or used up, characters dead or gone. Lower
    /// case. On a return they are not loaded again.
    pub fn gone_names(&self) -> Vec<String> {
        let mut out: BTreeSet<String> = self.deleted.union(&self.prior_gone).cloned().collect();
        for o in &self.items.objects {
            if o.carried_by(crate::talk::CONNOR) || matches!(o.place, crate::item::Place::Gone) {
                out.insert(o.name.to_ascii_lowercase());
            }
        }
        for a in &self.anims {
            if a.gone {
                out.insert(a.player.name.to_ascii_lowercase());
            }
        }
        out.into_iter().collect()
    }

    /// The animated (not characters) and scripted objects still here whose
    /// movement, place or collision type changed since they were added
    /// (K-1, `world-change.md` rule 12). **Ours:** unchanged ones are
    /// left out (the original keeps every object): they load as on a
    /// first visit.
    pub fn kept_states(&self) -> Vec<KeptState> {
        let anims = self.anims.iter().filter(|a| !a.gone).map(|a| {
            let dying = a.character.as_deref().and_then(|c| c.fight.as_ref()).is_some_and(|f| f.dying.is_some());
            let anim_file = a.character.as_deref().and_then(|c| c.changed_anm_file.clone());
            let is_push_tile = a.push_tile.is_some();
            let collision_type = if is_push_tile {
                Some(
                    self.clickables
                        .iter()
                        .find(|c| !c.gone && c.name.eq_ignore_ascii_case(&a.player.name))
                        .map(|c| c.collision_type)
                        .unwrap_or(crate::push_tile::PUSH_TILE_TYPE),
                )
            } else if let Some(c) = a.character.as_deref() {
                Some(c.collision_type)
            } else {
                self.clickables
                    .iter()
                    .find(|c| !c.gone && c.name.eq_ignore_ascii_case(&a.player.name))
                    .map(|c| c.collision_type)
            };
            (&a.player, collision_type, true, dying, anim_file, is_push_tile)
        });
        let objects = self.objects.iter().filter(|o| !o.gone).map(|o| (&o.player, Some(o.collision_type), false, false, None, false));
        anims
            .chain(objects)
            .filter(|(p, collision_type, _, dying, anim_file, is_push_tile)| {
                let key = p.name.to_ascii_lowercase();
                *dying
                    || anim_file.is_some()
                    || self.prior_kept_states.contains(&key)
                    || self.plain_hidden.contains_key(&key)
                    || self.start_states.get(&key).is_some_and(|(movement, placement, start_type)| {
                        !p.movement_name().eq_ignore_ascii_case(movement)
                            || p.base != *placement
                            || (start_type.is_some() && collision_type != start_type)
                            || (*is_push_tile && collision_type != start_type)
                    })
            })
            .map(|(p, collision_type, is_anim, dying, anim_file, _)| {
                let key = p.name.to_ascii_lowercase();
                let hidden = if is_anim {
                    self.plain_hidden.get(&key).copied()
                } else {
                    self.objects.iter().find(|o| !o.gone && o.player.name.eq_ignore_ascii_case(&p.name)).map(|o| o.hidden)
                };
                KeptState {
                    name: p.name.clone(),
                    movement: p.movement_name().to_string(),
                    phase: p.phase,
                    waiting: p.waiting.clone(),
                    placement: p.base,
                    collision_type,
                    hidden,
                    dying,
                    anim_file,
                }
            })
            .collect()
    }

    /// Restores a character's `KQMonster::changeAnmFile` override loaded from
    /// a kept world or saved game so future swaps and saves keep using it.
    pub fn restore_changed_anm_file(&mut self, name: &str, anm_file: &str) {
        let Some(i) = self.anims.iter().position(|a| !a.gone && a.player.name.eq_ignore_ascii_case(name)) else {
            return;
        };
        let a = &mut self.anims[i];
        let Some(c) = a.character.as_deref_mut() else {
            return;
        };
        c.changed_anm_file = Some(anm_file.to_ascii_lowercase());
        a.player.loops_move_base = true;
    }

    /// Restores a character saved mid-death-animation so it finishes its die
    /// movement and runs its `Die` script (skipping `KQDragonHead`, which uses
    /// [`Self::restore_dragon_heads`]).
    pub fn restore_dying_character(&mut self, name: &str, movement: &str, phase: f32) {
        let Some(i) = self.anims.iter().position(|a| !a.gone && a.player.name.eq_ignore_ascii_case(name)) else {
            return;
        };
        let a = &mut self.anims[i];
        let Some(c) = a.character.as_deref_mut() else {
            return;
        };
        if c.dragon_head.is_some() {
            return;
        }
        c.state = crate::character::State::Die;
        c.gravity = false;
        c.collision_type = 0;
        c.collision_mask = 0;
        c.turn_to = None;
        c.special_hold = false;
        if let Some(ai) = c.ai.as_mut() {
            ai.active = false;
            ai.alarmed = false;
            ai.hunting = false;
            ai.on_way_home = false;
        }
        if let Some(f) = c.fight.as_mut() {
            f.stats.0[0] = 0;
            f.dying = Some(Some(movement.to_string()));
            f.flinching = None;
        }
        a.player.start_at_phase_with_speed(movement, phase, 1.0);
        a.player.started_this_update = false;
        let dead_name = a.player.name.clone();
        self.active_list.retain(|n| !n.eq_ignore_ascii_case(&dead_name));
    }

    /// The prepared files a script's `loadKQ` brought into this world
    /// while playing whose object is still here, in the order they came
    /// (M6 6e-8, `world-change.md` rules 12, 14.5: kept with the world and
    /// loaded again on a return; Daventry's `waterfa2.kq` from `bricks.cs`).
    /// Lower-case file names.
    pub fn came_in_files(&self) -> Vec<String> {
        let gone: BTreeSet<String> = self.gone_names().into_iter().collect();
        self.came_in.iter().filter(|(_, name)| !gone.contains(&name.to_ascii_lowercase())).map(|(file, _)| file.clone()).collect()
    }

    /// Seeds runtime-loaded `loadKQ` `(file, object_name)` pairs restored from a
    /// kept world or saved game so re-saving preserves `came_in`.
    pub fn seed_came_in(&mut self, pairs: impl IntoIterator<Item = (String, String)>) {
        for (file, name) in pairs {
            let entry = if file.contains(char::is_whitespace) { file } else { file.to_ascii_lowercase() };
            self.came_in.push((entry, name));
        }
    }

    /// Current door states for save/kept-world snapshots (`savefile.md` rule 25).
    pub fn kept_doors(&self) -> Vec<KeptDoorState> {
        self.doors
            .iter()
            .filter(|d| !d.gone)
            .map(|d| KeptDoorState {
                name: d.door.name.clone(),
                state: d.door.state,
                movement: d.door.movement_name().to_string(),
                phase: d.door.player.phase,
                waiting: d.door.player.waiting.clone(),
                placement: d.door.player.base,
                collision_type: d.collision_type,
            })
            .collect()
    }

    /// Current chest states for save/kept-world snapshots (`savefile.md` rule 26).
    pub fn kept_chests(&self) -> Vec<KeptChestState> {
        self.chests
            .iter()
            .filter(|c| !c.gone)
            .map(|c| KeptChestState {
                name: c.chest.name.clone(),
                state: c.chest.state,
                remembered: c.chest.remembered.clone(),
                movement: c.chest.movement_name().to_string(),
                phase: c.chest.player.phase,
                waiting: c.chest.player.waiting.clone(),
                placement: c.chest.player.base,
                hidden: c.hidden,
                collision_type: c.collision_type,
            })
            .collect()
    }

    /// Barren `KQLavaTile` runtime states that differ from their untouched `stop`/hidden state (`tile-puzzle.md` rule 42).
    pub fn kept_lava_tiles(&self) -> Vec<crate::save_game::SavedLavaTile> {
        let mut out = Vec::new();
        for a in &self.anims {
            let Some(lt) = a.lava_tile else { continue };
            if a.gone {
                continue;
            }
            let lower = a.player.name.to_ascii_lowercase();
            let hidden = self.hidden_now(&a.player.name, true);
            let bmp = self.bmp_swaps.get(&lower).and_then(|v| v.first()).map(|(_, dst)| dst.clone());
            let speed = a.player.speed();
            let mv = a.player.movement_name().to_string();
            let untouched = lt.mode == 0
                && lt.active_count == 0
                && !lt.force_down
                && !lt.use_alt_anim
                && !lt.reversing
                && hidden
                && bmp.is_none()
                && mv.eq_ignore_ascii_case("stop")
                && (a.player.base.position[2] + 700.0).abs() <= 0.5;
            if untouched {
                continue;
            }
            out.push(crate::save_game::SavedLavaTile {
                name: a.player.name.clone(),
                mode: lt.mode,
                active_count: lt.active_count,
                force_down: lt.force_down,
                use_alt_anim: lt.use_alt_anim,
                reversing: lt.reversing,
                hidden,
                speed,
                bmp,
                movement: mv,
                phase: a.player.phase,
                placement: a.player.base,
            });
        }
        out
    }

    /// Restores Barren `KQLavaTile` runtime states, hidden flags, texture swaps, and placements (`tile-puzzle.md` rule 42).
    pub fn restore_lava_tiles(&mut self, tiles: &[crate::save_game::SavedLavaTile]) {
        let mut restored = 0usize;
        for t in tiles {
            let Some(i) = self.anim_index(&t.name).filter(|&i| !self.anims[i].gone && self.anims[i].lava_tile.is_some()) else {
                continue;
            };
            let canonical = self.anims[i].player.name.clone();
            let lower = canonical.to_ascii_lowercase();
            self.anims[i].lava_tile = Some(crate::lava_tile::LavaTileState {
                mode: t.mode,
                active_count: t.active_count,
                force_down: t.force_down,
                use_alt_anim: t.use_alt_anim,
                reversing: t.reversing,
            });
            self.plain_hidden.insert(lower.clone(), t.hidden);
            if let Some(bmp) = &t.bmp {
                self.bmp_swaps.insert(lower.clone(), vec![("lvtile01.bmp".to_string(), bmp.clone())]);
            }
            self.anims[i].player.base = t.placement;
            let default_speed = self.anims[i]
                .player
                .movements
                .iter()
                .find(|m| m.name.eq_ignore_ascii_case(&t.movement))
                .map_or(t.speed, |m| m.speed);
            // Stationary movements (stop/stopup/stop1/stopup1) have default speed 0.0 and
            // repeat=1 with loops_move_base=1; never let a stale override keep them playing.
            let effective_speed = if default_speed == 0.0 { 0.0 } else { t.speed };
            self.anims[i].player.start_at_phase_with_speed(&t.movement, t.phase, effective_speed);
            if (effective_speed - default_speed).abs() <= 1e-6 {
                self.anims[i].player.speed_override = None;
            }
            self.anims[i].player.started_this_update = false;
            if let Some(c) = self.clickables.iter_mut().find(|c| !c.gone && c.name.eq_ignore_ascii_case(&canonical)) {
                c.placement = t.placement;
            }
            restored += 1;
        }
        if restored > 0 {
            self.note(format!("restore: restored {restored} KQLavaTile state(s) (tile-puzzle.md rule 42)"));
        }
    }

    /// IceWorld `KQDragonHead` runtime states for save/kept-world snapshots (`fighting.md` 7c).
    pub fn kept_dragon_heads(&self) -> Vec<crate::save_game::SavedDragonHead> {
        let mut out = Vec::new();
        for a in &self.anims {
            if a.gone {
                continue;
            }
            let Some(c) = a.character.as_deref() else { continue };
            let Some(dh) = c.dragon_head.as_ref() else { continue };
            let health = c.fight.as_ref().map_or(dh.orig_health, |f| f.stats.0[0]);
            let dying = c.fight.as_ref().is_some_and(|f| f.dying.is_some());
            out.push(crate::save_game::SavedDragonHead {
                name: a.player.name.clone(),
                health,
                dying,
                cauterized: dh.cauterized,
                cut_pending: dh.cut_pending,
                regrow_at: dh.regrow_at,
                rebirthing: dh.rebirthing,
                movement: a.player.movement_name().to_string(),
                phase: a.player.phase,
            });
        }
        out
    }

    /// Restores IceWorld `KQDragonHead` states, cauterize counter, and non-cauterized regrowth (`fighting.md` 7c).
    pub fn restore_dragon_heads(
        &mut self,
        heads: &[crate::save_game::SavedDragonHead],
        cauterize_spoken: bool,
        regrow_spoken: bool,
    ) {
        self.dragon_cauterize_spoken = cauterize_spoken;
        self.dragon_regrow_spoken = regrow_spoken;
        self.dragon_cauterized_count = 0;
        let now = self.now();
        for s in heads {
            let Some(i) = self.anim_index(&s.name).filter(|&i| !self.anims[i].gone) else {
                continue;
            };
            let (name, regrow_scheduled) = {
                let a = &mut self.anims[i];
                let name = a.player.name.clone();
                let Some(c) = a.character.as_deref_mut() else { continue };
                let Some(dh) = c.dragon_head.as_mut() else { continue };
                dh.cauterized = s.cauterized;
                dh.cut_pending = false;
                dh.rebirthing = s.rebirthing;
                dh.regrow_at = s.regrow_at;
                if s.dying {
                    if let Some(f) = c.fight.as_mut() {
                        f.stats.0[0] = 0;
                        f.dying = Some(None);
                        f.flinching = None;
                    }
                    c.state = crate::character::State::Die;
                    c.gravity = false;
                    c.collision_type = 0;
                    c.collision_mask = 0;
                    c.turn_to = None;
                    c.special_hold = false;
                    if let Some(ai) = c.ai.as_mut() {
                        ai.active = false;
                        ai.alarmed = false;
                        ai.hunting = false;
                        ai.on_way_home = false;
                        a.player.base.position = ai.home;
                    }
                    if s.cauterized {
                        self.dragon_cauterized_count += 1;
                        a.player.start_at_phase_with_speed("synge", s.phase, 1.0);
                    } else {
                        if dh.regrow_at.is_none() {
                            dh.regrow_at = Some(now + f64::from(dh.dead_pause));
                        }
                        let anim = if s.rebirthing { "rebirth" } else { "lopt" };
                        a.player.start_at_phase_with_speed(anim, s.phase, 1.0);
                    }
                    a.player.started_this_update = false;
                } else {
                    if let Some(f) = c.fight.as_mut() {
                        f.stats.0[0] = s.health;
                        f.dying = None;
                    }
                    if s.rebirthing {
                        c.collision_type = 0;
                        c.collision_mask = 0;
                    }
                    a.player.start_at_phase_with_speed(&s.movement, s.phase, 1.0);
                    a.player.started_this_update = false;
                }
                (name, dh.regrow_at)
            };
            if s.dying {
                self.active_list.retain(|n| !n.eq_ignore_ascii_case(&name));
            }
            self.fight_note(
                &name,
                format!(
                    "restored KQDragonHead (fighting.md 7c): dying={} cauterized={} regrow_at={regrow_scheduled:?} rebirthing={} cauterized_count={}",
                    s.dying, s.cauterized, s.rebirthing, self.dragon_cauterized_count
                ),
            );
        }
    }

    /// All loose/dropped items currently in the world (`WorldInventory.kq`, `savefile.md` rule 16).
    pub fn world_items(&self) -> Vec<ItemObject> {
        self.items
            .objects
            .iter()
            .filter(|o| o.in_world())
            .cloned()
            .collect()
    }

    /// Pending timed events in `worldState.kq` string form (`savefile.md` rule 11).
    pub fn pending_event_strings(&self) -> Vec<String> {
        self.queue
            .pending()
            .iter()
            .map(crate::events::format_kq_event)
            .collect()
    }

    /// Re-queues saved `worldState.kq` event strings (`savefile.md` rule 11).
    pub fn restore_event_strings(&mut self, events: &[String]) {
        for raw in events {
            if let Some((due, target, kind, data)) = crate::events::parse_kq_event(raw) {
                self.queue
                    .push_raw(due, target, kind, data, "worldState.kq restore".into());
            }
        }
    }

    /// Returns `(trap_name, inside_names)` for every live trap with at least
    /// one visitor currently inside (`traps.md` rule 8c, `savefile.md` rule 30).
    pub fn kept_trap_visitors(&self) -> Vec<(String, Vec<String>)> {
        self.traps
            .iter()
            .filter(|t| !t.gone && !t.inside.is_empty())
            .map(|t| (t.settings.name.clone(), t.inside.clone()))
            .collect()
    }

    /// Returns `(trap_name, collider_mask)` for every live trap whose
    /// `colliderMask` differs from its initial `.kq` value (e.g. modified by
    /// `KQObject::collision portrap2 +4`, `savefile.md` rule 30).
    pub fn kept_trap_masks(&self) -> Vec<(String, u32)> {
        self.traps
            .iter()
            .filter(|t| !t.gone && t.settings.mask != t.initial_mask)
            .map(|t| (t.settings.name.clone(), t.settings.mask))
            .collect()
    }

    /// Applies saved `KQTrap::colliderMask` overrides to live traps, matching
    /// trap names ignoring ASCII case (`savefile.md` rule 30).
    pub fn apply_trap_masks(&mut self, saved: &[(String, u32)]) {
        for (name, mask) in saved {
            if let Some(t) = self.traps.iter_mut().find(|t| !t.gone && t.settings.name.eq_ignore_ascii_case(name)) {
                let old = t.settings.mask;
                t.settings.mask = *mask;
                if old != *mask {
                    let tname = t.settings.name.clone();
                    self.note(format!("restore: trap {tname} colliderMask {old:#x} -> {mask:#x} (savefile.md rule 30)"));
                }
            }
        }
    }

    /// Applies saved/pending `trappedObject` visitor lists to live traps,
    /// matching trap names ignoring ASCII case (`traps.md` rule 8c, Q213),
    /// and immediately runs silent overlap rehydration for stationary restored
    /// in-world items (`traps.md` rules 8b–8c) so picking them up later fires `Off`.
    pub fn apply_pending_trap_visitors(&mut self, saved: &[(String, Vec<String>)]) {
        for (name, visitors) in saved {
            if let Some(t) = self.traps.iter_mut().find(|t| !t.gone && t.settings.name.eq_ignore_ascii_case(name)) {
                t.set_pending(visitors.clone());
            }
        }
        // Stationary WorldInventory items (e.g. rocks on Dead City pressure plates)
        // never move after reload; test them once against traps that have them in
        // `pending_trapped` so they silently rehydrate into `inside` (no On/Cue 301).
        let world_items: Vec<_> = self
            .items
            .objects
            .iter()
            .filter(|o| o.in_world() && !o.hidden)
            .cloned()
            .collect();
        for o in &world_items {
            let Place::World { position, .. } = o.place else { continue };
            let (min, max) = self.items.click_box(o).unwrap_or(([0.0; 3], [0.0; 3]));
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
            for i in 0..self.traps.len() {
                if self.traps[i].gone
                    || !self.traps[i]
                        .pending_trapped
                        .iter()
                        .any(|n| n.eq_ignore_ascii_case(&o.name))
                {
                    continue;
                }
                let c = self.traps[i].check(&v);
                if !c.notes.is_empty() {
                    let trap_name = self.traps[i].settings.name.clone();
                    for note in &c.notes {
                        self.note(format!("restore: trap {trap_name}: {note}"));
                    }
                }
            }
        }
    }

    /// Restores runtime `KQMonster::setHome` overrides from a kept world or saved game.
    pub fn restore_custom_homes(&mut self, homes: &BTreeMap<String, [f32; 3]>) {
        for (k, &pos) in homes {
            self.custom_homes.insert(k.to_ascii_lowercase(), pos);
            if let Some(i) = self.character_index(k) {
                if let Some(ai) = self.anims[i].character.as_deref_mut().and_then(|c| c.ai.as_mut()) {
                    ai.home = pos;
                }
            }
        }
    }

    /// Restores runtime `KQObject::setAccepts` overrides from a kept world or saved game.
    pub fn restore_accepts_overrides(&mut self, overrides: &BTreeMap<String, Accepts>) {
        for (k, acc) in overrides {
            let key = k.to_ascii_lowercase();
            self.accepts.insert(key.clone(), acc.clone());
            self.accepts_overrides.insert(key, acc.clone());
        }
    }

    /// Restores runtime `KQObject::collisionType` overrides on characters and plain static clickables.
    pub fn restore_collision_overrides(&mut self, overrides: &BTreeMap<String, u32>) {
        for (k, &col) in overrides {
            let key = k.to_ascii_lowercase();
            self.collision_overrides.insert(key.clone(), col);
            if let Some(i) = self.live_clickable(&key) {
                self.clickables[i].collision_type = col;
            }
            if let Some(i) = self.character_index(&key) {
                if let Some(c) = self.anims[i].character.as_deref_mut() {
                    c.collision_type = col;
                }
            }
        }
    }

    /// Restores moved positions of pushed non-animated boxes (e.g. Dead City's `girlbx.02`).
    pub fn restore_pushed_places(&mut self, places: &BTreeMap<String, Placement>) {
        for (k, &pl) in places {
            self.pushed_places.insert(k.to_ascii_lowercase(), pl);
        }
    }

    /// Current HP of live non-`KQDragonHead` characters and `self.stats` entries
    /// whose HP differs from their initial loaded value (`kw_hp`).
    pub fn kept_health(&self) -> BTreeMap<String, i64> {
        let mut out = BTreeMap::new();
        for a in &self.anims {
            if a.gone {
                continue;
            }
            let Some(c) = a.character.as_deref() else { continue };
            if c.dragon_head.is_some() {
                continue;
            }
            let Some(f) = c.fight.as_ref() else { continue };
            if f.dying.is_none() && f.stats.0[0] != f.start_health {
                out.insert(a.player.name.to_ascii_lowercase(), f.stats.0[0]);
            }
        }
        for (k, s) in &self.stats {
            if self.deleted.contains(k) {
                continue;
            }
            let start = self.start_health.get(k).copied().unwrap_or(0);
            if s.0[0] != start {
                out.insert(k.clone(), s.0[0]);
            }
        }
        out
    }

    /// Current runtime `makeTranslucent` overrides on live `AnimObject`s and Connor (`kw_trans`).
    pub fn kept_translucency(&self) -> BTreeMap<String, f32> {
        let mut out = BTreeMap::new();
        for a in &self.anims {
            if a.gone {
                continue;
            }
            if let Some(n) = a.translucency {
                out.insert(a.player.name.to_ascii_lowercase(), n);
            }
        }
        if let Some(n) = self.connor_translucency {
            out.insert(crate::talk::CONNOR.to_ascii_lowercase(), n);
        }
        out
    }

    /// Restores saved HP for live non-`KQDragonHead` characters and `self.stats` objects (`kw_hp`).
    pub fn restore_health(&mut self, map: &BTreeMap<String, i64>) {
        for (k, &hp) in map {
            if let Some(i) = self.character_index(k) {
                if let Some(c) = self.anims[i].character.as_deref_mut() {
                    if c.dragon_head.is_none() {
                        if let Some(f) = c.fight.as_mut() {
                            if f.dying.is_none() {
                                f.stats.0[0] = hp;
                            }
                        }
                    }
                }
            } else {
                let key = k.to_ascii_lowercase();
                if !self.deleted.contains(&key) {
                    self.stats.entry(key).or_default().0[0] = hp;
                }
            }
        }
    }

    /// Restores runtime `KQObject::changeBmp` texture swaps (`kw_bmp`).
    pub fn restore_bmp_swaps(&mut self, swaps: &BTreeMap<String, Vec<(String, String)>>) {
        for (k, pairs) in swaps {
            self.bmp_swaps.insert(k.to_ascii_lowercase(), pairs.clone());
        }
    }

    /// Restores runtime `KQObject::dither` overrides (call after loading `.kq` `dithered=` defaults).
    pub fn restore_dither_overrides(&mut self, overrides: &BTreeMap<String, u8>) {
        for (k, &mode) in overrides {
            let key = k.to_ascii_lowercase();
            self.dither_overrides.insert(key.clone(), mode);
            if mode == 0 {
                self.dithered.remove(&key);
            } else {
                self.dithered.insert(key, mode);
            }
        }
    }

    /// Restores runtime `makeTranslucent` overrides on live `AnimObject`s and Connor (`kw_trans`).
    pub fn restore_translucency(&mut self, map: &BTreeMap<String, f32>) {
        for (k, &n) in map {
            if k.eq_ignore_ascii_case(crate::talk::CONNOR) {
                self.connor_translucency = Some(n);
            } else if let Some(i) = self.anims.iter().position(|a| !a.gone && a.player.name.eq_ignore_ascii_case(k)) {
                self.anims[i].translucency = Some(n);
            }
        }
    }

    /// Restores runtime `setUseGravity` / `setMonUseGravity` and `setCanTurn` overrides on characters.
    pub fn restore_character_switches(
        &mut self,
        gravity: &BTreeMap<String, bool>,
        no_turn: &BTreeMap<String, bool>,
    ) {
        for (k, &on) in gravity {
            let key = k.to_ascii_lowercase();
            self.gravity_overrides.insert(key.clone(), on);
            if let Some(i) = self.character_index(&key) {
                if let Some(c) = self.anims[i].character.as_deref_mut() {
                    c.gravity = on;
                    c.mon_use_gravity = on;
                }
            }
        }
        for (k, &nt) in no_turn {
            let key = k.to_ascii_lowercase();
            self.no_turn_overrides.insert(key.clone(), nt);
            if let Some(i) = self.character_index(&key) {
                if let Some(c) = self.anims[i].character.as_deref_mut() {
                    c.no_turn = nt;
                }
            }
        }
    }

    /// Restores characters that have already spoken their `AlarmMsg`…`AlarmEnd`
    /// line (`character-movement.md` rule 23; `savefile.md` `SaidAlarmMessage`).
    pub fn restore_alarm_spoken(&mut self, names: &BTreeSet<String>) {
        for n in names {
            let key = n.to_ascii_lowercase();
            self.alarm_spoken.insert(key.clone());
            if let Some(i) = self.character_index(&key) {
                if let Some(c) = self.anims[i].character.as_deref_mut() {
                    if let Some(ai) = c.ai.as_mut() {
                        ai.alarm_spoken = true;
                        // The tower's alarm speech is the rope greeting. Its
                        // return flight also enables the fight (Cue 201).
                        if let Some(t) = c.tower.as_mut() {
                            t.greeted = true;
                            ai.settings.alarm_radius = t.real_alarm;
                        }
                    }
                }
            }
        }
    }

    /// Lower-case names of non-gone characters whose `must_flee` flag is set
    /// (`fighting.md` rules 22.5, 37).
    pub fn kept_must_flee(&self) -> BTreeSet<String> {
        self.anims
            .iter()
            .filter(|a| {
                !a.gone
                    && a.character
                        .as_deref()
                        .and_then(|c| c.fight.as_ref())
                        .is_some_and(|f| f.must_flee)
            })
            .map(|a| a.player.name.to_ascii_lowercase())
            .collect()
    }

    /// Restores `must_flee` flags on matching characters (`fighting.md` rules 22.5, 37).
    pub fn restore_must_flee(&mut self, names: &BTreeSet<String>) {
        for n in names {
            let key = n.to_ascii_lowercase();
            if let Some(i) = self.character_index(&key) {
                if let Some(f) = self.anims[i].character.as_deref_mut().and_then(|c| c.fight.as_mut()) {
                    f.must_flee = true;
                }
            }
        }
    }

    /// Runtime `KQSwampTile` states that have been revealed or touched (`kw_swamp`).
    pub fn kept_swamp_tiles(&self) -> Vec<(String, bool, Option<f64>)> {
        self.swamp_tiles
            .iter()
            .filter(|(_, t)| t.revealed || t.last_touch.is_some())
            .map(|(k, t)| (k.clone(), t.revealed, t.last_touch))
            .collect()
    }

    /// Current `hazeDistance` if it differs from the world's initial value (`kw_haze`).
    pub fn kept_haze(&self) -> Option<f32> {
        ((self.current_haze_distance - self.start_haze_distance).abs() >= 0.5)
            .then_some(self.current_haze_distance)
    }

    /// Restores runtime `KQSwampTile` revealed/last_touch flags (`kw_swamp`).
    pub fn restore_swamp_tiles(&mut self, tiles: &[(String, bool, Option<f64>)]) {
        for (k, revealed, last_touch) in tiles {
            if let Some(t) = self.swamp_tiles.get_mut(&k.to_ascii_lowercase()) {
                t.revealed = *revealed;
                t.last_touch = *last_touch;
            }
        }
    }

    /// Restores runtime `setHaze` distance and queues `Request::SetHaze` for the viewer (`kw_haze`).
    pub fn restore_haze(&mut self, haze: f32) {
        self.current_haze_distance = haze;
        self.requests.push(Request::SetHaze {
            haze,
            at: "restore".into(),
            quiet: false,
        });
    }

    /// Restores `getEndLoop` and `stateChangeNotify` listener maps (`kw_endloop`, `kw_notify`).
    pub fn restore_listeners(
        &mut self,
        end_loop: &BTreeMap<String, String>,
        notify: &BTreeMap<String, Vec<String>>,
    ) {
        for (k, v) in end_loop {
            self.end_loop_listeners.insert(k.to_ascii_lowercase(), v.clone());
        }
        for (k, v) in notify {
            self.notify.insert(k.to_ascii_lowercase(), v.clone());
        }
    }

    /// Restores `makeActive` and `setGroupsActive3D[Far]` overrides and queues requests
    /// so `ActiveRules` in the viewer reflects them on the next frame (`kw_active`, `kw_gnear`, `kw_gfar`).
    pub fn restore_active_rules(
        &mut self,
        make_active: &BTreeMap<String, bool>,
        groups_near: &BTreeMap<String, u32>,
        groups_far: &BTreeMap<String, u32>,
    ) {
        for (k, &on) in make_active {
            let key = k.to_ascii_lowercase();
            self.make_active_overrides.insert(key.clone(), on);
            self.requests.push(Request::MakeActive {
                name: key,
                on,
                at: "restore".into(),
            });
        }
        for (k, &flags) in groups_near {
            let key = k.to_ascii_lowercase();
            self.groups_near_overrides.insert(key.clone(), flags);
            self.requests.push(Request::SetGroupsActive3D {
                name: key,
                far: false,
                flags,
                at: "restore".into(),
            });
        }
        for (k, &flags) in groups_far {
            let key = k.to_ascii_lowercase();
            self.groups_far_overrides.insert(key.clone(), flags);
            self.requests.push(Request::SetGroupsActive3D {
                name: key,
                far: true,
                flags,
                at: "restore".into(),
            });
        }
    }
}

/// Compile-time exhaustive-field guard for `WorldState` (no `..` allowed).
///
/// Whenever a new field is added to `WorldState`, rustc will fail to compile
/// this function until you classify the field in one of the four groups below
/// (see `AGENTS.md` -> "Survive saving and loading").
///
/// If the field holds runtime-mutable world, object, door, chest, trap,
/// character, or Connor state, persist it in `KeptWorld` / `KeptWorldSnapshot`
/// (both `save_game.rs` and `save_export.rs`) or `Journey` / `SavedWorldSnapshot`
/// and restore it on load.
#[allow(dead_code, unused_variables)]
fn _assert_world_state_save_classification(w: &WorldState) {
    let WorldState {
        // --- 1. Persisted per-world (`KeptWorld` / `KeptWorldSnapshot`) ---
        doors,
        chests,
        objects,
        anims,
        traps,
        clickables,
        items,
        queue,
        updates,
        current_haze_distance,
        make_active_overrides,
        groups_near_overrides,
        groups_far_overrides,
        collision_overrides,
        custom_homes,
        accepts_overrides,
        pushed_places,
        end_loop_listeners,
        deleted,
        prior_gone,
        plain_hidden,
        dither_overrides,
        gravity_overrides,
        no_turn_overrides,
        alarm_spoken,
        came_in,
        prior_kept_states,
        dithered,
        bmp_swaps,
        swamp_tiles,
        stats,
        talk,
        notify,
        alt_lightmaps,
        corpses,
        river_controls,
        dragon_cauterized_count,
        dragon_cauterize_spoken,
        dragon_regrow_spoken,

        // --- 2. Persisted on Connor (`Journey` / `SavedWorldSnapshot`) ---
        first_person,
        first_person_locked,
        was_first_person,
        was_third_person,
        forced_first_person,
        connor_immunities,
        connor_stats,
        potions,
        pickup_experience,
        helps_asked,
        help,
        connor_in_temple4,
        solved_tile3,
        connor_flags,
        rope,
        map,
        map_marks,
        map_view,
        other_maps,
        status_icons,
        hand,
        weapon_ready,
        weapon_mode,
        last_away_ranged,
        connor_projectile,
        connor_shoot_offset,
        combat_level,
        ai_off,
        god_mode,
        kill_tip,
        first_kill_remark,
        connor_tips,
        allow_shadows,
        saved_this_session,

        // --- 3. Static / loaded from world files on every load ---
        hazers,
        start_haze_distance,
        buildings,
        known,
        sources,
        heights,
        accepts,
        start_health,
        dormant,
        loaded_dormant,
        emitter_templates,
        add_prototypes,
        start_states,
        templates,
        con_collision,
        reveal_objects,
        alt_anms,
        monsters,
        dormant_monsters,
        dormant_anims,
        max_monsters,
        allow_shadows_from_world,
        connor_fight,
        world_name,
        projectiles,
        object_launchers,
        object_ouch_sounds,
        conv_infos,
        portal_files,
        portals,

        // --- 4. Ephemeral / per-frame / transient queues & logs ---
        still_movers,
        log,
        trap_log,
        in_trap,
        requests,
        item_log,
        sounds,
        music,
        vars_out,
        deleted_this_event,
        deleted_this_event_places,
        loading,
        held_for_load,
        calls_out,
        connor_jump,
        con_touch_times,
        connor_stats_events,
        gui_orders,
        reveal_calls,
        swamp_tile_hits,
        connor_hands_off,
        connor_translucency,
        connor_hidden_logged,
        connor_on_rope,
        connor_roping,
        rope_first_person_lock,
        rope_log,
        map_item,
        map_log,
        connor_portal,
        item_voices,
        gold_persists,
        scroll_remark_at,
        switched_off,
        connor_can_turn,
        connor_at,
        camera_at,
        camera_angles,
        poison_sound_at,
        rock_aim,
        connor_heading,
        connor_react,
        required_weapon_mode,
        on_fire,
        characters_in_range,
        frozen,
        characters_solid,
        character_colliders,
        character_box_colliders,
        character_log,
        fight_log,
        active_list,
        connor_move_key,
        connor_back_key,
        connor_dying,
        last_surprise_at,
        fight_rng,
        weapon_requests,
        movie_requests,
        weapon_swapped,
        die_calls,
        immune_calls,
        hammer_calls,
        hammers_back,
        flights,
        laid_checks,
        new_inv_item,
        tower_lines,
        object_last_ouch,
        bolts,
        bolts_shot,
        bolt_die_calls,
        dead_bolt_pos,
        rock_moves,
        rock_landings,
        character_trap_moves,
        connor_was,
        conversation,
        connor_leave,
        conversation_log,
        connor_gestures,
        connor_state,
        state_seen,
        script_rng,
        river_dip,
        loop_sounds,
        loop_sound_id,
        weep_drains,
        weep_piece_seq,
    } = w;
}
