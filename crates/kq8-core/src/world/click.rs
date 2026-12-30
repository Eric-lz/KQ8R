//! Ray picking and click handling for world objects, buildings, items, chests, NPCs, and river controls.

use super::*;

impl Active {
    /// The nearest clickable box the ray `origin + t × dir` meets (rule
    /// 10): doors where they stand now, and the other clickable objects.
    /// Only those boxes are tested (stand-in, Q45 b).
    pub fn pick(&self, origin: [f32; 3], dir: [f32; 3]) -> Option<(String, f32)> {
        self.world.box_hits(origin, dir, CLICKABLE).into_iter().map(|(name, t, _)| (name, t)).min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// An attack click's target (M5 5c fix 4, **stand-in**, Q139): the
    /// nearest character that fights (not dying) whose box (`BOUNDS.KQ`,
    /// as it stands) the line meets, whatever its collision type: the
    /// creatures' type 0x42 has no clickable bit (`characters.md` rule 8,
    /// `clicking.md` rule 1), yet `fighting.md` rule 39 says the clicked
    /// character becomes his target. Fix 5: also an object with a script
    /// and a box (the barrels, type 0x141), which a hit can kill
    /// (`doors.md` rules 19-20). Name and distance along the line.
    pub fn pick_attack(&self, origin: [f32; 3], dir: [f32; 3]) -> Option<(String, f32)> {
        let off = |n: &str| self.world.is_switched_off(n);
        let objects = self
            .world
            .clickables
            .iter()
            .filter(|c| c.script.is_some() && !c.gone && !off(&c.name))
            .filter_map(|c| Some((c.name.clone(), ray_box(origin, dir, &c.placement, c.min, c.max)?)));
        let animated = self.world.objects.iter().filter(|o| o.script.is_some() && !o.hidden && !o.gone && !off(o.name())).filter_map(|o| {
            let (min, max) = o.bounds?;
            Some((o.name().to_string(), ray_box(origin, dir, &o.player.placement(), min, max)?))
        });
        self.world
            .anims
            .iter()
            .filter(|a| !a.gone && !self.world.is_switched_off(&a.player.name))
            .filter_map(|a| {
                let c = a.character.as_deref()?;
                let f = c.fight.as_ref()?;
                if f.dying.is_some() {
                    return None;
                }
                let (min, max) = c.bounds?;
                Some((a.player.name.clone(), ray_box(origin, dir, &a.player.placement(), min, max)?))
            })
            .chain(objects)
            .chain(animated)
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// The middle of a clickable object's box in the world (for the
    /// viewer's `--aim` test option).
    pub fn target_point(&self, name: &str) -> Option<[f32; 3]> {
        self.target_box(name).map(|(p, (min, max))| p.to_world(std::array::from_fn(|k| 0.5 * (min[k] + max[k]))))
    }

    /// A clickable object's placement and box.
    fn target_box(&self, name: &str) -> Option<(Placement, ([f32; 3], [f32; 3]))> {
        let w = &self.world;
        if let Some(i) = w.door_index(name) {
            return w.doors[i].bounds.map(|b| (w.doors[i].door.placement(), b));
        }
        // A character's box (M5 5c fix 4: `--aim` at a creature).
        if let Some(j) = w.character_index(name) {
            return w.anims[j].character.as_ref()?.bounds.map(|b| (w.anims[j].player.placement(), b));
        }
        if let Some(i) = w.chest_index(name) {
            return w.chests[i].bounds.map(|b| (w.chests[i].chest.placement(), b));
        }
        if let Some(i) = w.object_index(name) {
            return w.objects[i].bounds.map(|b| (w.objects[i].player.placement(), b));
        }
        if let Some(o) = w.items.get(name) {
            return Some((o.placement()?, w.items.click_box(o)?));
        }
        if let Some(i) = w.river_control_index(name).filter(|&i| !w.river_controls[i].gone) {
            let r = &w.river_controls[i];
            return Some((r.placement, (r.min, r.max)));
        }
        w.live_clickable(name).map(|i| &w.clickables[i]).map(|c| (c.placement, (c.min, c.max)))
    }

    /// Adapted from ksavila/KQ8-REA 03bd0512 for the Modern crosshair: whether a click on `name`
    /// from `feet` would be in reach, by the click's own rules (a
    /// conversation partner's areas, the river's stretch distance, else the box).
    /// `None`: a click there does nothing (no script). Changes nothing.
    pub fn click_reach(&self, name: &str, feet: [f32; 3], attack_dist: f32) -> Option<bool> {
        let w = &self.world;
        // Only safe Swamp tiles have a script. A preview would give away
        // the path. Keep actual clicks (including thrown rocks) unchanged.
        if w.is_switched_off(name) || w.conversation.as_ref().is_some_and(|c| c.entered())
            || w.swamp_tiles.contains_key(&name.to_ascii_lowercase()) {
            return None;
        }
        let known = w.river_control_index(name).is_some() || w.items.index(name).is_some() || w.chest_index(name).is_some() || w.object_index(name).is_some() || w.door_index(name).is_some();
        if !known {
            let clickable = w.live_clickable(name).map(|i| &w.clickables[i])
                .is_some_and(|c| c.script.is_some() || c.class.eq_ignore_ascii_case("RiverControl"));
            let building = self.building_index(name).is_some_and(|i| w.buildings[i].script.is_some());
            if !clickable && !building { return None; }
        }
        Some(self.in_click_reach(name, feet, attack_dist))
    }

    fn in_click_reach(&self, name: &str, feet: [f32; 3], attack_dist: f32) -> bool {
        if let Some(info) = self.world.conv_infos.iter().find(|f| f.partner().eq_ignore_ascii_case(name)) {
            let p = [feet[0], feet[1]];
            return info.special_area(p).is_some() || info.in_area(0, p);
        }
        let reach = self.world.river_control_index(name)
            .map_or(2.0 * attack_dist, |i| self.world.river_controls[i].stretch_dist);
        let target = self.target_box(name).or_else(|| {
            self.building_index(name).map(|i| &self.world.buildings[i]).map(|b| (b.placement, b.bounds))
        });
        target.is_some_and(|(p, (min, max))| distance_to_box(feet, &p, min, max) < reach)
    }

    /// The click line from `origin` (the camera's eye) along `dir` (length
    /// 1), `clicking.md` rules 1-8: the nearest clickable box
    /// ([`Active::pick`]) or clickable building ([`ClickWalls`]), whichever
    /// comes first. The ground and objects without bit 0x20 are not
    /// tested.
    pub fn pick_line(&self, origin: [f32; 3], dir: [f32; 3], walls: &dyn ClickWalls) -> Pick {
        let boxed = self.pick(origin, dir);
        let length = boxed.as_ref().map_or(CLICK_LINE_LENGTH, |(_, t)| *t);
        let to: [f32; 3] = std::array::from_fn(|k| origin[k] + dir[k] * length);
        match (walls.first_hit(origin, to), boxed) {
            (Some((name, t)), behind) if behind.as_ref().is_none_or(|(_, tb)| t < *tb) => Pick::Building { name, t, behind },
            (_, Some((name, t))) => Pick::Seen { name, t },
            _ => Pick::Nothing,
        }
    }

    /// Connor clicks object `name` (rules 11–17). `feet`: his position;
    /// `attack_dist`: his `attackDist` (reach = twice that); `item`: what
    /// he holds.
    pub fn click(&mut self, name: &str, feet: [f32; 3], attack_dist: f32, item: Option<&Item>) -> ClickResult {
        let reach = 2.0 * attack_dist;
        // conversation.md rule 19 (M4 4e-4): in the talk state a world click
        // does nothing, except one on the partner with an item held.
        if let Some(c) = self.world.conversation.as_ref().filter(|c| c.entered()) {
            let partner = c.partner.clone();
            match item {
                Some(it) if name.eq_ignore_ascii_case(&partner) => {
                    let kind = self.world.items.kind(&it.kind).map_or_else(|| it.kind.clone(), |t| t.name.clone());
                    self.world.conversation_note(format!("click {name} with {} ({kind}) during the talk state: InvConv {kind} to its script, Connor leaves (with TalkExit), then the click goes on (rule 19)", it.object));
                    self.call_named(&partner, &["InvConv", &kind]);
                    self.conversation_leave("an item clicked on the partner", true);
                }
                _ => {
                    self.world.conversation_note(format!("click {name}{}: Connor is in his talk state: nothing (rule 19)", item.map_or(String::new(), |it| format!(" with {}", it.object))));
                    return ClickResult::Nothing;
                }
            }
        }
        if self.world.is_switched_off(name) {
            // object-lighting.md rule 41: no collider, nothing to click.
            self.world.note(format!("click {name}: its collider is out (far, off or hidden); nothing"));
            return ClickResult::Nothing;
        }
        let feet_text = format!("({:.0}, {:.0}, {:.0})", feet[0], feet[1], feet[2]);
        if let Some(i) = self.world.items.index(name) {
            return self.click_item(i, feet, reach, item);
        }
        if let Some(i) = self.world.chest_index(name) {
            return self.click_chest(i, feet, reach, item);
        }
        if let Some(i) = self.world.object_index(name) {
            return self.click_object(i, feet, reach, item);
        }
        if let Some(i) = self.world.river_control_index(name) {
            return self.click_river_control(i, feet, item);
        }
        if let Some(i) = self.building_index(name).filter(|_| self.world.door_index(name).is_none()) {
            return self.click_building(i, feet, reach, item);
        }
        let Some(i) = self.world.door_index(name) else {
            let found = self.world.live_clickable(name).or_else(|| self.world.clickables.iter().position(|c| c.name.eq_ignore_ascii_case(name)));
            // conversation.md rule 5: a character with an info object.
            if let Some(i) = found.filter(|&i| {
                self.world.clickables[i].script.is_some()
                    || self.world.swamp_tiles.contains_key(&self.world.clickables[i].name.to_ascii_lowercase())
            }) {
                if let Some(info) = self.world.conv_infos.iter().find(|f| f.partner().eq_ignore_ascii_case(name)).cloned() {
                    return self.click_partner(i, &info, feet, item);
                }
                return self.click_clickable(i, feet, reach, item);
            }
            match found.map(|i| self.world.clickables[i].clone()) {
                Some(c) if c.gone => self.world.note(format!("click {}: deleted; nothing", c.name)),
                Some(c) if c.collision_type & CLICKABLE != 0 => {
                    let d = distance_to_box(feet, &c.placement, c.min, c.max);
                    self.world.note(format!(
                        "click {} (class {}): Connor at {feet_text}, distance to its box {d:.1}, reach {reach:.0}: {}; not a door, nothing done (only doors in this step)",
                        c.name,
                        c.class,
                        if d < reach { "in reach" } else { "out of reach" }
                    ));
                    return ClickResult::NotADoor;
                }
                Some(c) => self.world.note(format!("click {}: not clickable (collision type {:#x}); nothing", c.name, c.collision_type)),
                None => self.world.note(format!("click {name}: no clickable object by that name; nothing")),
            }
            return ClickResult::Nothing;
        };
        let d = self.world.doors[i].clone();
        if d.collision_type & CLICKABLE == 0 || d.gone {
            self.world.note(format!("click {}: not clickable now (collision type {:#x}); nothing", d.door.name, d.collision_type));
            return ClickResult::Nothing;
        }
        let Some((min, max)) = d.bounds else {
            self.world.note(format!("click {}: no box in BOUNDS.KQ; can't be clicked", d.door.name));
            return ClickResult::Nothing;
        };
        let distance = distance_to_box(feet, &d.door.placement(), min, max);
        let in_reach = distance < reach;
        let state = d.door.state.name();
        let head = format!(
            "click {}: Connor at {feet_text}, distance to its box {distance:.1}, reach {reach:.0} (2 x attackDist): {}; state {state}",
            d.door.name,
            if in_reach { "IN REACH" } else { "OUT OF REACH" }
        );
        let rules = ClickRules { name: &d.door.name, too_far_away_action: d.too_far_away_action };
        let args = match self.script_args(&head, in_reach, item, &rules) {
            Ok(a) => a,
            Err(r) => return r,
        };
        self.world.note(format!("{head}; script arguments: {} {}", d.door.name, args.join(" ")));
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let called = self.call_door(i, &refs);
        self.click_turn(&d.door.name, &args, called, d.door.placement().position, d.do_not_point_at);
        let mut full = vec![d.door.name.clone()];
        full.extend(args);
        ClickResult::Script(full)
    }

    /// The turn after a click (`clicking.md` rules 25–33, M4 4a-8): after
    /// a `ConnorAction` call (`args` = `ConnorAction`, `$3`, `$4`; `called`:
    /// a script ran) Connor is asked to turn to `position`, the object's
    /// placement point, unless it has `doNotPointAt` (rule 29). His state
    /// is looked at when the request is applied, after the script's own
    /// requests (rules 27–28). Logs the call kind and the outcome.
    fn click_turn(&mut self, name: &str, args: &[String], called: bool, position: [f32; 3], do_not_point_at: bool) {
        let call = match args.get(1).map(String::as_str) {
            Some(k @ ("do" | "TooFar" | "Special")) => k.to_string(),
            Some(object) => format!("item {object} ({})", args.get(2).map_or("?", |s| s.as_str())),
            None => "none".into(),
        };
        let outcome = if !called {
            "no script, no call: no turn (rule 26)".to_string()
        } else if do_not_point_at {
            "doNotPointAt: no turn (rule 29)".to_string()
        } else {
            let at = format!("click {name} ({call})");
            self.world.requests.push(Request::ClickTurn { name: name.to_string(), target: [position[0], position[1]], at });
            format!(
                "turn to {name} at ({:.0}, {:.0}) asked for; Connor's state is looked at after the script's requests (rules 27-28)",
                position[0], position[1]
            )
        };
        self.world.note(format!("click {name}: call {call}: {outcome}"));
    }

    /// The script arguments of a click (`doors.md` rules 12-14), or what
    /// happened instead (logged).
    fn script_args(&mut self, head: &str, in_reach: bool, item: Option<&Item>, rules: &ClickRules) -> Result<Vec<String>, ClickResult> {
        match (in_reach, item) {
            (true, None) => Ok(vec!["ConnorAction".into(), "do".into(), "do".into()]),
            (true, Some(it)) => {
                let accepts = self.world.accepts_of(rules.name);
                if !accepts.takes(&it.kind, &self.world.items.types) {
                    let remark = self.world.connor_remark(WONT_WORK, "This will not work");
                    self.world.note(format!(
                        "{head}; holds {} ({}): not accepted (accepts {}): {remark}; script not run; no call: no turn (clicking.md rule 26)",
                        it.object,
                        it.kind,
                        describe_accepts(&accepts)
                    ));
                    return Err(ClickResult::Refused);
                }
                // Rule 18: $4 is the item's type name as the type list
                // spells it.
                let kind = self.world.items.kind(&it.kind).map_or_else(|| it.kind.clone(), |t| t.name.clone());
                Ok(vec!["ConnorAction".into(), it.object.clone(), kind])
            }
            (false, _) if rules.too_far_away_action == 0 => {
                let remark = self.world.connor_remark(TOO_FAR, "too far");
                self.world.note(format!("{head}; tooFarAwayAction 0: {remark}; nothing sent; no call: no turn (clicking.md rule 26)"));
                Err(ClickResult::TooFar)
            }
            (false, _) => Ok(vec!["ConnorAction".into(), "TooFar".into(), "TooFar".into()]),
        }
    }

    /// Click on Dead City's `RiverControl` (`objects.md` "River controls", U-10).
    fn click_river_control(&mut self, i: usize, feet: [f32; 3], item: Option<&Item>) -> ClickResult {
        let r = self.world.river_controls[i].clone();
        if r.gone {
            self.world.note(format!("click RiverControl {}: deleted; nothing", r.name));
            return ClickResult::Nothing;
        }
        if self.world.river_dip.is_some() {
            self.world.note(format!("click RiverControl {}: dip already in progress; ignored", r.name));
            return ClickResult::Swallowed;
        }
        let Some(it) = item else {
            let remark = self.world.connor_remark(RIVER_EMPTY, "River of Death");
            self.world.note(format!("click RiverControl {} (no item): {remark} (objects.md rule 2)", r.name));
            return ClickResult::Swallowed;
        };
        let kind = self.world.items.kind(&it.kind).map_or_else(|| it.kind.clone(), |t| t.name.clone());
        let is_shield = kind.eq_ignore_ascii_case("INVITEM_BrokenShield") || kind.eq_ignore_ascii_case("BrokenShield");
        let is_lock = kind.eq_ignore_ascii_case("INVITEM_IronLock") || kind.eq_ignore_ascii_case("IronLock");
        let accepts_ok = r.accepts_inventory.is_none() || self.world.accepts_of(&r.name).takes(&it.kind, &self.world.items.types);
        if (!is_shield && !is_lock) || !accepts_ok {
            self.world.note(format!("click RiverControl {} with {} ({kind}): not accepted; nothing (objects.md rule 2)", r.name, it.object));
            return ClickResult::Refused;
        }
        let d = distance_to_box(feet, &r.placement, r.min, r.max);
        if d >= r.stretch_dist {
            let remark = self.world.connor_remark(NOT_CLOSE_ENOUGH, "I am not close enough");
            self.world.note(format!("click RiverControl {} with {} ({kind}): distance {d:.1} >= {:.0}: {remark} (objects.md rules 2, 6g)", r.name, it.object, r.stretch_dist));
            return ClickResult::TooFar;
        }
        let remark = self.world.connor_remark(RIVER_PART1, "RiverControl dip part 1");
        let was_fp = self.world.force_third_person_push(&format!("RiverControl {}", r.name));
        self.world.river_dip = Some(RiverDip { river: i, item_object: it.object.clone(), is_lock, stage: RiverStage::WaitingPart1, was_fp });
        self.world.note(format!("click RiverControl {} with {} ({kind}): distance {d:.1} < {:.0}: {remark} (objects.md rules 2-3)", r.name, it.object, r.stretch_dist));
        ClickResult::RiverDip
    }

    pub(super) fn river_dip_after_part1(&mut self, f: &Finished, now: f64) {
        let Some(dip) = self.world.river_dip.as_mut() else { return };
        if f.issuer != CONNOR || f.tuple != RIVER_PART1 || dip.stage != RiverStage::WaitingPart1 {
            return;
        }
        let r = &self.world.river_controls[dip.river];
        let p = self.world.connor_at.unwrap_or([0.0; 3]);
        // objects.md rule 6(a): 1,300 along world Y toward the box's locY (- when locY <= cy).
        let dy = if r.placement.position[1] <= p[1] { -RIVER_REACH } else { RIVER_REACH };
        let face = [p[0], p[1] + dy];
        // objects.md rule 6(b): cut directly without stopping follow.
        let cam = [p[0] + 200.0, p[1] + 3700.0, p[2] + 1400.0];
        let at = format!("RiverControl {} part 1 ended", r.name);
        self.world.requests.push(Request::ConnorAuto { auto: crate::connor_auto::AutoMove::new(crate::connor_auto::AutoKind::Point, face, None), at: at.clone() });
        self.world.requests.push(Request::HandsOff { on: true, at: at.clone() });
        self.world.requests.push(Request::Move { who: "KQCamera".into(), flags: 0, position: cam, turn: [-0.2, 0.0, 3.0], at: at.clone() });
        dip.stage = RiverStage::WaitingSpecial { special_at: now + 0.5, part2_at: now + 3.5 };
        self.world.note(format!(
            "{at}: Connor turns toward ({:.0}, {:.0}, {:.0}) (box locY {:.0}), handsOff 1, camera cut to ({:.0}, {:.0}, {:.0}) tilt -0.200 heading 3.000; Special at t={:.3}, part 2 at t={:.3} (objects.md rules 3, 6a-c)",
            face[0], face[1], p[2], r.placement.position[1], cam[0], cam[1], cam[2], now + 0.5, now + 3.5
        ));
    }

    pub(super) fn river_dip_step(&mut self, now: f64) {
        if let Some(RiverStage::WaitingSpecial { special_at, part2_at }) = self.world.river_dip.as_ref().map(|d| d.stage.clone()) {
            if now + 1e-9 >= special_at {
                let (river_idx, is_lock) = {
                    let dip = self.world.river_dip.as_mut().unwrap();
                    dip.stage = RiverStage::WaitingPart2 { part2_at };
                    (dip.river, dip.is_lock)
                };
                let mv = if is_lock { "dipLock" } else { "dipShield" };
                let river = self.world.river_controls[river_idx].name.clone();
                let at = format!("RiverControl {river} +0.5s");
                let items = format!("AnimList=river.anm,away,AnimListOn,{mv},AnimListOff,out");
                self.world.note(format!("{at}: setState Connor Special {items} (objects.md rules 3, 6c-d)"));
                self.world.requests.push(Request::ConnorSpecial { items, hold: false, at });
            }
        }
        if let Some(RiverStage::WaitingPart2 { part2_at }) = self.world.river_dip.as_ref().map(|d| d.stage.clone()) {
            if now + 1e-9 >= part2_at {
                self.finish_river_part2(now);
            }
        }
    }

    pub(super) fn finish_river_part2(&mut self, _now: f64) {
        let Some(dip) = self.world.river_dip.as_mut() else { return };
        let river_idx = dip.river;
        let is_lock = dip.is_lock;
        let item_object = dip.item_object.clone();
        dip.stage = RiverStage::WaitingOut;
        let river_name = self.world.river_controls[river_idx].name.clone();
        let at = format!("RiverControl {river_name} +3.5s");
        let remark = self.world.connor_remark(RIVER_PART2, "RiverControl dip part 2");
        let old_kind = if is_lock { "INVITEM_IronLock" } else { "INVITEM_BrokenShield" };
        let new_kind = if is_lock { "INVITEM_RustedLock" } else { "INVITEM_RustedBrokenShield" };
        if !self.world.delete_one(&item_object, &at) {
            if let Some(found) = self.world.items.find(CONNOR, old_kind).map(|o| o.name.clone()) {
                self.world.delete_one(&found, &at);
            }
        }
        match self.world.items.make(new_kind, 1, Place::Carried(CONNOR.to_string())).map(|o| o.name.clone()) {
            Ok(new_name) => {
                self.world.known.insert(new_name.to_ascii_lowercase());
                let desc = self.world.items.describe(&new_name);
                self.world.item_note(format!("{at}: {item_object} swapped to {desc} (objects.md rule 3)"));
                crate::connor_inventory::receive(&mut self.world, &new_name, None, &at);
                self.world.note(format!("{at}: {remark}; swapped to {new_name}"));
            }
            Err(e) => self.world.note(format!("{at}: {remark}; failed to create {new_kind}: {e}")),
        }
        let first = !self.world.river_controls[river_idx].rusted_one;
        if first {
            self.world.river_controls[river_idx].rusted_one = true;
            let exp_line = crate::connor_inventory::connor_add(&mut self.world, crate::stats::Stats([0, 0, 0, 0, RIVER_EXP]), &format!("{at}: rustedOne"));
            self.world.item_note(exp_line.clone());
            self.world.note(exp_line);
        } else {
            self.world.note(format!("{at}: rustedOne already set on {river_name}; 0 extra experience (objects.md rule 6f)"));
        }
    }

    /// Connor clicks building `i` (`clicking.md` rules 9-12): the calls a
    /// door gets; with no script they are dropped (no remark, no turn).
    fn click_building(&mut self, i: usize, feet: [f32; 3], reach: f32, item: Option<&Item>) -> ClickResult {
        let b = self.world.buildings[i].clone();
        if b.collision_type & CLICKABLE == 0 {
            self.world.note(format!("click building {}: not clickable (type {:#x}); nothing", b.name, b.collision_type));
            return ClickResult::Nothing;
        }
        // Rule 9 (Q75): to the .dig box in the building's own axes.
        let distance = distance_to_box(feet, &b.placement, b.bounds.0, b.bounds.1);
        let in_reach = distance < reach;
        let head = format!(
            "click building {}: Connor at ({:.0}, {:.0}, {:.0}), distance to its .dig box (its own axes) {distance:.1}, reach {reach:.0}: {}",
            b.name,
            feet[0],
            feet[1],
            feet[2],
            if in_reach { "IN REACH" } else { "OUT OF REACH" }
        );
        let rules = ClickRules { name: &b.name, too_far_away_action: b.too_far_away_action };
        let args = match self.script_args(&head, in_reach, item, &rules) {
            Ok(a) => a,
            Err(r) => return r,
        };
        let Some(script) = b.script.clone() else {
            self.world.note(format!("{head}; {} {}: swallowed, no script: nothing happens, no call: no turn (rules 10, 26)", b.name, args.join(" ")));
            return ClickResult::Swallowed;
        };
        let mut all = vec![b.name.clone()];
        all.extend(args);
        self.world.note(format!("{head}; script {script} {}", all.join(" ")));
        self.scripts.call(&script, &all, &mut self.world);
        self.click_turn(&b.name, &all[1..], true, b.placement.position, b.do_not_point_at);
        ClickResult::Script(all)
    }

    /// Connor clicks scripted object `i` (3e-5): as a door (`doors.md`
    /// rules 11-16, `chests.md` rule 11).
    fn click_object(&mut self, i: usize, feet: [f32; 3], reach: f32, item: Option<&Item>) -> ClickResult {
        let o = self.world.objects[i].clone();
        let name = o.name().to_string();
        if o.collision_type & CLICKABLE == 0 || o.hidden {
            self.world.note(format!("click {name}: not clickable now (type {:#x}, hidden {}); nothing", o.collision_type, o.hidden));
            return ClickResult::Nothing;
        }
        let Some((min, max)) = o.bounds else {
            self.world.note(format!("click {name}: no box in BOUNDS.KQ; can't be clicked"));
            return ClickResult::Nothing;
        };
        let distance = distance_to_box(feet, &o.player.placement(), min, max);
        let in_reach = distance < reach;
        let head = format!(
            "click {name} (scripted object): Connor at ({:.0}, {:.0}, {:.0}), distance to its box {distance:.1}, reach {reach:.0}: {}; movement {}",
            feet[0],
            feet[1],
            feet[2],
            if in_reach { "IN REACH" } else { "OUT OF REACH" },
            o.player.movement_name()
        );
        let rules = ClickRules { name: &name, too_far_away_action: o.too_far_away_action };
        let args = match self.script_args(&head, in_reach, item, &rules) {
            Ok(a) => a,
            Err(r) => return r,
        };
        self.world.note(format!("{head}; script arguments: {name} {}", args.join(" ")));
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let called = self.call_object(i, &refs);
        self.click_turn(&name, &args, called, o.player.placement().position, o.do_not_point_at);
        let mut full = vec![name];
        full.extend(args);
        ClickResult::Script(full)
    }

    /// Connor clicks clickable object `i`, which has a script (3f): as a
    /// door (Q64 a stand-in).
    fn click_clickable(&mut self, i: usize, feet: [f32; 3], reach: f32, item: Option<&Item>) -> ClickResult {
        let c = self.world.clickables[i].clone();
        if c.gone || c.collision_type & CLICKABLE == 0 {
            self.world.note(format!("click {}: deleted or not clickable now (type {:#x}); nothing", c.name, c.collision_type));
            return ClickResult::Nothing;
        }
        let distance = distance_to_box(feet, &c.placement, c.min, c.max);
        let in_reach = distance < reach;
        let head = format!(
            "click {} (class {}, scripted): Connor at ({:.0}, {:.0}, {:.0}), distance to its box {distance:.1}, reach {reach:.0}: {}",
            c.name,
            c.class,
            feet[0],
            feet[1],
            feet[2],
            if in_reach { "IN REACH" } else { "OUT OF REACH" }
        );
        let rules = ClickRules { name: &c.name, too_far_away_action: c.too_far_away_action };
        let args = match self.script_args(&head, in_reach, item, &rules) {
            Ok(a) => a,
            Err(r) => return r,
        };
        self.world.note(format!("{head}; script arguments: {} {}", c.name, args.join(" ")));
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        self.call_clickable(i, &refs);
        self.click_turn(&c.name, &args, true, c.placement.position, c.do_not_point_at);
        let mut full = vec![c.name];
        full.extend(args);
        ClickResult::Script(full)
    }

    /// Connor clicks conversation partner `i` (`conversation.md` rule 5,
    /// M4 4e-4): no reach test; where he stands decides. In a special area
    /// (`box2`…): `ConnorAction Special Special`; else in the start area
    /// (`box0`): in reach whatever the distance (`do do`, or the held item
    /// as usual); else `TooFar TooFar` (`tooFarAwayAction` not looked at).
    /// The turn afterwards as for any click.
    fn click_partner(&mut self, i: usize, info: &kq8_data::conv_info::ConvInfo, feet: [f32; 3], item: Option<&Item>) -> ClickResult {
        let c = self.world.clickables[i].clone();
        if c.gone || c.collision_type & CLICKABLE == 0 {
            self.world.note(format!("click {}: deleted or not clickable now (type {:#x}); nothing", c.name, c.collision_type));
            return ClickResult::Nothing;
        }
        let p = [feet[0], feet[1]];
        let special = info.special_area(p);
        let start = info.in_area(0, p);
        let head = format!(
            "click {} (conversation partner, {}): Connor at ({:.0}, {:.0}, {:.0}): {}",
            c.name,
            info.name,
            feet[0],
            feet[1],
            feet[2],
            match (special, start) {
                (Some(k), _) => format!("in special area box{k}: Special (rule 5.1)"),
                (None, true) => "in the start area box0: in reach whatever the distance (rule 5.2)".to_string(),
                (None, false) => "in no area: TooFar (rule 5.3; tooFarAwayAction not looked at)".to_string(),
            }
        );
        let args = match (special, start) {
            (Some(_), _) => vec!["ConnorAction".to_string(), "Special".into(), "Special".into()],
            (None, true) => {
                let rules = ClickRules { name: &c.name, too_far_away_action: c.too_far_away_action };
                match self.script_args(&head, true, item, &rules) {
                    Ok(a) => a,
                    Err(r) => return r,
                }
            }
            (None, false) => vec!["ConnorAction".to_string(), "TooFar".into(), "TooFar".into()],
        };
        self.world.note(format!("{head}; script arguments: {} {}", c.name, args.join(" ")));
        self.world.conversation_note(format!("{head}: {} {}", c.name, args.join(" ")));
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        self.call_clickable(i, &refs);
        self.click_turn(&c.name, &args, true, c.placement.position, c.do_not_point_at);
        let mut full = vec![c.name];
        full.extend(args);
        ClickResult::Script(full)
    }

    /// Runs clickable `i`'s script with `args` (`$1` is its name).
    pub(super) fn call_clickable(&mut self, i: usize, args: &[&str]) {
        let c = &self.world.clickables[i];
        let (name, script) = (c.name.clone(), c.script.clone());
        let mut all = vec![name.clone()];
        all.extend(args.iter().map(|a| a.to_string()));
        match script {
            Some(script) => {
                self.world.note(format!("script {script} {}", all.join(" ")));
                self.scripts.call(&script, &all, &mut self.world);
            }
            None => self.world.note(format!("{name} has no script; {} not called", all.join(" "))),
        }
    }

    /// Connor clicks item object `i` (items.md rules 6-8).
    fn click_item(&mut self, i: usize, feet: [f32; 3], reach: f32, item: Option<&Item>) -> ClickResult {
        let o = self.world.items.objects[i].clone();
        let (Some(placement), false) = (o.placement(), o.hidden) else {
            self.world.item_note(format!("click {}: not lying in the world (or hidden); nothing", o.name));
            return ClickResult::Nothing;
        };
        let Some((min, max)) = self.world.items.click_box(&o) else {
            self.world.item_note(format!("click {}: its type's shape has no box in BOUNDS.KQ; can't be clicked", o.name));
            return ClickResult::Nothing;
        };
        let distance = distance_to_box(feet, &placement, min, max);
        let head = format!(
            "click {} ({} x{}): Connor at ({:.0}, {:.0}, {:.0}), distance to its box {distance:.1}, reach {reach:.0}",
            o.name, o.kind, o.quantity, feet[0], feet[1], feet[2]
        );
        if distance >= reach {
            let remark = self.world.connor_remark(TOO_FAR, "too far");
            self.world.item_note(format!("{head}: OUT OF REACH: {remark}; nothing; no call: no turn (clicking.md rule 26)"));
            return ClickResult::TooFar;
        }
        if let Some(it) = item {
            let remark = self.world.connor_remark(WONT_WORK, "This will not work");
            self.world.item_note(format!("{head}: holds {} ({}): items accept nothing: {remark}; no call: no turn (clicking.md rule 26)", it.object, it.kind));
            return ClickResult::Refused;
        }
        let before = self.world.items.count("Connor", &o.kind);
        crate::connor_inventory::receive(&mut self.world, &o.name, Some(placement.position), "picked up");
        self.flush_calls();
        let after = self.world.items.count("Connor", &o.kind);
        let sound = self.world.pickup_sound(&o.kind);
        self.world.item_note(format!("{head}: IN REACH: picked up; Connor's {} {before} -> {after}; {sound}; gone from the world", o.kind));
        // Rule 7: then its script, as a normal click.
        let called = o.script.clone().map(|script| {
            let args: Vec<String> = [o.name.as_str(), "ConnorAction", "do", "do"].map(String::from).to_vec();
            self.world.item_note(format!("script {script} {}", args.join(" ")));
            self.scripts.call(&script, &args, &mut self.world);
        });
        let do_args = ["ConnorAction".to_string(), "do".into(), "do".into()];
        self.click_turn(&o.name, &do_args, called.is_some(), placement.position, o.do_not_point_at);
        ClickResult::PickedUp(o.name)
    }

    /// Connor clicks chest `i` (chests.md rules 4-10).
    fn click_chest(&mut self, i: usize, feet: [f32; 3], reach: f32, item: Option<&Item>) -> ClickResult {
        let c = self.world.chests[i].clone();
        let name = c.chest.name.clone();
        if c.collision_type & CLICKABLE == 0 || c.hidden || c.gone {
            self.world.note(format!("click {name}: not clickable now (type {:#x}, hidden {}, deleted {}); nothing", c.collision_type, c.hidden, c.gone));
            return ClickResult::Nothing;
        }
        let Some((min, max)) = c.bounds else {
            self.world.note(format!("click {name}: no box in BOUNDS.KQ; can't be clicked"));
            return ClickResult::Nothing;
        };
        let distance = distance_to_box(feet, &c.chest.placement(), min, max);
        let before = c.chest.state;
        let head = format!(
            "click {name} (chest): Connor at ({:.0}, {:.0}, {:.0}), distance to its box {distance:.1}, reach {reach:.0}",
            feet[0], feet[1], feet[2]
        );
        if distance >= reach {
            let remark = self.world.connor_remark(TOO_FAR, "too far");
            self.world.note(format!("{head}: OUT OF REACH: {remark}; nothing"));
            return ClickResult::TooFar;
        }
        if let Some(it) = item {
            // Rule 5: chests accept no item.
            let remark = self.world.connor_remark(WONT_WORK, "This will not work");
            self.world.note(format!("{head}: holds {} ({}): chests accept nothing: {remark}", it.object, it.kind));
            return ClickResult::Refused;
        }
        let at = format!("chest {name}");
        self.world.note(format!("click {name}: chest: no ConnorAction call: no click turn (clicking.md rule 33)"));
        match before {
            ChestState::Closed => {
                // Rule 7: open plays; the item appears at invLoc / invDir.
                let s = c.chest.settings.clone();
                let opened = self.world.chests[i].chest.play("open");
                let made = s.item.as_ref().map(|kind| self.world.make_world_item(kind, s.quantity, s.item_position, s.item_angles, &at));
                let (after, what) = match made {
                    Some(Ok(item_name)) => {
                        let line = format!("{at}: made {}", self.world.items.describe(&item_name));
                        self.world.item_note(line);
                        self.world.chests[i].chest.remembered = Some(item_name.clone());
                        (ChestState::Open, format!("item {item_name} put out, remembered"))
                    }
                    Some(Err(e)) => (ChestState::Empty, format!("ERROR item {:?}: {e}; counts as holding nothing (our choice)", s.item)),
                    None => (ChestState::Empty, "holds nothing".to_string()),
                };
                self.world.chests[i].chest.state = after;
                let play = match opened {
                    Ok(()) => "plays 'open'".to_string(),
                    Err(e) => e,
                };
                self.world.note(format!("{head}: IN REACH: 1st click (closed): {play}; {what}; state closed -> {}", after.name()));
            }
            ChestState::Open => {
                // Rule 8: the remembered item goes to Connor, then Take.
                let remembered = self.world.chests[i].chest.remembered.take();
                let what = match remembered.as_deref().and_then(|n| self.world.items.index(n)) {
                    Some(k) => {
                        let o = self.world.items.objects[k].clone();
                        if o.carried_by("Connor") {
                            // The note's stand-in ("Edge cases").
                            format!("item {} already in Connor's inventory: only the state changes", o.name)
                        } else if o.place == Place::Gone {
                            format!("item {} no longer exists", o.name)
                        } else {
                            let count = self.world.items.count("Connor", &o.kind);
                            let lay = o.placement().map(|p| p.position);
                            crate::connor_inventory::receive(&mut self.world, &o.name, lay, "from a chest");
                            let sound = self.world.pickup_sound(&o.kind);
                            let line = format!(
                                "{at}: 2nd click: {} moved into Connor's inventory ({} {count} -> {}); {sound}",
                                o.name,
                                o.kind,
                                self.world.items.count("Connor", &o.kind),
                            );
                            self.world.item_note(line);
                            format!("item {} moved into Connor's inventory", o.name)
                        }
                    }
                    None => format!("remembered item {remembered:?} no longer exists"),
                };
                let take = match c.chest.settings.take.filter(|r| r.said()) {
                    Some(r) => format!("; Take remark {}", self.world.chest_remark(&c, r)),
                    None => "; no Take remark".into(),
                };
                self.world.chests[i].chest.state = ChestState::Empty;
                self.world.note(format!("{head}: IN REACH: 2nd click (open): {what}{take}; state open -> empty"));
            }
            ChestState::Empty => {
                let empty = match c.chest.settings.empty.filter(|r| r.said()) {
                    Some(r) => format!("Empty remark {}", self.world.chest_remark(&c, r)),
                    None => "no Empty remark: nothing".into(),
                };
                self.world.note(format!("{head}: IN REACH: click (empty): {empty}"));
            }
        }
        self.flush_calls();
        ClickResult::Chest { before, after: self.world.chests[i].chest.state }
    }

}
