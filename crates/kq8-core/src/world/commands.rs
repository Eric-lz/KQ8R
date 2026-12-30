//! Script runner entry points, [`ScriptHost`] implementation, and `.cs` command handlers.

use super::*;

impl WorldState {
    /// The six `KQConner::setRope*` commands (M6 6a-1, rules 2–6).
    fn rope_command(&mut self, words: &[String], at: &str) -> Option<String> {
        let carries = self.connor_rope().is_some();
        let now = self.now();
        let d = self.rope.command(words, carries, now)?;
        let mut line = format!("{at}: {}", d.line);
        if d.put_back {
            // Rule 6: a held rope goes back.
            let held = self.hand.as_ref().filter(|h| self.items.get(h).and_then(|o| self.items.kind(&o.kind)).is_some_and(|t| t.category == crate::rope::ROPE_CATEGORY)).cloned();
            if let Some(h) = held {
                self.hand = None;
                line += &format!("; {h} was in hand: put back, the play pointer again (rule 6)");
                self.item_note(format!("{h}: put back by setRope None (ropeandhook.md rule 6)"));
            }
        }
        self.rope_note(line);
        self.rope_icon_step();
        Some(d.result.to_string())
    }

    /// `KQSound::play <file>` (`sound.md` rule 40): a plain one-shot in
    /// group 0 (group 1 only while the game is paused; there is no pause
    /// yet).
    fn play_sound(&mut self, words: &[String], at: &str) -> String {
        match words.get(1) {
            Some(name) => {
                self.sounds.push(Start::plain_one_shot(name, format!("KQSound::play, {at}")));
                self.note(format!("{at}: KQSound::play {name}: plain sound started"));
                "0".into()
            }
            None => {
                self.note(format!("{at}: KQSound::play without a file name; nothing"));
                "1".into()
            }
        }
    }

    fn connor_carries_any(&self, categories: &[&str]) -> bool {
        self.items
            .objects
            .iter()
            .filter(|o| o.carried_by(crate::talk::CONNOR))
            .filter_map(|o| self.items.kind(&o.kind))
            .any(|t| categories.iter().any(|c| t.category.eq_ignore_ascii_case(c)))
    }

    fn clear_dropped_connor_item(&mut self, k: usize, stack: &str, canonical_kind: &str) -> String {
        let mut note = String::new();
        if self.items.objects[k].third != -1 {
            note.push_str(&crate::connor_inventory::unapply(self, stack, "KQMonster::dropItem"));
        }
        if self.hand.as_deref().is_some_and(|h| h.eq_ignore_ascii_case(stack)) {
            self.hand = None;
        }
        if self.weapon_ready.as_deref().is_some_and(|r| r.eq_ignore_ascii_case(canonical_kind)) {
            self.set_weapon(crate::weapons::WeaponMode::None, None);
        }
        note
    }

    /// `KQMonster::dropItem <who> <type> x y z [rx ry rz]` (`items.md` rule
    /// 11, `inventory.md` rules 17 & 23, `ranged-weapons.md` 8f): takes one
    /// `<type>` out of `<who>`'s inventory and places it in the world there
    /// (using `rx ry rz` when given, `0 0 0` otherwise, and `z −1 / −2` as
    /// floor / surface), setting `NewInvItem` to the dropped object's name.
    /// Stacking items or stacks of more than 1 drop a new item object; a
    /// single non-stacking item (`WarHammer`, armour, etc.) is un-applied
    /// first and moved as the same object (`items.md` rule 9), restoring
    /// Connor's placeholder (`INVITEM_Fists`, `INVITEM_NoRanged`,
    /// `INVITEM_NoArmor`) when that slot becomes empty (stand-in matching
    /// rule 23).
    fn drop_item_command(&mut self, words: &[String], at: &str) -> String {
        let [_, who, kind, x, y, z, rest @ ..] = words else {
            self.note(format!("{at}: usage: KQMonster::dropItem <who> <type> x y z [rx ry rz]: '{}'", words.join(" ")));
            return "1".into();
        };
        let resolved = self.items.kind(kind).map(|t| (t.name.clone(), t.category.clone()));
        let canonical_kind = resolved.as_ref().map_or_else(|| kind.to_string(), |(n, _)| n.clone());
        let category = resolved.map(|(_, c)| c);
        let held = self.items.objects.iter().position(|o| o.carried_by(who) && o.kind.eq_ignore_ascii_case(&canonical_kind) && o.quantity > 0);
        let Some(k) = held else {
            self.note(format!("{at}: KQMonster::dropItem: {who} is not carrying {kind}; nothing (ranged-weapons.md 8f)"));
            return "1".into();
        };
        let position = [number_value(x) as f32, number_value(y) as f32, number_value(z) as f32];
        let angles = match rest {
            [rx, ry, rz, ..] => [number_value(rx) as f32, number_value(ry) as f32, number_value(rz) as f32],
            _ => [0.0; 3],
        };
        let before = self.items.objects[k].quantity;
        let stack = self.items.objects[k].name.clone();
        let stacking = category.as_deref().is_some_and(crate::connor_inventory::stacks);
        let is_connor = who.eq_ignore_ascii_case(crate::talk::CONNOR);
        if !stacking && before == 1 {
            let mut extra = if is_connor { self.clear_dropped_connor_item(k, &stack, &canonical_kind) } else { String::new() };
            let pos = self.resolve_world_position(position, at);
            self.items.objects[k].place = Place::World { position: pos, angles };
            self.item_placed_in_traps(&stack, "KQMonster::dropItem");
            if is_connor {
                if category.as_deref() == Some("LongWeapon") && self.ranged_weapon().is_none() {
                    let line = self.take_ranged_item(crate::weapons::NO_RANGED);
                    extra.push_str(&format!("; {line}"));
                }
                let placeholder = match category.as_deref() {
                    Some("ShortWeapon") if !self.connor_carries_any(&["ShortWeapon"]) => Some("INVITEM_Fists"),
                    Some("LongWeapon") if !self.connor_carries_any(&["LongWeapon"]) => Some("INVITEM_NoRanged"),
                    Some("Armor") if !self.connor_carries_any(&["Armor", "FullArmor", "GodArmor"]) => Some("INVITEM_NoArmor"),
                    _ => None,
                };
                if let Some(ph) = placeholder {
                    if let Ok(made) = self.items.make(ph, 1, Place::Carried(crate::talk::CONNOR.into())) {
                        let ph_name = made.name.clone();
                        self.known.insert(ph_name.to_ascii_lowercase());
                        extra.push_str(&format!("; placeholder {ph_name} ({ph}) restored (inventory.md rule 23, stand-in)"));
                    }
                }
            }
            self.vars_out.push(("NewInvItem".into(), stack.clone()));
            self.connor_stats_events += 1;
            self.note(format!(
                "{at}: KQMonster::dropItem: {who} moves {stack} ({canonical_kind}) to ({:.0}, {:.0}, {:.0}) turned ({}, {}, {}); NewInvItem = {stack}{extra} (items.md rules 9, 11)",
                pos[0], pos[1], pos[2], angles[0], angles[1], angles[2]
            ));
            return "0".into();
        }
        if before == 1 && is_connor {
            let _ = self.clear_dropped_connor_item(k, &stack, &canonical_kind);
        }
        self.items.objects[k].quantity -= 1;
        if self.items.objects[k].quantity == 0 {
            // Ours: an empty stack leaves the inventory.
            self.items.objects[k].place = crate::item::Place::Gone;
        }
        let made = self.make_world_item(&canonical_kind, 1, position, angles, at);
        self.connor_stats_events += 1;
        match made {
            Ok(name) => {
                self.vars_out.push(("NewInvItem".into(), name.clone()));
                let p = self.items.get(&name).and_then(|o| o.placement()).map_or(position, |pl| pl.position);
                self.note(format!("{at}: KQMonster::dropItem: {who}'s {stack} x{before} -> x{}; {name} ({canonical_kind} x1) put still at ({:.0}, {:.0}, {:.0}); NewInvItem = {name} (ranged-weapons.md 8f)", before - 1, p[0], p[1], p[2]));
                "0".into()
            }
            Err(e) => {
                self.note(format!("{at}: KQMonster::dropItem: {kind}: {e}; not made"));
                "1".into()
            }
        }
    }

    /// `KQConner::inTrap <trapName>` (`script-commands.md` rule 12o,
    /// `traps.md` rule 8c, Q213): exact case-sensitive `KQTrap` lookup;
    /// checks only the live visitor list (`inside`) for Connor, ignoring
    /// `pending_trapped` and performing no geometric test.
    fn connor_in_trap(&mut self, words: &[String], at: &str) -> String {
        let [_, trap_name] = words else {
            self.note(format!("{at}: usage: KQConner::inTrap <trapName>; 0"));
            return "0".into();
        };
        let Some(i) = self.trap_index_exact(trap_name) else {
            self.note(format!("{at}: ERROR KQConner::inTrap: trap '{trap_name}' not found (exact case-sensitive); 0"));
            return "0".into();
        };
        let inside = self.traps[i].has_visitor(CONNOR);
        let r = if inside { "1" } else { "0" };
        self.note(format!("{at}: KQConner::inTrap {trap_name}: {r} (live visitor list only; traps.md rule 8c)"));
        r.into()
    }

    /// `KQConner::removeFromTrap <trapName>` (`script-commands.md` rule 12o,
    /// `traps.md` rule 8c, Q213): exact case-sensitive `KQTrap` lookup;
    /// removes Connor (ignoring ASCII case) only from `pending_trapped`.
    /// Does not touch `inside`, `shrunk`, or emit `Off`/`Cue 302`. Always
    /// returns `"0"`.
    fn connor_remove_from_trap(&mut self, words: &[String], at: &str) -> String {
        let [_, trap_name] = words else {
            self.note(format!("{at}: usage: KQConner::removeFromTrap <trapName>; 0"));
            return "0".into();
        };
        let Some(i) = self.trap_index_exact(trap_name) else {
            self.note(format!("{at}: ERROR KQConner::removeFromTrap: trap '{trap_name}' not found (exact case-sensitive); 0"));
            return "0".into();
        };
        let removed = self.traps[i].remove_pending(CONNOR);
        let left = self.traps[i].pending_trapped.len();
        self.note(format!(
            "{at}: KQConner::removeFromTrap {trap_name}: removed={removed}, pending_left={left} (pending list only; traps.md rule 8c)"
        ));
        "0".into()
    }

    /// `KQObject::collision <name> <+-bits>`: adds or removes bits of an
    /// object's collision mask (traps.md rule 16; traps and doors).
    pub(super) fn collision_mask(&mut self, words: &[String], at: &str) -> String {
        let (Some(name), Some(bits)) = (words.get(1), words.get(2)) else {
            self.note(format!("{at}: usage: KQObject::collision <name> <bits>"));
            return "1".into();
        };
        let Ok(bits) = bits.parse::<i64>() else {
            self.note(format!("{at}: collision {name} {bits}: not a whole number"));
            return "1".into();
        };
        let change = |m: u32| if bits >= 0 { m | bits as u32 } else { m & !(bits.unsigned_abs() as u32) };
        let (old, new, inside) = if let Some(i) = self.trap_index(name) {
            let t = &mut self.traps[i];
            let old = t.settings.mask;
            t.settings.mask = change(old);
            (old, t.settings.mask, t.inside.clone())
        } else if let Some(i) = self.door_index(name) {
            let d = &mut self.doors[i];
            let old = d.collision_mask;
            d.collision_mask = change(old);
            (old, d.collision_mask, Vec::new())
        } else {
            let why = if self.known.contains(&name.to_ascii_lowercase()) { "object kind not tracked yet" } else { "unknown object" };
            self.note(format!("{at}: collision {name} {bits}: {why}; not changed"));
            return "1".into();
        };
        let mut line = format!("{at}: collision {name} {bits:+}: mask {old:#x} -> {new:#x}");
        if !inside.is_empty() {
            // traps.md rule 16: nothing sent now; they get Off when they leave.
            line.push_str(&format!("; inside now: {} (stay inside, Off when they leave)", inside.join(", ")));
        }
        self.note(line);
        "0".into()
    }

    /// `KQObject::collisionType <name> <±bits>`.
    pub(super) fn collision_type(&mut self, words: &[String], at: &str) -> String {
        let (Some(name), Some(bits)) = (words.get(1), words.get(2)) else {
            self.note(format!("{at}: usage: KQObject::collisionType <name> <bits>"));
            return "1".into();
        };
        let Ok(bits) = bits.parse::<i64>() else {
            self.note(format!("{at}: collisionType {name} {bits}: not a whole number"));
            return "1".into();
        };
        if bits == 0 {
            self.note(format!("{at}: collisionType {name} 0: refused"));
            return "1".into();
        }
        let change = |t: u32| if bits > 0 { t | bits as u32 } else { t & !(bits.unsigned_abs() as u32) };
        let (old, new) = if let Some(i) = self.door_index(name) {
            let d = &mut self.doors[i];
            let old = d.collision_type;
            d.collision_type = change(old);
            (old, d.collision_type)
        } else if let Some(i) = self.object_index(name) {
            let o = &mut self.objects[i];
            let old = o.collision_type;
            o.collision_type = change(old);
            (old, o.collision_type)
        } else if let Some(i) = self.chest_index(name) {
            let c = &mut self.chests[i];
            let old = c.collision_type;
            c.collision_type = change(old);
            (old, c.collision_type)
        } else if let Some(c) = self.live_clickable(name).map(|i| &mut self.clickables[i]) {
            let old = c.collision_type;
            c.collision_type = change(old);
            let new = c.collision_type;
            if old != new {
                self.collision_overrides.insert(name.to_ascii_lowercase(), new);
            }
            (old, new)
        } else if let Some(i) = self.character_index(name) {
            let c = self.anims[i].character.as_deref_mut().unwrap();
            let old = c.collision_type;
            c.collision_type = change(old);
            let new = c.collision_type;
            if old != new {
                self.collision_overrides.insert(name.to_ascii_lowercase(), new);
            }
            (old, new)
        } else {
            let why = if self.known.contains(&name.to_ascii_lowercase()) { "object kind not tracked yet" } else { "unknown object" };
            self.note(format!("{at}: collisionType {name} {bits}: {why}; not changed"));
            return "1".into();
        };
        self.note(format!(
            "{at}: collisionType {name} {bits:+}: {old:#x} -> {new:#x} (clickable {} -> {})",
            old & CLICKABLE != 0,
            new & CLICKABLE != 0
        ));
        if old != new {
            self.requests.push(Request::CollisionType {
                name: name.clone(),
                collision_type: new,
                at: at.to_string(),
            });
        }
        "0".into()
    }

    /// `KQConner::setRun 0|1`: the run switch (connor-movement.md rule 4;
    /// any number but 0 counts as on: our reading).
    fn set_run(&mut self, words: &[String], at: &str) -> String {
        match words.get(1).filter(|w| looks_like_number(w)) {
            Some(v) => {
                let run = number_value(v) != 0.0;
                self.note(format!("{at}: setRun {v}: Connor's run switch {}", if run { "on" } else { "off" }));
                self.requests.push(Request::SetRun { run, at: at.to_string() });
                "0".into()
            }
            None => {
                self.note(format!("{at}: usage: KQConner::setRun 0|1: '{}'", words.join(" ")));
                "1".into()
            }
        }
    }

    /// `KQConner::setLevel <n>` (every world's `conStart.cs`;
    /// `interface.md` rule 30a, Q149 a): only the level number is set;
    /// nothing is sent to the meters (the next stats change shows it).
    fn set_level(&mut self, words: &[String], at: &str) -> String {
        let level = words.get(1).filter(|w| looks_like_number(w)).map(|v| number_value(v) as i64).filter(|l| *l >= 1);
        match (level, self.connor_stats.as_mut()) {
            (Some(l), Some(c)) => {
                let (was, stats) = (c.level, c.stats.0);
                c.level = l;
                self.note(format!("{at}: setLevel {l}: Connor's level {was} -> {l}; stats unchanged {stats:?}; nothing sent to the meters (interface.md rule 30a)"));
                "0".into()
            }
            (Some(_), None) => {
                self.note(format!("{at}: setLevel: Connor's stats unknown (no Connor.kq); nothing"));
                "1".into()
            }
            (None, _) => {
                self.note(format!("{at}: usage: KQConner::setLevel <level from 1>: '{}'", words.join(" ")));
                "1".into()
            }
        }
    }

    /// `KQCamera::setRange <min> <max>`: refused unless min < max
    /// (camera.md "Distance" rule 2).
    fn set_range(&mut self, words: &[String], at: &str) -> String {
        let (Some(a), Some(b)) = (words.get(1), words.get(2)) else {
            self.note(format!("{at}: usage: KQCamera::setRange <min> <max>: '{}'", words.join(" ")));
            return "1".into();
        };
        if !looks_like_number(a) || !looks_like_number(b) {
            self.note(format!("{at}: setRange {a} {b}: not numbers; refused"));
            return "1".into();
        }
        let (min, max) = (number_value(a) as f32, number_value(b) as f32);
        if min >= max {
            self.note(format!("{at}: setRange {min} {max}: min not below max; refused (camera.md)"));
            return "1".into();
        }
        self.note(format!("{at}: setRange {min} {max}: camera range"));
        self.requests.push(Request::SetRange { min, max, at: at.to_string() });
        "0".into()
    }

    /// `KQMonster::inventory <who> <type> [qty] [x y z [rx ry rz]]`
    /// (items.md rule 9); `give <type> [qty]` is the same for Connor.
    /// Result 0 and `NewInvItem` = the new object's name, or 1 on an error.
    fn make_item(&mut self, words: &[String], at: &str) -> String {
        let m = match crate::item::read_make(words) {
            Ok(m) => m,
            Err(e) => {
                self.note(format!("{at}: {e}; nothing made"));
                return "1".into();
            }
        };
        let made = match m.position.filter(|_| m.in_world()) {
            Some(p) => self.make_world_item(&m.kind, m.quantity, p, m.angles, at),
            None => {
                if !self.known.contains(&m.who.to_ascii_lowercase()) {
                    self.note(format!("{at}: ERROR {}: unknown character '{}'; nothing made", words.join(" "), m.who));
                    return "1".into();
                }
                let made = self.items.make(&m.kind, m.quantity, Place::Carried(m.who.clone())).map(|o| o.name.clone());
                if let Ok(name) = &made {
                    self.known.insert(name.to_ascii_lowercase());
                }
                made
            }
        };
        match made {
            Ok(name) => {
                let sound = if m.who.eq_ignore_ascii_case("Connor") && !m.in_world() { format!("; {}", self.pickup_sound(&m.kind)) } else { String::new() };
                let line = format!("{at}: made {}; NewInvItem = {name}{sound}", self.items.describe(&name));
                self.vars_out.push(("NewInvItem".into(), name.clone()));
                self.item_note(line);
                // M4 4c-3: Connor's inventory rules (inventory.md rule 8).
                if m.who.eq_ignore_ascii_case("Connor") && !m.in_world() {
                    crate::connor_inventory::receive(self, &name, None, &format!("{at}: {}", words[0]));
                }
                "0".into()
            }
            Err(e) => {
                self.item_note(format!("{at}: ERROR {}: {e}; nothing made", words.join(" ")));
                "1".into()
            }
        }
    }

    /// `KQMonster::checkInventory <who> <type> [variable]` (items.md rule
    /// 10): 1 if found, 0 if not or on any error; the variable gets the
    /// found object's name.
    fn check_inventory(&mut self, words: &[String], at: &str) -> String {
        let (Some(who), Some(kind)) = (words.get(1), words.get(2)) else {
            self.note(format!("{at}: usage: KQMonster::checkInventory <who> <type> [variable]"));
            return "0".into();
        };
        if self.items.kind(kind).is_none() {
            self.item_note(format!("{at}: ERROR checkInventory {who} {kind}: no such item type; 0"));
            return "0".into();
        }
        match self.items.find(who, kind).map(|o| o.name.clone()) {
            Some(name) => {
                let into = words.get(3).map_or(String::new(), |v| format!(" (into {v})"));
                if let Some(var) = words.get(3) {
                    self.vars_out.push((var.clone(), name.clone()));
                }
                self.item_note(format!("{at}: checkInventory {who} {kind}: found {name}{into}: 1"));
                "1".into()
            }
            None => {
                self.item_note(format!("{at}: checkInventory {who} {kind}: none: 0"));
                "0".into()
            }
        }
    }

    /// `getConInventory` (`inventory.md` rules 20–26, Q166): nine
    /// `ConInv::` variables, each the `ID #` of the first carried item
    /// whose category is exactly that place (placeholders count), else 0;
    /// what he carries, not what is drawn. Always 0; the nine lines go to
    /// the log (our console). Our Connor and his list always exist, so the
    /// "can't find Connor" errors (rule 26) never happen here.
    fn get_con_inventory(&mut self, at: &str) -> String {
        const PLACES: [(&str, &str); 9] = [
            ("Long", "LongWeapon"),
            ("Short", "ShortWeapon"),
            ("Armor", "Armor"),
            ("FullArmor", "FullArmor"),
            ("UnderArmor", "UnderArmor"),
            ("Pants", "Pants"),
            ("Gloves", "Gloves"),
            ("Helmet", "Helmet"),
            ("Boots", "FootWear"),
        ];
        for (var, category) in PLACES {
            let id = self
                .items
                .objects
                .iter()
                .filter(|o| o.carried_by("Connor"))
                .filter_map(|o| self.items.kind(&o.kind))
                .find(|t| t.category.eq_ignore_ascii_case(category))
                .map_or(0, |t| t.id.unwrap_or(0));
            let var = format!("ConInv::{var}");
            self.item_note(format!("{at}: getConInventory: {:<20}{id}", format!("{var}:")));
            self.vars_out.push((var, id.to_string()));
        }
        "0".into()
    }

    /// `exist <name>` (`anim-scripts.md` rule 38, Q162): 0 if the name is
    /// a world object now, 1 if not; a name deleted in this same event
    /// still counts. Prints nothing (we log it). Wrong word count: the
    /// usage line and 0.
    pub(super) fn exist(&mut self, words: &[String], at: &str) -> String {
        let [_, name] = words else {
            self.note(format!("{at}: usage: exist Object; 0 (anim-scripts.md rule 38)"));
            return "0".into();
        };
        let lower = name.to_ascii_lowercase();
        let is_del = self.is_deleted(name);
        let found = (self.known.contains(&lower) && !is_del) || self.deleted_this_event.contains(&lower);
        let why = match (found, is_del) {
            (true, true) => "deleted in this same event: still there",
            (true, false) => "there",
            (false, true) => "deleted",
            (false, false) => "no such object",
        };
        self.note(format!("{at}: exist {name}: {why}: {}", if found { 0 } else { 1 }));
        if found { "0" } else { "1" }.into()
    }

    /// `KQObject::setScript <name> <script | none>` (`anim-scripts.md` rule
    /// 33, Q154): any object with a script slot (items, characters,
    /// clickables, doors, scripted objects, chests, buildings) takes the
    /// new script, which gets `Init` at once, inside the command; `none`
    /// removes it with no call; an unknown name does nothing (the original
    /// writes nothing; we log it).
    fn set_script(&mut self, words: &[String], at: &str) -> String {
        let [_, name, value] = words else {
            self.note(format!("{at}: usage: KQObject::setScript <object> <script>; nothing"));
            return "1".into();
        };
        let script = (!value.eq_ignore_ascii_case("none")).then(|| value.clone());
        let same = |n: &str| n.eq_ignore_ascii_case(name);
        let mut kinds = Vec::new();
        if let Some(i) = self.items.index(name) {
            self.items.objects[i].script = script.clone();
            kinds.push("item");
        }
        for a in self.anims.iter_mut().filter(|a| same(&a.player.name)) {
            a.script = script.clone();
            kinds.push(if a.character.is_some() { "character" } else { "animated object" });
        }
        for c in self.clickables.iter_mut().filter(|c| same(&c.name)) {
            c.script = script.clone();
            kinds.push("clickable");
        }
        for m in self.monsters.iter_mut().filter(|m| same(&m.name)) {
            m.script = script.clone();
            kinds.push("talker");
        }
        for d in self.doors.iter_mut().filter(|d| same(&d.door.name)) {
            d.script = script.clone();
            kinds.push("door");
        }
        for c in self.chests.iter_mut().filter(|c| same(&c.chest.name)) {
            c.script = script.clone();
            kinds.push("chest");
        }
        for o in self.objects.iter_mut().filter(|o| same(o.name())) {
            o.script = script.clone();
            kinds.push("scripted object");
        }
        for b in self.buildings.iter_mut().filter(|b| same(&b.name)) {
            b.script = script.clone();
            kinds.push("building");
        }
        if kinds.is_empty() {
            self.note(format!("{at}: setScript {name}: no object by that name; nothing (rule 33)"));
            return "0".into();
        }
        let init = match &script {
            Some(s) => {
                self.calls_out.push((s.clone(), vec![name.clone(), "Init".into()]));
                "; its Init runs now"
            }
            None => "; no call",
        };
        let line = format!("{at}: setScript {name} ({}): script {script:?}{init} (anim-scripts.md rule 33)", kinds.join(", "));
        if kinds.contains(&"item") {
            self.item_note(line.clone());
        }
        self.note(line);
        "0".into()
    }

    /// `setDontLook`, `setHidden` and `deleteObject` on an item object.
    /// `setHidden` and `deleteObject` on other objects stay stubs (as
    /// before 3e-2); `setDontLook` is not tracked there.
    fn item_change(&mut self, words: &[String], at: &str) -> String {
        let command = words[0].as_str();
        let Some(name) = words.get(1) else {
            self.note(format!("{at}: usage: {command} <object> ..."));
            return "1".into();
        };
        if let (Some(o), "KQObject::setHidden") = (self.object_index(name), command) {
            let hidden = words.get(2).is_some_and(|v| looks_like_number(v) && number_value(v) != 0.0);
            self.objects[o].hidden = hidden;
            self.note(format!("{at}: setHidden {name}: object hidden {hidden}"));
            return "0".into();
        }
        if let (Some(c), "KQObject::setHidden") = (self.chest_index(name), command) {
            // A chest (`wizchest.cs` on `Reveal`): not drawn, not clickable.
            let hidden = words.get(2).is_some_and(|v| looks_like_number(v) && number_value(v) != 0.0);
            self.chests[c].hidden = hidden;
            self.note(format!("{at}: setHidden {name}: chest hidden {hidden}"));
            return "0".into();
        }
        let Some(i) = self.items.index(name) else {
            if command == "KQObject::setHidden" {
                // Any other placed object (3k-2, objects.md "Hidden
                // objects"): the draw-distance test makes it not drawn and
                // not touched (its collider leaves the collision world).
                if !self.known.contains(&name.to_ascii_lowercase()) {
                    self.note(format!("{at}: setHidden: unknown object '{name}'; nothing"));
                    return "1".into();
                }
                let hidden = words.get(2).is_some_and(|v| looks_like_number(v) && number_value(v) != 0.0);
                self.plain_hidden.insert(name.to_ascii_lowercase(), hidden);
                self.note(format!("{at}: setHidden {name}: placed object hidden {hidden} (not drawn, not touched, from the next frame)"));
                return "0".into();
            }
            let why = if self.known.contains(&name.to_ascii_lowercase()) { "object kind not tracked yet" } else { "unknown object" };
            self.note(format!("{at}: {}: {why}; not changed", words.join(" ")));
            return "1".into();
        };
        let value = words.get(2).cloned().unwrap_or_default();
        let flag = looks_like_number(&value).then(|| number_value(&value) != 0.0);
        let o = &mut self.items.objects[i];
        let line = match (command, flag) {
            ("KQObject::setDontLook", Some(on)) => {
                o.do_not_point_at = on;
                format!("setDontLook {}: doNotPointAt {on}", o.name)
            }
            ("KQObject::setHidden", Some(on)) => {
                o.hidden = on;
                format!("setHidden {}: hidden {on}", o.name)
            }
            _ => {
                self.note(format!("{at}: usage: '{}'", words.join(" ")));
                return "1".into();
            }
        };
        self.item_note(format!("{at}: {line}"));
        "0".into()
    }

    /// The `acceptsInventory` / `acceptAllItems` values an object was
    /// loaded with (doors, scripted objects, clickables, buildings; chests
    /// and items have none).
    fn accept_keys(&self, name: &str) -> Option<(Option<String>, bool)> {
        let same = |n: &str| n.eq_ignore_ascii_case(name);
        if let Some(d) = self.doors.iter().find(|d| same(&d.door.name)) {
            return Some((d.accepts_inventory.clone(), d.accept_all_items));
        }
        if let Some(o) = self.objects.iter().find(|o| same(o.name())) {
            return Some((o.accepts_inventory.clone(), o.accept_all_items));
        }
        if let Some(c) = self.clickables.iter().find(|c| same(&c.name)) {
            return Some((c.accepts_inventory.clone(), c.accept_all_items));
        }
        if let Some(r) = self.river_controls.iter().find(|r| same(&r.name)) {
            return Some((r.accepts_inventory.clone(), false));
        }
        self.buildings.iter().find(|b| same(&b.name)).map(|b| (b.accepts_inventory.clone(), b.accept_all_items))
    }

    /// Object `name`'s accept list (`clicking.md` rules 13-15), read from
    /// its keys the first time (normally when it enters the world).
    pub(super) fn accepts_entry(&mut self, name: &str) -> &mut Accepts {
        let key = name.to_ascii_lowercase();
        if !self.accepts.contains_key(&key) {
            let mut a = Accepts::default();
            if let Some((list, all)) = self.accept_keys(name) {
                a.all = all;
                let unknown = list.as_deref().map_or_else(Vec::new, |v| a.read(v, &self.items.types));
                if !unknown.is_empty() {
                    self.note(format!("{name}: acceptsInventory names no item type {unknown:?}; skipped (the original would crash)"));
                }
            }
            self.accepts.insert(key.clone(), a);
        }
        self.accepts.get_mut(&key).expect("just inserted")
    }

    /// A copy of object `name`'s accept list.
    pub(super) fn accepts_of(&mut self, name: &str) -> Accepts {
        self.accepts_entry(name).clone()
    }

    /// `KQObject::setAccepts <object> <value>` (`clicking.md` rule 16):
    /// adds to what the object accepts.
    fn set_accepts(&mut self, words: &[String], at: &str) -> String {
        let [_, name, value @ ..] = words else {
            self.note(format!("{at}: usage: KQObject::setAccepts <object> <value>: '{}'", words.join(" ")));
            return "1".into();
        };
        if value.is_empty() || !self.known.contains(&name.to_ascii_lowercase()) {
            self.note(format!("{at}: ERROR KQObject::setAccepts: unknown object or no value: '{}'", words.join(" ")));
            return "1".into();
        }
        let types = self.items.types.clone();
        let entry = self.accepts_entry(name);
        let unknown = entry.read(&value.join(" "), &types);
        let updated = entry.clone();
        let now = describe_accepts(entry);
        self.accepts_overrides.insert(name.to_ascii_lowercase(), updated);
        let skipped = if unknown.is_empty() { String::new() } else { format!("; skipped unknown {unknown:?}") };
        self.note(format!("{at}: KQObject::setAccepts {name} {}: now accepts {now}{skipped}", value.join(" ")));
        "0".into()
    }

    /// `conClickItem <objectName>` (`script-commands.md` rule 12c, Batch 4):
    /// dispatches an empty-hand (`do`) `ConnorAction` synchronously from Connor
    /// to `<objectName>`, bypassing reach, turning, `handsOff`, and the queue;
    /// returns `"1"` on success, `"0"` on usage error or missing object.
    fn con_click_item(&mut self, words: &[String], at: &str) -> String {
        let [_, target] = words else {
            self.note(format!("{at}: usage: conClickItem <objectName>: '{}'", words.join(" ")));
            return "0".into();
        };
        if self.is_gone(target) {
            self.note(format!("{at}: conClickItem: can't find object name {target}"));
            return "0".into();
        }
        if let Some(i) = self.items.index(target) {
            let o = self.items.objects[i].clone();
            if o.place == Place::Gone {
                self.note(format!("{at}: conClickItem: can't find object name {target}"));
                return "0".into();
            }
            if let Some(placement) = o.placement().filter(|_| !o.hidden) {
                let before = self.items.count(CONNOR, &o.kind);
                crate::connor_inventory::receive(self, &o.name, Some(placement.position), "conClickItem");
                let after = self.items.count(CONNOR, &o.kind);
                let sound = self.pickup_sound(&o.kind);
                self.item_note(format!("{at}: conClickItem {} ({} x{}): picked up; Connor's {} {before} -> {after}; {sound}", o.name, o.kind, o.quantity, o.kind));
            }
            let script_note = match o.script {
                Some(script) => {
                    self.calls_out.push((script.clone(), vec![o.name.clone(), "ConnorAction".into(), "do".into(), "do".into()]));
                    format!(" -> runs {script}")
                }
                None => String::new(),
            };
            self.note(format!("{at}: conClickItem {}: dispatched empty-hand ConnorAction synchronously{script_note} (script-commands.md rule 12c)", o.name));
            return "1".into();
        }
        let same = |n: &str| n.eq_ignore_ascii_case(target);
        let found: Option<(String, Option<String>)> = if let Some(d) = self.doors.iter().find(|d| !d.gone && same(&d.door.name)) {
            Some((d.door.name.clone(), d.script.clone()))
        } else if let Some(o) = self.objects.iter().find(|o| !o.gone && same(o.name())) {
            Some((o.name().to_string(), o.script.clone()))
        } else if let Some(c) = self.clickables.iter().find(|c| !c.gone && same(&c.name)) {
            Some((c.name.clone(), c.script.clone()))
        } else if let Some(b) = self.buildings.iter().find(|b| same(&b.name)) {
            Some((b.name.clone(), b.script.clone()))
        } else if let Some(a) = self.anims.iter().find(|a| !a.gone && same(&a.player.name)) {
            Some((a.player.name.clone(), a.script.clone()))
        } else if let Some(c) = self.chests.iter().find(|c| !c.gone && same(&c.chest.name)) {
            Some((c.chest.name.clone(), c.script.clone()))
        } else if let Some(m) = self.monsters.iter().find(|m| same(&m.name)) {
            Some((m.name.clone(), m.script.clone()))
        } else if self.known.contains(&target.to_ascii_lowercase()) {
            Some((target.clone(), None))
        } else {
            None
        };
        let Some((canonical, script)) = found else {
            self.note(format!("{at}: conClickItem: can't find object name {target}"));
            return "0".into();
        };
        let script_note = match script {
            Some(s) => {
                self.calls_out.push((s.clone(), vec![canonical.clone(), "ConnorAction".into(), "do".into(), "do".into()]));
                format!(" -> runs {s}")
            }
            None => String::new(),
        };
        self.note(format!("{at}: conClickItem {canonical}: dispatched empty-hand ConnorAction synchronously{script_note} (script-commands.md rule 12c)"));
        "1".into()
    }

    /// `getEndLoop <from> <to> <1|0>` (`clicking.md` rule 21): with 1, `<to>`
    /// is told whenever one of `<from>`'s play-once movements ends; 0 stops
    /// it. One listener per object; a new one replaces the old (inferred
    /// by A from the usage text).
    fn get_end_loop(&mut self, words: &[String], at: &str) -> String {
        let [_, from, to, on] = words else {
            self.note(format!("{at}: usage: getEndLoop <from> <to> <1|0>: '{}'", words.join(" ")));
            return "1".into();
        };
        for n in [from, to] {
            if !self.known.contains(&n.to_ascii_lowercase()) {
                self.note(format!("{at}: ERROR getEndLoop: unknown object '{n}'"));
                return "1".into();
            }
        }
        let key = from.to_ascii_lowercase();
        if number_value(on) != 0.0 {
            self.note(format!("{at}: getEndLoop: {to} hears when {from}'s play-once movements end"));
            self.end_loop_listeners.insert(key, to.clone());
        } else {
            self.note(format!("{at}: getEndLoop: {from} no longer reports its movements' ends"));
            self.end_loop_listeners.remove(&key);
        }
        "0".into()
    }

    /// `KQCamera::follow <name> [aim_only]` (`camera.md` rule 1, "Camera flights and cuts").
    fn camera_follow(&mut self, words: &[String], at: &str) -> String {
        let Some(who) = words.get(1) else {
            self.note(format!("{at}: usage: KQCamera::follow <object|none> [aim_only]"));
            return "1".into();
        };
        let aim_only = words.get(2).is_some_and(|s| s == "1" || s.eq_ignore_ascii_case("true"));
        if who.eq_ignore_ascii_case("Connor") {
            self.note(format!("{at}: KQCamera::follow Connor: the camera follows Connor{}", if aim_only { " (aim only)" } else { "" }));
            self.requests.push(Request::CameraFollow { connor: true, other: None, aim_only, at: at.to_string() });
            return "0".into();
        }
        if who.eq_ignore_ascii_case("none") {
            self.note(format!("{at}: KQCamera::follow none: the camera stays where it is (camera.md rule 1)"));
            self.requests.push(Request::CameraFollow { connor: false, other: None, aim_only: false, at: at.to_string() });
            return "0".into();
        }
        self.note(format!("{at}: KQCamera::follow {who}: aims enabled{} (camera.md flights & cuts)", if aim_only { " (aim only)" } else { " (places & aims)" }));
        self.requests.push(Request::CameraFollow { connor: false, other: Some(who.clone()), aim_only, at: at.to_string() });
        "0".into()
    }

    /// Whether the player may toggle first-person mode with F2
    /// (`first-person.md` 5.1).
    pub fn can_change_fp(&self) -> bool {
        !self.connor_hands_off && !self.first_person_locked && !self.rope_first_person_lock
    }

    pub fn is_first_person_locked(&self) -> bool {
        self.first_person_locked || self.rope_first_person_lock
    }

    /// Whether Connor carries `INVITEM_TempleArmor` (`inventory.md` rule 8, T4-6).
    pub fn has_temple_armor(&self) -> bool {
        self.items
            .objects
            .iter()
            .any(|o| o.carried_by(crate::talk::CONNOR) && o.kind.eq_ignore_ascii_case("INVITEM_TempleArmor"))
    }

    pub fn set_first_person_state(&mut self, on: bool) {
        self.first_person = on;
    }

    /// Restores first-person state and lock from a save without emitting
    /// [`Request::SetFirstPersonMode`].
    pub fn restore_fp_state(&mut self, fp: bool, can_change: bool) {
        self.first_person = fp;
        self.first_person_locked = !can_change;
    }

    /// Forces third person for a temporary interaction (Talk, Push, ThrowRock,
    /// Tile teleport, etc.; `first-person.md` 5.2). Returns `was_fp` to pass
    /// to [`WorldState::force_third_person_pop`].
    pub fn force_third_person_push(&mut self, tag: &str) -> bool {
        let was_fp = self.first_person;
        self.first_person_locked = true;
        if was_fp {
            self.first_person = false;
            self.requests.push(Request::SetFirstPersonMode { on: false, at: tag.to_string() });
        }
        was_fp
    }

    /// Ends a temporary forced third-person scope started by
    /// [`WorldState::force_third_person_push`].
    pub fn force_third_person_pop(&mut self, was_fp: bool, tag: &str) {
        self.first_person_locked = false;
        if was_fp {
            self.first_person = true;
            self.requests.push(Request::SetFirstPersonMode { on: true, at: tag.to_string() });
        }
    }

    /// `setThirdPerson [1]` (`camera.md` "First person" rule 7), a toggle
    /// cutscenes call in pairs.
    fn set_third_person(&mut self, words: &[String], at: &str) -> String {
        let var = if self.world_name.is_empty() {
            "SetThirdPerson::WasFirstPerson".to_string()
        } else {
            format!("{}::SetThirdPerson::WasFirstPerson", self.world_name)
        };
        if self.first_person {
            self.first_person = false;
            self.first_person_locked = true;
            self.was_first_person = true;
            self.vars_out.push((var, "1".into()));
            self.requests.push(Request::SetFirstPersonMode { on: false, at: at.to_string() });
            self.note(format!("{at}: setThirdPerson: first person -> WasFirstPerson 1, F2 locked, switching to third person"));
            return "0".into();
        }
        if self.was_first_person {
            self.was_first_person = false;
            self.first_person_locked = false;
            self.first_person = true;
            self.vars_out.push((var, "0".into()));
            self.requests.push(Request::SetFirstPersonMode { on: true, at: at.to_string() });
            self.note(format!("{at}: setThirdPerson: WasFirstPerson 1 -> 0, F2 unlocked, back to first person"));
            return "0".into();
        }
        self.first_person_locked = !self.first_person_locked;
        let one = if words.get(1).is_some_and(|w| w == "1") {
            self.vars_out.push((var, "0".into()));
            " (setThirdPerson 1: variable set to 0)"
        } else {
            ""
        };
        self.note(format!(
            "{at}: setThirdPerson: third person, WasFirstPerson 0: the first-person key is now {}{one}",
            if self.first_person_locked { "locked" } else { "allowed" }
        ));
        "0".into()
    }

    /// `setFirstPerson` (`camera.md` rule 8, Batch 3): mirror-image toggle
    /// using the unprefixed global variable `SetFirstPerson::WasThirdPerson`.
    /// Requires exact 1 word.
    fn set_first_person(&mut self, words: &[String], at: &str) -> String {
        if words.len() != 1 {
            self.note(format!("{at}: usage: setFirstPerson (got {} word(s)); nothing", words.len()));
            return "0".into();
        }
        if !self.first_person {
            self.first_person = true;
            self.was_third_person = true;
            self.first_person_locked = true;
            self.forced_first_person = true;
            self.vars_out.push(("SetFirstPerson::WasThirdPerson".into(), "1".into()));
            self.requests.push(Request::SetFirstPersonMode { on: true, at: at.to_string() });
            self.note(format!("{at}: setFirstPerson: third person -> SetFirstPerson::WasThirdPerson 1, F2 locked, forced first person"));
        } else if self.forced_first_person {
            self.first_person = false;
            self.was_third_person = false;
            self.first_person_locked = false;
            self.forced_first_person = false;
            self.vars_out.push(("SetFirstPerson::WasThirdPerson".into(), "0".into()));
            self.requests.push(Request::SetFirstPersonMode { on: false, at: at.to_string() });
            self.note(format!("{at}: setFirstPerson: WasThirdPerson 1 -> SetFirstPerson::WasThirdPerson 0, F2 unlocked, back to third person"));
        } else {
            self.first_person_locked = !self.first_person_locked;
            self.note(format!(
                "{at}: setFirstPerson: already first person, WasThirdPerson 0: F2 key now {}",
                if self.first_person_locked { "locked" } else { "allowed" }
            ));
        }
        "0".into()
    }

    /// `KQConner::setRelDamage <fraction>` (`script-commands.md` rule 12a, Batch 3):
    /// computes `d = trunc(-level * 10 * fraction)` and sets `$CurRelDamage = d`,
    /// `$CurRelHealth = -d`.
    fn set_rel_damage(&mut self, words: &[String], at: &str) -> String {
        if words.len() != 2 {
            self.note(format!("{at}: usage: KQConner::setRelDamage <fraction>; nothing"));
            return "0".into();
        }
        let level = self.connor_stats.map_or(1, |c| c.level);
        let frac = number_value(&words[1]);
        let d = (-(level as f64) * 10.0 * frac).trunc() as i64;
        self.vars_out.push(("CurRelDamage".into(), d.to_string()));
        self.vars_out.push(("CurRelHealth".into(), (-d).to_string()));
        self.note(format!("{at}: KQConner::setRelDamage {}: level {level} -> CurRelDamage={d}, CurRelHealth={} (script-commands.md rule 12a)", words[1], -d));
        "0".into()
    }

    /// `KQConner::reduceHealth <fraction> <minFraction>` (`script-commands.md` rule 12k, Batch 7).
    fn reduce_health_cmd(&mut self, words: &[String], at: &str) -> String {
        if words.len() != 3 {
            self.note(format!("{at}: usage: KQConner::reduceHealth <fraction> <minFraction>; nothing"));
            return "0".into();
        }
        let frac = number_value(&words[1]);
        let min_frac = number_value(&words[2]);
        let Some(c) = self.connor_stats.as_mut() else {
            self.note(format!("{at}: KQConner::reduceHealth: no Connor stats"));
            return "0".into();
        };
        let level = c.level;
        let max_hp = (level * 10) as f64;
        let before = c.stats.0[0];
        let loss = (max_hp * frac).trunc() as i64;
        let after = if max_hp > 0.0 && ((before - loss) as f64) / max_hp < min_frac {
            (max_hp * min_frac).trunc() as i64
        } else {
            before - loss
        };
        c.stats.0[0] = after;
        self.connor_stats_events += 1;
        self.note(format!(
            "{at}: KQConner::reduceHealth {} {}: level {level} ({max_hp:.0} max) health {before} -> {after} (script-commands.md rule 12k)",
            words[1], words[2]
        ));
        if after < 0 {
            self.requests.push(Request::ConnorDies {
                kind: crate::fight::HitKind::Normal,
                now: false,
                at: at.to_string(),
            });
        }
        "0".into()
    }

    /// `KQObject::setFootStepSound <obj> <int>` (`script-commands.md` rule 12i, Batch 7).
    fn set_footstep_sound_cmd(&mut self, words: &[String], at: &str) -> String {
        if words.len() != 3 {
            self.note(format!("{at}: usage: KQObject::setFootStepSound <object> <int>; nothing"));
            return "0".into();
        }
        let name = words[1].clone();
        let sound = number_value(&words[2]) as i64;
        self.note(format!("{at}: KQObject::setFootStepSound {name} {sound} (script-commands.md rule 12i)"));
        self.requests.push(Request::SetFootStepSound { name, sound, at: at.to_string() });
        "0".into()
    }

    /// `KQCamera::setHeight2 <height>` (`script-commands.md` rule 12j, Batch 7).
    fn camera_set_height2_cmd(&mut self, words: &[String], at: &str) -> String {
        if words.len() != 2 {
            self.note(format!("{at}: usage: KQCamera::setHeight2 <height>; nothing"));
            return "0".into();
        }
        let height = number_value(&words[1]) as f32;
        self.note(format!("{at}: KQCamera::setHeight2 {height} (script-commands.md rule 12j)"));
        self.requests.push(Request::SetCameraHeight2 { height, at: at.to_string() });
        "0".into()
    }

    /// `KQCamera::setHeight <0|1>` (`script-commands.md` rule 12j, Batch 7).
    fn camera_set_height_cmd(&mut self, words: &[String], at: &str) -> String {
        if words.len() != 2 {
            self.note(format!("{at}: usage: KQCamera::setHeight <0|1>; nothing"));
            return "0".into();
        }
        let use_alt = number_value(&words[1]) != 0.0;
        self.note(format!("{at}: KQCamera::setHeight {}: {} (script-commands.md rule 12j)", words[1], if use_alt { "camHeight2" } else { "camHeight1" }));
        self.requests.push(Request::SetCameraHeight { use_alt, at: at.to_string() });
        "0".into()
    }

    /// `KQMonster::preSpecial <monsterName>` (`script-commands.md` rule 12b, Batch 3):
    /// turns ON current animation's interruptable flag and resets cached wanted to `"Stop"`.
    fn pre_special(&mut self, words: &[String], at: &str) -> String {
        if words.len() != 2 {
            self.note(format!("{at}: usage: KQMonster::preSpecial <monsterName>; nothing"));
            return "0".into();
        }
        let who = &words[1];
        if who.eq_ignore_ascii_case(CONNOR) {
            self.note(format!("{at}: KQMonster::preSpecial Connor: interruptable on, wanted 'Stop' (script-commands.md rule 12b)"));
            self.requests.push(Request::ConnorPreSpecial { at: at.to_string() });
            return "0".into();
        }
        let Some(i) = self.character_index(who) else {
            self.note(format!("{at}: KQMonster::preSpecial: can't find monster {who} (script-commands.md rule 12b)"));
            return "0".into();
        };
        let p = &mut self.anims[i].player;
        p.cut_short = true;
        p.waiting = Some(crate::named_anim::STOP_NAME.to_string());
        p.chosen = None;
        let name = p.name.clone();
        self.character_note(&name, format!("{at}: KQMonster::preSpecial: interruptable on, wanted 'Stop' (script-commands.md rule 12b)"));
        "0".into()
    }

    /// `KQConner::addImmunity <mask>` (`water.md` "Liquid damage" rule 5, Batch 3):
    /// bitwise-ORs `<mask>` into Connor's 16-bit liquid immunity mask.
    fn add_immunity(&mut self, words: &[String], at: &str) -> String {
        if words.len() != 2 {
            self.note(format!("{at}: usage: KQConner::addImmune  immuneValue"));
            return "0".into();
        }
        let mask = (number_value(&words[1]).trunc() as i64) as u16;
        self.connor_immunities |= mask;
        self.note(format!("{at}: KQConner::addImmunity {mask} (0x{mask:x}): connor immunities now 0x{:x} (water.md rule 5)", self.connor_immunities));
        "0".into()
    }

    /// The camera's spot list, flights and cuts (`camera.md` "Camera
    /// flights and cuts" rules 1, 3, 4): requests for the viewer's camera.
    /// `addCamLoc x y z [newlist]`; `flyToCamLoc x y z [seconds [endRoll]]`
    /// (`endRoll` only read with exactly those five numbers);
    /// `cutToCamLoc x y z [roll]`.
    fn cam_loc(&mut self, words: &[String], at: &str) -> String {
        let n = words.len() - 1;
        // camera.md rule 4b (Q180, I-7): at least 3 numbers (`addCamLoc`
        // exactly 3 or 4); every word read as C's `atof` (`-.6`, `5.`; no
        // number at its start = 0, no message).
        let add = words[0] == "KQCamera::addCamLoc";
        if n < 3 || (add && n > 4) {
            self.note(format!("{at}: usage: {} x y z …: '{}'", words[0], words.join(" ")));
            return "1".into();
        }
        let v = |i: usize| words.get(i).map(|w| c_atof(w) as f32);
        let p = [v(1).unwrap_or(0.0), v(2).unwrap_or(0.0), v(3).unwrap_or(0.0)];
        let at_s = at.to_string();
        let (line, request) = match words[0].as_str() {
            "KQCamera::addCamLoc" => {
                // `newlist` as a whole number (C `atoi`: `1.9` is 1).
                let newlist = words.get(4).is_some_and(|w| c_atof(w).trunc() != 0.0);
                (format!("spot ({:.0}, {:.0}, {:.0}){}", p[0], p[1], p[2], if newlist { ", a new list" } else { " added to the list" }), Request::CamSpot { spot: p, newlist, at: at_s })
            }
            "KQCamera::flyToCamLoc" => {
                // Rule 4b: seconds below 0 count as 0; the end roll only
                // with exactly 5 numbers.
                let seconds = v(4).map(|s| s.max(0.0));
                let end_roll = if n == 5 { v(5) } else { None };
                (
                    format!("fly to the nearest spot, aiming at ({:.0}, {:.0}, {:.0}), {}, end roll {:.3}", p[0], p[1], p[2], seconds.map_or("no seconds (5,000 per second)".into(), |s| format!("{s} s")), end_roll.unwrap_or(0.0)),
                    Request::CamFly { aim: p, seconds, end_roll, at: at_s },
                )
            }
            _ => {
                // Rule 4b: the roll only with exactly 4 numbers.
                let roll = if n == 4 { v(4).unwrap_or(0.0) } else { 0.0 };
                (format!("cut to the nearest spot, aiming at ({:.0}, {:.0}, {:.0}), roll {roll:.3}", p[0], p[1], p[2]), Request::CamCut { aim: p, roll, at: at_s })
            }
        };
        self.note(format!("{at}: {}: {line}", words[0]));
        self.requests.push(request);
        "0".into()
    }

    /// `KQCamera::shake <seconds> <xMax> <xPeriod> <zMax> <zPeriod>` (`camera.md`).
    fn cam_shake(&mut self, words: &[String], at: &str) -> String {
        let [_, sec, xm, xp, zm, zp] = words else {
            self.note(format!("{at}: usage: KQCamera::shake <seconds> <xMax> <xPeriod> <zMax> <zPeriod>; nothing"));
            return "0".into();
        };
        let (seconds, x_max, x_period, z_max, z_period) = (
            c_atof(sec) as f32,
            c_atof(xm) as f32,
            c_atof(xp) as f32,
            c_atof(zm) as f32,
            c_atof(zp) as f32,
        );
        self.note(format!("{at}: KQCamera::shake {seconds} {x_max} {x_period} {z_max} {z_period} (camera.md)"));
        self.requests.push(Request::CamShake { seconds, x_max, x_period, z_max, z_period, at: at.to_string() });
        "0".into()
    }

    /// `KQConner::JumpDir` (`anim-scripts.md` rule 29): 1 in the Jump
    /// state with `backJump`, 0 with `jump` or `runJump`; outside a jump 0
    /// and the usage text on the console.
    fn jump_dir(&mut self, at: &str) -> String {
        match self.connor_jump {
            Some(jump) => {
                let back = jump.eq_ignore_ascii_case("backJump");
                self.note(format!("{at}: KQConner::JumpDir: {} (Connor is in the Jump state with {jump})", u8::from(back)));
                u8::from(back).to_string()
            }
            None => {
                self.note(format!("{at}: KQConner::JumpDir: 0; console: \"returns 0 if forward, 1 if backward\" (Connor is not in the Jump state)"));
                "0".into()
            }
        }
    }

    /// `KQConner::endJump` (`anim-scripts.md` rule 28): in the Jump state a
    /// request that finishes the jump (gravity on, steps 325, cut short;
    /// no state change), result 1; otherwise the usage text on the console
    /// and 0.
    fn end_jump(&mut self, at: &str) -> String {
        match self.connor_jump {
            Some(jump) => {
                self.note(format!("{at}: KQConner::endJump: Connor's {jump} is finished (gravity on, steps 325, cut short; he stays in the Jump state)"));
                self.requests.push(Request::EndJump { at: at.to_string() });
                "1".into()
            }
            None => {
                self.note(format!("{at}: KQConner::endJump: 0; console: \"use when Connor is in the jump state to get him out of it\" (he is not in it)"));
                "0".into()
            }
        }
    }

    /// `KQConner::walkTo x y [<who> <c> <d>]`, `KQConner::runTo …` and
    /// `pointAndCue x y z [<who> <c> <d>]` (`anim-scripts.md` rules
    /// 24–25): a request for Connor. Without `<who>` no cue is sent
    /// (`walkTo x y`, 6 lines in the data); a missing `<c>` or `<d>` is 0.
    pub(super) fn connor_auto(&mut self, words: &[String], at: &str) -> String {
        use crate::connor_auto::{AutoKind, AutoMove, Cue};
        let point = words[0] == "pointAndCue";
        let numbers = if point { 3 } else { 2 };
        let ok = words.len() > numbers && words[1..=numbers].iter().all(|w| looks_like_number(w));
        if !ok {
            self.note(format!("{at}: usage: {} x y{} [<who> <cue> <data>]: '{}'", words[0], if point { " z" } else { "" }, words.join(" ")));
            return "1".into();
        }
        let target = [number_value(&words[1]) as f32, number_value(&words[2]) as f32];
        let kind = if point { AutoKind::Point } else { AutoKind::Walk { run: words[0] == "KQConner::runTo" } };
        let rest = &words[numbers + 1..];
        // `walkTo` / `runTo` with an object but not both cue numbers (4 or
        // 5 words): a console line, the walk, no cue (rule 24, Q94 d).
        if !point && (1..3).contains(&rest.len()) {
            self.note(format!("{at}: {}: console: \"must have objName...\" (an object without both cue numbers): the walk happens, no cue", words[0]));
        }
        let cue = rest.first().filter(|_| point || rest.len() >= 3).map(|who| Cue {
            who: who.clone(),
            c: rest.get(1).cloned().unwrap_or_else(|| "0".into()),
            d: rest.get(2).cloned().unwrap_or_else(|| "0".into()),
        });
        let then = cue.as_ref().map_or("no cue (no object named)".to_string(), |c| format!("then KQCueEvent {} {} to {}", c.c, c.d, c.who));
        self.note(format!("{at}: {}: Connor {} ({:.0}, {:.0}), {then}", words[0], if point { "turns to face" } else { "turns, then goes straight ahead to" }, target[0], target[1]));
        self.requests.push(Request::ConnorAuto { auto: AutoMove::new(kind, target, cue), at: at.to_string() });
        "0".into()
    }

    /// `goldCoinPersists 0|1` (`inventory.md` rule 12, M4 4c-4): while on,
    /// coins accepted from the hand stay there; 0 also empties the hand at
    /// once.
    /// `KQObject::dither <name> 0|1` (`potions.md` rule 31: the keep wall
    /// "becomes see-through"): kept for the viewer. STAND-IN (Q144): how a
    /// dithered object is drawn is not described; the viewer draws it half
    /// see-through.
    /// `KQObject::dither <name> <mode>` (`objects.md` "Dithered objects"
    /// rules 1-5, Q144): 0 none, 1 dithered (a screen-door texture), 2
    /// "justTrans" (the colour key only), 3 stored, no change to the look.
    fn dither(&mut self, words: &[String], at: &str) -> String {
        let [_, name, v] = words else {
            self.note(format!("{at}: usage: KQObject::dither <name> 0|1|2; nothing"));
            return "1".into();
        };
        if !self.known.contains(&name.to_ascii_lowercase()) {
            self.note(format!("{at}: KQObject::dither cannot find '{name}'"));
            return "1".into();
        }
        let mode = (number_value(v) as i64).clamp(0, 3) as u8;
        let key = name.to_ascii_lowercase();
        self.dither_overrides.insert(key.clone(), mode);
        if mode == 0 {
            self.dithered.remove(&key);
        } else {
            self.dithered.insert(key, mode);
        }
        let look = match mode {
            0 => "as before (texture loaded again, no colour key)",
            1 => "dithered: about 1 texel in 4 drawn, black not drawn, full brightness",
            2 => "colour key only: black texels not drawn, full brightness",
            _ => "mode 3 stored, the look unchanged",
        };
        self.item_note(format!("{at}: KQObject::dither {name} {mode}: {look} (objects.md \"Dithered objects\", Q144)"));
        "0".into()
    }

    /// `KQObject::changeBmp <obj> <oldBmp> <newBmp>` / `<obj> normal`
    /// (`characters.md` rule 4a): the object's one remembered pair, drawn
    /// by the viewer; `normal` drops it. Unknown object: a console line.
    fn change_bmp(&mut self, words: &[String], at: &str) -> String {
        let (name, pair) = match words {
            [_, name, n] if n.eq_ignore_ascii_case("normal") => (name, None),
            [_, name, old, new] => (name, Some((old.clone(), new.clone()))),
            _ => {
                self.note(format!("{at}: usage: KQObject::changeBmp <obj> <oldBmp> <newBmp> | <obj> normal; nothing"));
                return "1".into();
            }
        };
        let key = name.to_ascii_lowercase();
        if !self.known.contains(&key) || self.deleted.contains(&key) {
            self.note(format!("{at}: KQObject::changeBmp cannot find '{name}' (characters.md rule 4a)"));
            return "1".into();
        }
        let line = match pair {
            Some((old, new)) => {
                let l = format!("{name}: textures first named {old} drawn as {new}");
                self.bmp_swaps.insert(key, vec![(old, new)]);
                l
            }
            None => {
                self.bmp_swaps.remove(&key);
                format!("{name}: normal: its model's own textures again")
            }
        };
        self.item_note(format!("{at}: KQObject::changeBmp {line} (characters.md rule 4a)"));
        "0".into()
    }

    /// The seven cross-world flags known to `getConnorFlag` /
    /// `setConnorFlag` (`script-commands.md` rule 10).
    pub const CONNOR_FLAGS: [&str; 7] = [
        "BeenToCastle",
        "MetGirlInDC",
        "SageGnomeEarnedTeleport",
        "SawSwampVision",
        "KnowAboutFeather",
        "InTemple4",
        "UsedElevator",
    ];

    /// `setConnorFlag <flag> 0|1`: every flag is kept on Connor
    /// (`world-change.md` rule 17); only `InTemple4` changes a rule
    /// (`potions.md` rule 19, `temple4/kq/archon.cs`).
    fn set_connor_flag(&mut self, words: &[String], at: &str) -> String {
        let (Some(flag), Some(v)) = (words.get(1), words.get(2).filter(|v| looks_like_number(v))) else {
            self.note(format!("{at}: usage: setConnorFlag <flag> 0|1; nothing"));
            return "1".into();
        };
        let key = Self::CONNOR_FLAGS
            .iter()
            .find(|k| k.eq_ignore_ascii_case(flag))
            .map(|&s| s.to_string())
            .or_else(|| self.connor_flags.keys().find(|k| k.eq_ignore_ascii_case(flag)).cloned())
            .unwrap_or_else(|| flag.clone());
        let on = number_value(v) != 0.0;
        self.connor_flags.insert(key.clone(), on);
        if key.eq_ignore_ascii_case("SageGnomeEarnedTeleport") {
            self.map_marks.sage_gnome = on;
        }
        if !key.eq_ignore_ascii_case("InTemple4") {
            self.note(format!("{at}: setConnorFlag {key} {v}: kept on Connor (world-change.md rule 17)"));
            return "0".into();
        }
        self.connor_in_temple4 = on;
        self.item_note(format!("{at}: setConnorFlag InTemple4 {}: the shield gives half its raise per hit, at most 85 (potions.md rule 19)", u8::from(self.connor_in_temple4)));
        "0".into()
    }

    /// `getConnorFlag <flagName>` (`script-commands.md` rule 10): exact 2
    /// words (else error + `"0"`), case-insensitive match across the seven
    /// Connor flags; `"1"` if set, `"0"` if clear or unknown.
    fn get_connor_flag(&mut self, words: &[String], at: &str) -> String {
        let [_, flag] = words else {
            self.note(format!("{at}: ERROR getConnorFlag: expected 2 words (getConnorFlag <flagName>); 0"));
            return "0".into();
        };
        let Some(&canon) = Self::CONNOR_FLAGS.iter().find(|k| k.eq_ignore_ascii_case(flag)) else {
            self.note(format!("{at}: ERROR getConnorFlag: unknown flag '{flag}'; 0"));
            return "0".into();
        };
        let set = self.connor_flags.iter().find(|(k, _)| k.eq_ignore_ascii_case(canon)).is_some_and(|(_, &v)| v)
            || (canon.eq_ignore_ascii_case("SageGnomeEarnedTeleport") && self.map_marks.sage_gnome);
        let r = u8::from(set);
        self.note(format!("{at}: getConnorFlag {canon}: {r} (script-commands.md rule 10)"));
        r.to_string()
    }

    /// `mouseAction <time> <x> <y> <click>` (`script-commands.md` rule 12):
    /// exact 5 words; never moves the OS pointer ("Do not reproduce"), and
    /// hides the top bar when `y > 60` (`Daventry/ax.cs`: `0 0 480 0`).
    fn mouse_action(&mut self, words: &[String], at: &str) -> String {
        let [_, time, x, y, click] = words else {
            self.note(format!("{at}: usage: mouseAction <time> <x> <y> <click>; nothing"));
            return "0".into();
        };
        let y_val = number_value(y);
        let slide = if y_val > 60.0 {
            self.gui_orders.push(GuiOrder::Set { group: crate::panels::Group::Top, on: false, at: at.to_string() });
            "; top bar slides away (y > 60)"
        } else {
            ""
        };
        self.note(format!("{at}: mouseAction {time} {x} {y} {click}: OS pointer not moved (Do not reproduce){slide} (script-commands.md rule 12)"));
        "0".into()
    }

    /// `KQGame::selectScreen <id>` (`interface.md` rule 3a): logs UI screen switch `0`..`8`.
    fn select_screen(&mut self, words: &[String], at: &str) -> String {
        const SCREENS: [&str; 9] = ["Main Menu", "Game Play", "Options", "Loading", "Graphics", "Load Game", "Save Game", "Key Remap", "Credits"];
        match words {
            [_, id] if looks_like_number(id) => {
                let n = number_value(id).trunc() as i64;
                let what = usize::try_from(n).ok().and_then(|i| SCREENS.get(i)).copied().unwrap_or("out of range (ignored)");
                self.note(format!("{at}: KQGame::selectScreen {n}: {what} (interface.md rule 3a)"));
            }
            _ => self.note(format!("{at}: usage: KQGame::selectScreen <id>; nothing")),
        }
        "0".into()
    }

    /// `playMovie <filename>` (`submenus.md` rule 27, script-queued movie with `allowSkip = false`).
    fn play_movie_cmd(&mut self, words: &[String], at: &str) -> String {
        let Some(file) = words.get(1).map(|s| s.trim()).filter(|s| !s.is_empty()) else {
            self.note(format!("{at}: playMovie without a filename; ignored"));
            return "0".into();
        };
        self.movie_requests.push((file.to_string(), false));
        self.note(format!("{at}: playMovie {file} (allowSkip=false; submenus.md rule 27)"));
        "1".into()
    }

    /// `playAvi <filename>` (`script-commands.md` rule 12g, Batch 6): plays
    /// `<game>/<filename>` through the same movie player with `allowSkip = false`.
    fn play_avi_cmd(&mut self, words: &[String], at: &str) -> String {
        if words.len() != 2 || words[1].trim().is_empty() {
            self.note(format!("{at}: usage:  playAvi filename"));
            return "0".into();
        }
        let file = words[1].trim();
        self.movie_requests.push((file.to_string(), false));
        self.note(format!("{at}: playAvi {file} (allowSkip=false; script-commands.md rule 12g)"));
        "1".into()
    }

    /// `KQObject::setGroupsActive3D <object> <flags>` / `setGroupsActive3DFar`
    /// (`script-commands.md` rule 12f, Batch 6).
    fn set_groups_active_cmd(&mut self, words: &[String], far: bool, at: &str) -> String {
        let [_, name, raw_flags] = words else {
            self.note(format!("{at}: usage: {} <object> <flags>; nothing", words[0]));
            return "0".into();
        };
        let flags = number_value(raw_flags) as i64 as u32;
        let key = name.to_ascii_lowercase();
        if far {
            self.groups_far_overrides.insert(key, flags);
        } else {
            self.groups_near_overrides.insert(key, flags);
        }
        self.note(format!(
            "{at}: {} {name} {flags} (0x{flags:x}): live active groups updated (script-commands.md rule 12f)",
            words[0]
        ));
        self.requests.push(Request::SetGroupsActive3D {
            name: name.clone(),
            far,
            flags,
            at: at.to_string(),
        });
        "0".into()
    }

    /// `allowShadows <0|1>` (`characters.md` rule 36): world-wide shadow toggle.
    fn allow_shadows_cmd(&mut self, words: &[String], at: &str) -> String {
        let Some(v) = words.get(1).filter(|w| looks_like_number(w)) else {
            self.note(format!("{at}: usage: allowShadows <0|1>; nothing"));
            return "0".into();
        };
        let allow = number_value(v) != 0.0;
        self.allow_shadows = allow;
        self.note(format!(
            "{at}: allowShadows {}: world shadows {} (characters.md rule 36)",
            u8::from(allow),
            if allow { "on" } else { "off" }
        ));
        self.requests.push(Request::AllowShadows { allow, at: at.to_string() });
        "0".into()
    }

    /// `useAlternateLightmap <interiorName> <0|1>` (`object-lighting.md` rule 12,
    /// `script-commands.md` rule 12e): switches a `KQInterior` between its normal
    /// `.dil` lightmap and its `althwLightmapName`.
    fn use_alternate_lightmap(&mut self, words: &[String], at: &str) -> String {
        let [_, name, flag] = words else {
            self.note(format!("{at}: usage: useAlternateLightmap <object> <0|1>; nothing"));
            return "0".into();
        };
        if !self.is_gone(name) {
            if let Some(canonical) = self
                .buildings
                .iter()
                .find(|b| b.name.eq_ignore_ascii_case(name))
                .map(|b| b.name.clone())
            {
                let alt = number_value(flag) != 0.0;
                self.alt_lightmaps.insert(canonical.to_ascii_lowercase(), alt);
                self.requests.push(Request::UseAlternateLightmap {
                    name: canonical.clone(),
                    alt,
                    at: at.to_string(),
                });
                self.note(format!(
                    "{at}: useAlternateLightmap {canonical} {} (object-lighting.md rule 12)",
                    u8::from(alt)
                ));
                return "0".into();
            }
            if self.known.contains(&name.to_ascii_lowercase()) {
                self.note(format!(
                    "{at}: useAlternateLightmap {name} {flag}: not a KQInterior; ignored (script-commands.md rule 12e)"
                ));
                return "0".into();
            }
        }
        self.note(format!("{at}: useAlternateLightmap: Could not find object {name}"));
        "0".into()
    }

    /// `doPopup <textNumber>` (`interface.md` rule 53): schedules a help popup from `500.MSG`
    /// after 1.5 game seconds.
    fn do_popup(&mut self, words: &[String], at: &str) -> String {
        let Some(v) = words.get(1).filter(|w| looks_like_number(w)) else {
            self.note(format!("{at}: usage: doPopup <textNumber>; nothing"));
            return "0".into();
        };
        let n = number_value(v);
        if n < 0.0 || !n.is_finite() {
            self.note(format!("{at}: doPopup {v}: negative/invalid number; nothing"));
            return "0".into();
        }
        let num = n as u32;
        let now = self.now();
        self.help.queue(num, now, crate::help::DELAY_SECS, at);
        self.note(format!(
            "{at}: doPopup {num} queued in {:.1} s at t={:.2} (interface.md rule 53)",
            crate::help::DELAY_SECS,
            now + crate::help::DELAY_SECS,
        ));
        "0".into()
    }

    /// `notStartingHelp <0|1|2>` (`interface.md` rule 55): beginner-help mode toggle.
    fn not_starting_help_cmd(&mut self, words: &[String], at: &str) -> String {
        let Some(v) = words.get(1).filter(|w| looks_like_number(w)) else {
            self.note(format!("{at}: usage: notStartingHelp <0|1|2>; nothing"));
            return "0".into();
        };
        let mode = (number_value(v).max(0.0) as u32).min(2) as u8;
        self.help.set_not_starting_help(mode);
        self.note(format!("{at}: notStartingHelp {mode} (interface.md rule 55)"));
        "0".into()
    }

    /// `stopHelp` (`interface.md` rule 58): sets all 7 built-in tip bits (`0x7f`).
    fn stop_help_cmd(&mut self, at: &str) -> String {
        self.help.stop_help();
        self.note(format!("{at}: stopHelp -> tip_bits={:#x} (interface.md rule 58)", self.help.tip_bits));
        "0".into()
    }

    fn gold_coin_persists(&mut self, words: &[String], at: &str) -> String {
        let Some(v) = words.get(1).filter(|v| looks_like_number(v)) else {
            self.note(format!("{at}: usage: goldCoinPersists 0|1; nothing"));
            return "1".into();
        };
        self.gold_persists = number_value(v) != 0.0;
        let hand = if self.gold_persists {
            String::new()
        } else {
            match self.hand.take() {
                Some(h) => format!("; the hand ({h}) emptied, the play pointer back"),
                None => "; the hand was empty".into(),
            }
        };
        self.item_note(format!("{at}: goldCoinPersists {}{hand} (inventory.md rule 12)", u8::from(self.gold_persists)));
        "0".into()
    }

    /// `setLowerGui`, `setUpperGui`, `setMapGui` 0|1 and `getGuiStatus`
    /// (`interface.md` rule 15, M4 4c-2): orders for the panels, carried
    /// out by the caller.
    fn gui_command(&mut self, words: &[String], at: &str) -> String {
        use crate::panels::Group;
        let group = match words[0].as_str() {
            "setLowerGui" => Group::Bottom,
            "setUpperGui" => Group::Top,
            "setMapGui" => Group::Map,
            _ => {
                self.note(format!("{at}: getGuiStatus: the panels' groups are written to gui.log"));
                self.gui_orders.push(GuiOrder::Status { at: at.to_string() });
                return "0".into();
            }
        };
        let Some(v) = words.get(1).filter(|v| looks_like_number(v)) else {
            self.note(format!("{at}: usage: {} 0|1; nothing", words[0]));
            return "1".into();
        };
        let on = number_value(v) != 0.0;
        self.note(format!("{at}: {} {}: the {} {} (interface.md rule 15)", words[0], v, group.name(), if on { "slides in" } else { "slides out" }));
        self.gui_orders.push(GuiOrder::Set { group, on, at: at.to_string() });
        "0".into()
    }

    /// `handsOff 1|0`: not in any note (Q89 a). Stand-in: the player's
    /// movement keys, Jump and clicks are ignored while on.
    pub(super) fn hands_off(&mut self, words: &[String], at: &str) -> String {
        let on = words.get(1).is_some_and(|v| looks_like_number(v) && number_value(v) != 0.0);
        // N, the "number of dropable frames" (rule 21): logged only.
        let frames = words.get(2).filter(|_| on).map_or(String::new(), |n| format!("; at most ({n} + 1) / 15 s of game time per drawn frame (logged only)"));
        self.note(format!(
            "{at}: handsOff {}: the player's keys, mouse look and clicks {} (anim-scripts.md rules 21-22){frames}",
            if on { 1 } else { 0 },
            if on { "ignored" } else { "work again; held movement keys sent again" }
        ));
        self.requests.push(Request::HandsOff { on, at: at.to_string() });
        "0".into()
    }

    /// `KQObject::getLoc <name>` / `getLoc <name>` while playing
    /// (`objects.md` "Script variables, getLoc and move" rule 1): its
    /// current position and turn into `$KQObject::loc` (`x y z dirX dirY
    /// dirZ`) and `$KQObject::locOnly` (`x y z`). Objects, animated objects
    /// and characters, chests and doors; Connor by his position (his turn:
    /// 0 0 0, **ours**). Unknown: 1, the variables unchanged.
    fn get_loc(&mut self, words: &[String], at: &str) -> String {
        let Some(who) = words.get(1) else {
            self.note(format!("{at}: getLoc without a name; nothing"));
            return "1".into();
        };
        if who.eq_ignore_ascii_case("KQCamera") {
            let Some(pos) = self.camera_at else {
                self.note(format!("{at}: getLoc {who}: no camera position; variables unchanged"));
                return "1".into();
            };
            let a = self.camera_angles;
            let f = |v: &[f32]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(" ");
            let only = f(&pos);
            self.vars_out.push(("KQObject::loc".into(), format!("{only} {}", f(&a))));
            self.vars_out.push(("KQObject::locOnly".into(), only.clone()));
            self.note(format!("{at}: getLoc {who}: {only} (turn {:.3} {:.3} {:.3})", a[0], a[1], a[2]));
            return "0".into();
        }
        let Some(b) = self.place_of(who) else {
            self.note(format!("{at}: getLoc {who}: no such object; variables unchanged"));
            return "1".into();
        };
        let a = angles_of(&b.rotation);
        let f = |v: &[f32]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(" ");
        let only = f(&b.position);
        self.vars_out.push(("KQObject::loc".into(), format!("{only} {}", f(&a))));
        self.vars_out.push(("KQObject::locOnly".into(), only.clone()));
        self.note(format!("{at}: getLoc {who}: {only} (turn {:.3} {:.3} {:.3})", a[0], a[1], a[2]));
        "0".into()
    }

    /// `checkDistance` (`anim-scripts.md` rule 31): `<obj1> <obj2> <max>`,
    /// `<obj1> <x> <y> <z> <max>` or `<x> <y> <z> <x2> <y2> <z2> <max>`.
    /// Straight 3D distance between the positions (Connor: his feet; an
    /// object: where it stands now); 1 when at most `max`, else 0. An
    /// unknown name or a wrong number of words: an error line and 0.
    fn check_distance(&mut self, words: &[String], at: &str) -> String {
        let point = |a: &Self, w: &[String]| -> Result<[f32; 3], String> {
            match w {
                [name] => a.place_of(name).map(|b| b.position).ok_or_else(|| format!("can't find '{name}'")),
                [x, y, z] => Ok([x, y, z].map(|v| number_value(v) as f32)),
                _ => unreachable!(),
            }
        };
        let args = &words[1..];
        let (one, two, max) = match args.len() {
            3 => (&args[0..1], &args[1..2], &args[2]),
            5 => (&args[0..1], &args[1..4], &args[4]),
            7 => (&args[0..3], &args[3..6], &args[6]),
            _ => {
                self.note(format!("{at}: ERROR usage: checkDistance <obj1> <obj2> <maxDist> | <obj1> <x> <y> <z> <maxDist> | <x> <y> <z> <x2> <y2> <z2> <maxDist>: '{}'; 0 (anim-scripts.md rule 31)", words.join(" ")));
                return "0".into();
            }
        };
        let (a, b) = match (point(self, one), point(self, two)) {
            (Ok(a), Ok(b)) => (a, b),
            (Err(e), _) | (_, Err(e)) => {
                self.note(format!("{at}: ERROR checkDistance: {e}; 0 (anim-scripts.md rule 31)"));
                return "0".into();
            }
        };
        let max = number_value(max) as f32;
        let d = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
        let within = d <= max;
        self.note(format!(
            "{at}: checkDistance {} ({:.0}, {:.0}, {:.0}) to {} ({:.0}, {:.0}, {:.0}): {d:.0} {} {max:.0}: {} (anim-scripts.md rule 31)",
            one.join(" "), a[0], a[1], a[2], two.join(" "), b[0], b[1], b[2],
            if within { "<=" } else { ">" }, u8::from(within)
        ));
        u8::from(within).to_string()
    }

    /// `KQObject::tossItems <object> <offsetZ> <type1,type2,...>`
    /// (`items.md` rule 12; M5 5d-5): one item (quantity 1) per listed type
    /// (`INVITEM_` optional), thrown from the object's place raised by
    /// `offsetZ`, each with its own flight and tumble (`thrown-items.md`). An
    /// object that doesn't exist: an error line, nothing made.
    fn toss_items(&mut self, words: &[String], at: &str) -> String {
        let (Some(who), Some(dz), Some(list)) = (words.get(1), words.get(2), words.get(3)) else {
            self.note(format!("{at}: usage: KQObject::tossItems <object> <offsetZ> <type1,type2,...>: '{}'", words.join(" ")));
            return "1".into();
        };
        let Some(b) = self.place_of(who) else {
            self.note(format!("{at}: ERROR tossItems: no object '{who}'; nothing made (items.md rule 12)"));
            return "1".into();
        };
        let from = [b.position[0], b.position[1], b.position[2] + number_value(dz) as f32];
        let lines: Vec<String> = list.split(',').map(str::trim).filter(|t| !t.is_empty()).map(|t| self.toss(t, 1, from)).collect();
        self.item_note(format!("{at}: tossItems {who} {dz}: {} (items.md rule 12)", lines.join("; ")));
        "0".into()
    }

    /// Where an object stands, for `getLoc` and `tossItems`.
    pub fn place_of(&self, who: &str) -> Option<Placement> {
        if who.eq_ignore_ascii_case("KQCamera") {
            return self.camera_at.map(Placement::at);
        }
        if let Some((bolt_name, pos)) = &self.dead_bolt_pos {
            if bolt_name.eq_ignore_ascii_case(who) {
                return Some(Placement::at(*pos));
            }
        }
        if let Some(i) = self.object_index(who) {
            Some(self.objects[i].player.base)
        } else if let Some(i) = self.anim_index(who) {
            Some(self.anims[i].player.base)
        } else if let Some(i) = self.chest_index(who) {
            Some(self.chests[i].chest.player.base)
        } else if let Some(i) = self.door_index(who) {
            Some(self.doors[i].door.player.base)
        } else if who.eq_ignore_ascii_case("Connor") {
            self.connor_at.map(|p| Placement { rotation: kq8_data::objects::rotation([0.0, 0.0, self.connor_heading]), position: p })
        } else if let Some(i) = self.river_control_index(who) {
            (!self.river_controls[i].gone).then_some(self.river_controls[i].placement)
        } else if let Some(h) = self.hazers.iter().find(|h| !h.gone && h.name.eq_ignore_ascii_case(who)) {
            Some(Placement::at(h.position))
        } else if let Some(t) = self.traps.iter().find(|t| !t.gone && t.settings.name.eq_ignore_ascii_case(who)) {
            Some(Placement::at(t.settings.position))
        } else if let Some(p) = self.items.get(who).and_then(|o| o.placement()) {
            Some(p)
        } else {
            // A box object (a barrel; M5 5c fix 5), or a pushed non-clickable box (`girlbx.02`),
            // or an object deleted earlier in this same event (`clicking.md` rule 22).
            self.clickables
                .iter()
                .find(|c| !c.gone && c.name.eq_ignore_ascii_case(who))
                .map(|c| c.placement)
                .or_else(|| self.pushed_places.get(&who.to_ascii_lowercase()).copied())
                .or_else(|| self.deleted_this_event_places.get(&who.to_ascii_lowercase()).copied())
        }
    }

    /// `move <who> <flags> x y z [rx ry rz]` (`objects.md` "(d)"): set
    /// directly, without collision passes. Doors, chests, scripted and
    /// animated objects are moved here; Connor, the camera and plain
    /// placed objects by the caller (a request). Flags above 3: not moved.
    pub(super) fn move_command(&mut self, words: &[String], at: &str) -> String {
        let (who, flags, position, turn) = match kq8_data::world_script::parse_move(&words[1..]) {
            Ok(m) => m,
            Err(e) => {
                self.note(format!("{at}: move: {e}: '{}'", words.join(" ")));
                return "1".into();
            }
        };
        if flags > 3 {
            self.note(format!("{at}: move {who}: flags {flags} unknown; not moved"));
            return "1".into();
        }
        let mut moved_anim = None;
        let base = if let Some(i) = self.object_index(&who) {
            Some(&mut self.objects[i].player.base)
        } else if let Some(i) = self.anim_index(&who) {
            moved_anim = Some(i);
            Some(&mut self.anims[i].player.base)
        } else if let Some(i) = self.chest_index(&who) {
            Some(&mut self.chests[i].chest.player.base)
        } else if let Some(i) = self.door_index(&who) {
            Some(&mut self.doors[i].door.player.base)
        } else {
            None
        };
        if let Some(base) = base {
            let old = base.position;
            let (new, note) = moved_placement(*base, flags, position, turn);
            *base = new;
            self.note(format!(
                "{at}: move {who} {flags}: ({:.0}, {:.0}, {:.0}) -> ({:.0}, {:.0}, {:.0}){}",
                old[0],
                old[1],
                old[2],
                new.position[0],
                new.position[1],
                new.position[2],
                note.map_or(String::new(), |n| format!("; {n}"))
            ));
            let is_boulder = if let Some(i) = moved_anim {
                if let Some(c) = self.anims[i].character.as_deref_mut() {
                    c.walk.step = [0.0; 3];
                }
                if self.anims[i].character.as_deref().is_some_and(|c| c.mandragore_tree.is_some()) {
                    self.sync_mandragore_roots(i);
                }
                if new.position != old {
                    if let Some(b) = self.anims[i].boulder.as_mut() {
                        b.prev_pos = new.position;
                    }
                }
                self.anims[i].boulder.is_some()
            } else {
                false
            };
            if let Some(c) = self.clickables.iter_mut().find(|c| !c.gone && c.name.eq_ignore_ascii_case(&who)) {
                c.placement = new;
            }
            if is_boulder && new.position != old {
                self.requests.push(Request::Move { who, flags, position, turn, at: at.to_string() });
            }
            return "0".into();
        }
        if let Some(i) = self.hazers.iter().position(|h| !h.gone && h.name.eq_ignore_ascii_case(&who)) {
            let old = self.hazers[i].position;
            let (new, note) = moved_placement(Placement::at(old), flags, position, turn);
            self.hazers[i].position = new.position;
            self.note(format!(
                "{at}: move {who} {flags}: hazer ({:.0}, {:.0}, {:.0}) -> ({:.0}, {:.0}, {:.0}){}",
                old[0],
                old[1],
                old[2],
                new.position[0],
                new.position[1],
                new.position[2],
                note.map_or(String::new(), |n| format!("; {n}"))
            ));
            if let Some(c) = self.connor_at {
                self.hazers_check(c, "KQHazer moved");
            }
            return "0".into();
        }
        if let Some(i) = self.trap_index(&who) {
            let old = Placement { rotation: self.traps[i].settings.rotation, position: self.traps[i].settings.position };
            let (new, note) = moved_placement(old, flags, position, turn);
            self.traps[i].settings.position = new.position;
            self.traps[i].settings.rotation = new.rotation;
            self.note(format!(
                "{at}: move {who} {flags}: trap ({:.0}, {:.0}, {:.0}) -> ({:.0}, {:.0}, {:.0}){}",
                old.position[0],
                old.position[1],
                old.position[2],
                new.position[0],
                new.position[1],
                new.position[2],
                note.map_or(String::new(), |n| format!("; {n}"))
            ));
            return "0".into();
        }
        let known = who.eq_ignore_ascii_case("Connor") || who.eq_ignore_ascii_case("KQCamera") || self.known.contains(&who.to_ascii_lowercase());
        if !known {
            self.note(format!("{at}: move: unknown object '{who}'; not moved"));
            return "1".into();
        }
        // A box object (a barrel, a script's copy such as Dead City's
        // `paddle2`): its click box moves here; its drawing and collider
        // in the viewer.
        let click_box = match self.clickables.iter_mut().find(|c| !c.gone && c.name.eq_ignore_ascii_case(&who)) {
            Some(c) => {
                c.placement = moved_placement(c.placement, flags, position, turn).0;
                let p = c.placement.position;
                if let Some((_, _, mover)) = self.still_movers.iter_mut().find(|(n, _, _)| n.eq_ignore_ascii_case(&who)) {
                    mover.position = p;
                    mover.fall_timer = 0.0;
                }
                format!("; its click box now at ({:.0}, {:.0}, {:.0})", p[0], p[1], p[2])
            }
            None => String::new(),
        };
        if who.eq_ignore_ascii_case("KQCamera") {
            let old_pos = self.camera_at.unwrap_or([0.0; 3]);
            self.camera_at = Some(if flags & 1 != 0 {
                std::array::from_fn(|k| old_pos[k] + position[k])
            } else {
                position
            });
            let old_ang = self.camera_angles;
            self.camera_angles = if flags & 2 != 0 {
                std::array::from_fn(|k| old_ang[k] + turn[k])
            } else {
                turn
            };
        }
        self.note(format!("{at}: move {who} {flags} {position:?} {turn:?}: handed to the viewer{click_box}"));
        self.requests.push(Request::Move { who, flags, position, turn, at: at.to_string() });
        "0".into()
    }

    /// `tileExit <0|1>` and `deadHallTeleport <from> <to>`
    /// (`tile-puzzle.md` rules 21, 22): handed to the caller, which has
    /// Connor's tile state, the buildings and the camera. The usage lines
    /// are the original's.
    fn tile_command(&mut self, words: &[String], at: &str) -> String {
        match words {
            [w, flag] if w == "tileExit" => {
                let can_exit = number_value(flag) != 0.0;
                self.note(format!("{at}: tileExit {}: handed to Connor's tile state (rule 21)", u8::from(can_exit)));
                self.requests.push(Request::TileExit { can_exit, at: at.to_string() });
            }
            [w, ..] if w == "tileExit" => self.note(format!("{at}: usage:  tileExit <1 = can exit | 0 = cannot exit>")),
            [_, from, to] => {
                self.note(format!("{at}: deadHallTeleport {from} {to}: handed to the viewer (rule 22)"));
                self.requests.push(Request::HallTeleport { from: from.clone(), to: to.clone(), at: at.to_string() });
            }
            _ => self.note(format!("{at}: usage:  DeadHallTeleport fromHallName toHallName")),
        }
        "0".into()
    }

    /// `KQMonster::setReactPercent <who> <p>` and `KQMonster::setSpecialReact
    /// <who> <movement> <p>` (`fighting.md` rule 23, batch 2): `-1` puts
    /// the normal percent back to the default (0.9, Connor 0.5); `none` or
    /// `null` clears the special react and needs no percent (the tower's
    /// `Off` gives none). Other short lines are refused (Do not reproduce:
    /// the original reads past the end).
    fn react_command(&mut self, words: &[String], at: &str) -> String {
        let special = words[0] == "KQMonster::setSpecialReact";
        let clears = special && words.get(2).is_some_and(|m| m.eq_ignore_ascii_case("none") || m.eq_ignore_ascii_case("null"));
        let need = if special { 4 } else { 3 };
        if !clears && (words.len() < need || !looks_like_number(&words[need - 1])) {
            self.note(format!("{at}: usage: {} <name> {}<percent>; nothing (fighting.md rule 23)", words[0], if special { "<movement> " } else { "" }));
            return "1".into();
        }
        let who = words[1].clone();
        let p = if clears { 0. } else { number_value(&words[need - 1]) as f32 };
        let movement = (special && !clears).then(|| words[2].clone());
        let shown = |v: Option<f32>, default: f32| v.map_or(format!("default {default}"), |v| v.to_string());
        let line = if who.eq_ignore_ascii_case(CONNOR) {
            if special {
                self.connor_react.1 = movement.clone().map(|m| (m, p));
                format!("Connor's special react now {:?}", self.connor_react.1)
            } else {
                self.connor_react.0 = (p != -1.0).then_some(p);
                format!("Connor's normalReactPercent now {}", shown(self.connor_react.0, crate::fight::CONNOR_REACT_PERCENT))
            }
        } else {
            let Some(f) = self.character_index(&who).and_then(|i| self.anims[i].character.as_mut()).and_then(|c| c.fight.as_mut()) else {
                self.note(format!("{at}: {} {who}: not a fighting character; nothing", words[0]));
                return "1".into();
            };
            if special {
                f.settings.special_react_anim = movement.clone();
                f.settings.special_react_percent = movement.is_some().then_some(p);
                format!("{who}'s special react now {:?} {:?}", f.settings.special_react_anim, f.settings.special_react_percent)
            } else {
                f.settings.normal_react_percent = (p != -1.0).then_some(p);
                format!("{who}'s normalReactPercent now {}", shown(f.settings.normal_react_percent, crate::fight::REACT_PERCENT))
            }
        };
        self.fight_note(&who, format!("{at}: {}: {line} (fighting.md rule 23)", words.join(" ")));
        "0".into()
    }

    /// `KQConner::setRequiredWeaponMode <mode> [script]` (`ranged-weapons.md`
    /// rule 9, batch 2): a mode other than -1 that differs from his own is
    /// swapped to at once (as `setDoMode`); the mode is remembered. The
    /// script for a later wrong swap is kept and logged only (its swap-back
    /// was not traced; the data never names one).
    fn required_weapon_mode_command(&mut self, words: &[String], at: &str) -> String {
        let Some(mode) = words.get(1).and_then(|w| w.parse::<i64>().ok()) else {
            self.note(format!("{at}: usage: KQConner::setRequiredWeaponMode <mode> [script]; nothing"));
            return "1".into();
        };
        let script = words.get(2).cloned();
        let swap = match crate::weapons::WeaponMode::from_number(mode) {
            Some(m) if m != self.weapon_mode => {
                self.ask_weapon(crate::weapons::Ask::Script(m, None), &format!("{at}: setRequiredWeaponMode"));
                format!("swaps to {m:?} at once (as setDoMode)")
            }
            _ => "no swap".to_string(),
        };
        self.required_weapon_mode = (mode, script.clone());
        let script = script.map_or(String::new(), |s| format!("; script {s} for a wrong swap kept, not run (its swap-back not traced)"));
        self.note(format!("{at}: KQConner::setRequiredWeaponMode {mode}: {swap}; required mode {mode}{script} (ranged-weapons.md rule 9)"));
        "0".into()
    }

    /// `invClick <itemType> <N> <V> <C> <S>` (`inventory.md` rule 10, batch
    /// 2): the item's right-click message numbers, each kept 0-255. Do not
    /// reproduce: the original always changes `INVITEM_Feather`; ours looks
    /// the item up by name.
    fn inv_click(&mut self, words: &[String], at: &str) -> String {
        let numbers: Vec<i64> = words.iter().skip(2).filter_map(|w| w.parse::<i64>().ok()).collect();
        let (Some(kind), &[n, v, c, s]) = (words.get(1), &numbers[..]) else {
            self.note(format!("{at}: usage: invClick <itemType> <noun> <verb> <condition> <sequence>; nothing"));
            return "1".into();
        };
        let message = [n, v, c, s].iter().map(|x| (x & 0xFF).to_string()).collect::<Vec<_>>().join(" ");
        match self.items.types.types.iter_mut().find(|t| t.name.eq_ignore_ascii_case(kind)) {
            Some(t) => {
                let was = std::mem::replace(&mut t.message, message.clone());
                self.item_note(format!("{at}: invClick {kind}: right-click message '{was}' -> '{message}' (inventory.md rule 10)"));
                "0".into()
            }
            None => {
                self.note(format!("{at}: invClick: no item type {kind}; nothing"));
                "1".into()
            }
        }
    }

    /// `KQObject::lightOnFire <obj> <0|1>` (`object-lighting.md` rule 37,
    /// `water.md` "Liquid damage" rule 4): sets or clears the group bit
    /// 0x1000 ("on fire", treated as poison + fire `0x240` for liquid damage).
    fn light_on_fire(&mut self, words: &[String], at: &str) -> String {
        let (Some(who), Some(v)) = (words.get(1), words.get(2)) else {
            self.note(format!("{at}: usage: KQObject::lightOnFire <object> <0|1>; nothing"));
            return "1".into();
        };
        let on = number_value(v) != 0.0;
        let key = who.to_ascii_lowercase();
        if on {
            self.on_fire.insert(key);
        } else {
            self.on_fire.remove(&key);
        }
        self.note(format!("{at}: KQObject::lightOnFire {who} {}: group bit 0x1000 {} (water.md \"Liquid damage\" rule 4: counts as poison + fire 0x240)", u8::from(on), if on { "set" } else { "cleared" }));
        "0".into()
    }

    /// `KQCamera::setCamRelConner <dist> <zDir>` and `KQCamera::setCamRelObj
    /// <obj> <dist> <zDir>` (`camera.md`, `Q219`): the camera does not move;
    /// base direction for angle 0 is `+Y` `(0, 1, 0)`. Heading is extracted
    /// from the object's 3×3 rotation matrix by transforming `(0, 1, 0)` to
    /// `(fx, fy, fz)` and taking `atan2(-fx, fy)`. Combined angle
    /// `a = heading + zDir` gives offset `(-dist * sin(a), +dist * cos(a), 0)`
    /// into `$KQCamera::newLoc` and the object's exact position into
    /// `$KQCamera::pointAt`, each formatted as `"x y z"`.
    fn cam_rel(&mut self, words: &[String], at: &str) -> String {
        let obj = words[0] == "KQCamera::setCamRelObj";
        let rest = &words[1 + usize::from(obj)..];
        let (Some(dist), Some(dir)) = (rest.first().filter(|w| looks_like_number(w)), rest.get(1).filter(|w| looks_like_number(w))) else {
            self.note(format!("{at}: usage: {} {}<dist> <zDir>; nothing", words[0], if obj { "<object> " } else { "" }));
            return "1".into();
        };
        let place = if obj { self.place_of(&words[1]) } else { self.place_of(CONNOR) };
        let Some(place) = place else {
            self.note(format!("{at}: {}: can't find {}; nothing", words[0], if obj { words[1].as_str() } else { CONNOR }));
            return "1".into();
        };
        let p = place.position;
        let heading = if obj { (-place.rotation[1][0]).atan2(place.rotation[1][1]) } else { self.connor_heading };
        let a = heading + number_value(dir) as f32;
        let d = number_value(dist) as f32;
        let new = [p[0] - d * a.sin(), p[1] + d * a.cos(), p[2]];
        let text = |v: [f32; 3]| format!("{:.0} {:.0} {:.0}", v[0], v[1], v[2]);
        self.vars_out.push(("KQCamera::newLoc".into(), text(new)));
        self.vars_out.push(("KQCamera::pointAt".into(), text(p)));
        self.note(format!("{at}: {}: heading {heading:.3} + {}: newLoc ({}), pointAt ({}); the camera does not move (camera.md, Q219)", words.join(" "), number_value(dir), text(new), text(p)));
        "0".into()
    }

    /// `KQMonster::walkSlope <name> <degrees>` (`character-movement.md`,
    /// Do not reproduce: degrees converted properly, 90 = every surface).
    /// Kept on the character; our characters' mover has no slope limit
    /// yet, so nothing changes in play.
    fn walk_slope(&mut self, words: &[String], at: &str) -> String {
        let (Some(who), Some(deg)) = (words.get(1), words.get(2).filter(|w| looks_like_number(w))) else {
            self.note(format!("{at}: usage: KQMonster::walkSlope <name> <degrees>; nothing"));
            return "1".into();
        };
        let Some(i) = self.character_index(who) else {
            self.note(format!("{at}: KQMonster::walkSlope {who}: not a character; nothing"));
            return "1".into();
        };
        let deg = number_value(deg) as f32;
        let limit = if deg >= 90.0 { -1.0 } else { deg.to_radians().cos() };
        self.anims[i].character.as_mut().unwrap().walk_slope = Some(limit);
        let name = self.anims[i].player.name.clone();
        self.character_note(&name, format!("{at}: KQMonster::walkSlope {deg}: walkable when the surface faces up more than {limit:.3} (90 = everything); kept, our characters' mover has no slope limit yet"));
        "0".into()
    }

    /// `KQMonster::setState <who> <state> [list]`: Connor's Special state
    /// is handed to the caller (`anim-scripts.md` rule 16); other states
    /// and other characters are later milestones (logged only, `0` as the
    /// stubs).
    pub(super) fn set_state(&mut self, words: &[String], at: &str) -> String {
        match words {
            [_, who, state, items @ ..] if who.eq_ignore_ascii_case("Connor") && state.eq_ignore_ascii_case("special") => {
                // One word in the data; several are joined as more items.
                let items = items.join(",");
                self.note(format!("{at}: KQMonster::setState Connor special {items}: handed to Connor (rule 16)"));
                self.requests.push(Request::ConnorSpecial { items, hold: false, at: at.to_string() });
            }
            [_, who, state, ..] if who.eq_ignore_ascii_case("Connor") && state.eq_ignore_ascii_case("Wait") => {
                self.note(format!("{at}: KQMonster::setState Connor Wait: handed to Connor (characters.md rule 22)"));
                self.requests.push(Request::ConnorWait { at: at.to_string() });
            }
            [_, who, state, rest @ ..] if who.eq_ignore_ascii_case("Connor") && state.eq_ignore_ascii_case("Choice") => {
                // characters.md rules 1-2 (Q155): exactly four words.
                let line = match rest {
                    [list] => match crate::choice::ChoiceList::parse(list) {
                        Ok(list) => {
                            let n = list.points.len();
                            self.requests.push(Request::ConnorChoice { list, at: at.to_string() });
                            format!("handed to Connor ({n} points; characters.md rules 3-5)")
                        }
                        Err(e) => format!("the list can't be read ({e}); nothing"),
                    },
                    _ => "Choice requires string argument; nothing (rule 1)".to_string(),
                };
                self.note(format!("{at}: KQMonster::setState Connor Choice {}: {line}", rest.join(" ")));
            }
            [_, who, state, ..] if who.eq_ignore_ascii_case("Connor") && state.eq_ignore_ascii_case("Tile") => {
                // tile-puzzle.md rule 7 (batch 2, D-4).
                self.note(format!("{at}: KQMonster::setState Connor Tile: handed to Connor (tile-puzzle.md rule 7)"));
                self.requests.push(Request::ConnorTile { at: at.to_string() });
            }
            [_, who, state, ..] if who.eq_ignore_ascii_case("Connor") && state.eq_ignore_ascii_case("Tile2") => {
                // tile-puzzle.md rule 31 (Batch 3 B3-3).
                self.note(format!("{at}: KQMonster::setState Connor Tile2: handed to Connor (tile-puzzle.md rule 31)"));
                self.requests.push(Request::ConnorTile2 { at: at.to_string() });
            }
            [_, who, state, ..] if who.eq_ignore_ascii_case("Connor") && state.eq_ignore_ascii_case("Tile3") => {
                // tile-puzzle.md rule 44 (Batch 5).
                self.note(format!("{at}: KQMonster::setState Connor Tile3: handed to Connor (tile-puzzle.md rule 44)"));
                self.requests.push(Request::ConnorTile3 { at: at.to_string() });
            }
            [_, who, state, ..] if who.eq_ignore_ascii_case("Connor") && state.eq_ignore_ascii_case("ThrowRock") => {
                // ranged-weapons.md 8a-8b (U-9c): toward the aim the rock
                // click kept (rockme.cs runs inside that click).
                let aim = self.rock_aim.take();
                self.note(format!("{at}: KQMonster::setState Connor ThrowRock: handed to Connor, aim {} (ranged-weapons.md 8b)", aim.map_or("none kept".to_string(), |a| format!("({:.0}, {:.0}, {:.0})", a[0], a[1], a[2]))));
                self.requests.push(Request::ConnorThrowRock { aim, at: at.to_string() });
            }
            [_, who, state, ..] if who.eq_ignore_ascii_case("Connor") && state.eq_ignore_ascii_case("Scales") => {
                // tile-puzzle.md rule 23 (U-8b).
                self.note(format!("{at}: KQMonster::setState Connor Scales: handed to Connor (tile-puzzle.md rule 23)"));
                self.requests.push(Request::ConnorScales { at: at.to_string() });
            }
            [_, who, state, rest @ ..] if who.eq_ignore_ascii_case("Connor") && state.eq_ignore_ascii_case("Portal") => {
                // world-change.md rules 1-2, magic-map.md rule 40 (M6 6e-6).
                return self.start_portal(rest, at);
            }
            [_, who, state, rest @ ..] if who.eq_ignore_ascii_case("Connor") && state.eq_ignore_ascii_case("Die") => {
                // script-commands.md rule 12m (Batch 7): zeroes health, stops speech; `Now` skips die anim.
                if let Some(c) = self.connor_stats.as_mut() {
                    c.stats.0[0] = 0;
                    self.connor_stats_events += 1;
                }
                let now_clock = self.now();
                self.talk.clear(CONNOR, now_clock);
                let immediate = rest.first().is_some_and(|w| w.eq_ignore_ascii_case("now"));
                self.note(format!(
                    "{at}: KQMonster::setState Connor Die{}: health 0, speech stopped (script-commands.md rule 12m)",
                    if immediate { " Now" } else { "" }
                ));
                self.requests.push(Request::ConnorDies {
                    kind: crate::fight::HitKind::Normal,
                    now: immediate,
                    at: at.to_string(),
                });
            }
            [_, who, state, rest @ ..] if state.eq_ignore_ascii_case("Die") && self.character_index(who).is_some_and(|i| self.anims[i].character.as_deref().is_some_and(|c| c.fight.is_some())) => {
                // fighting.md rule 30 (M5 5c-7): `Die now` skips the movement.
                let i = self.character_index(who).unwrap();
                let now_flag = rest.iter().any(|w| w.eq_ignore_ascii_case("now"));
                self.fight_note(who, format!("{at}: KQMonster::setState {who} Die {}", rest.join(" ")));
                let kind = self.anims[i].character.as_deref().and_then(|c| c.fight.as_ref()).and_then(|f| f.last_kind).unwrap_or(crate::fight::HitKind::Normal);
                self.character_dies(i, kind, now_flag);
            }
            [_, who, state, rest @ ..] if self.character_index(who).is_some() => {
                // characters.md rule 22.
                let i = self.character_index(who).unwrap();
                let now = self.now();
                let a = &mut self.anims[i];
                let line = a.character.as_mut().unwrap().set_state_with_alts(&mut a.player, state, rest, now, &self.alt_anms);
                let name = a.player.name.clone();
                self.character_note(&name, format!("{at}: KQMonster::setState {state} {}: {line}", rest.join(" ")));
            }
            _ => self.note(format!("{at}: stub (later milestone, nothing done): {}", words.join(" "))),
        }
        "0".into()
    }

    /// `makeTranslucent <name> <0–256>` (`characters.md` rule 22): the
    /// see-through value, at once, no fade; 256 = solid (`objects.md`
    /// "See-through objects" rule 2). Built for animated objects,
    /// characters (the only Daventry use is the Wizard) and Connor.
    fn make_translucent(&mut self, words: &[String], at: &str) -> String {
        let (Some(who), Some(value)) = (words.get(1), words.get(2).filter(|v| looks_like_number(v))) else {
            self.note(format!("{at}: usage: makeTranslucent <name> <0-256>; nothing"));
            return "1".into();
        };
        let n = number_value(value) as f32;
        let what = |n: f32| if n >= 256.0 { "solid".to_string() } else { format!("opacity {:.3}", (n / 255.0).clamp(0.0, 1.0)) };
        if who.eq_ignore_ascii_case(crate::talk::CONNOR) {
            self.connor_translucency = Some(n);
            self.note(format!("{at}: makeTranslucent Connor {n}: {}, at once, every part of his model (rule 22)", what(n)));
            return "0".into();
        }
        match self.anims.iter_mut().position(|a| !a.gone && a.player.name.eq_ignore_ascii_case(who)) {
            Some(i) => {
                self.anims[i].translucency = Some(n);
                let name = self.anims[i].player.name.clone();
                let line = format!("{at}: makeTranslucent {name} {n}: {}, at once (rule 22)", what(n));
                if self.anims[i].character.is_some() {
                    self.character_note(&name, line);
                } else {
                    self.note(line);
                }
                "0".into()
            }
            None => {
                self.note(format!("{at}: makeTranslucent {who} {n}: not an animated object or character of ours: not done"));
                "1".into()
            }
        }
    }

    /// `KQObject::setUseGravity`, `KQMonster::setMonUseGravity`,
    /// `KQMonster::setCanTurn <name> 0|1` (characters.md rules 8, 22, 23):
    /// kept on the character for the steps that use them (4d-4, 4d-6).
    /// `KQMonster::changeAnmFile <name> <file>` (rule 22, stand-in pending
    /// `Q214`): immediate if current movement is interruptable/ended,
    /// otherwise deferred until movement end.
    fn character_switch(&mut self, words: &[String], at: &str) -> String {
        let (Some(who), Some(value)) = (words.get(1), words.get(2)) else {
            self.note(format!("{at}: usage: {} <name> <value>; nothing", words[0]));
            return "1".into();
        };
        let on = number_value(value) != 0.0;
        if who.eq_ignore_ascii_case(crate::talk::CONNOR)
            && matches!(words[0].as_str(), "KQObject::setUseGravity" | "KQMonster::setMonUseGravity")
        {
            self.requests.push(Request::ConnorGravity { on, at: at.to_string() });
            self.note(format!("{at}: {} Connor {}: handed to Connor (gravity {})", words[0], u8::from(on), if on { "on" } else { "off" }));
            return "0".into();
        }
        if who.eq_ignore_ascii_case(crate::talk::CONNOR) && words[0] == "KQMonster::changeAnmFile" {
            self.requests.push(Request::ConnorChangeAnmFile { file: value.clone(), at: at.to_string() });
            self.note(format!("{at}: KQMonster::changeAnmFile Connor {value}: handed to Connor (characters.md rule 22, Q214)"));
            return "0".into();
        }
        let Some(i) = self.character_index(who) else {
            self.note(format!("{at}: {} {who}: not a character; nothing", words[0]));
            return "1".into();
        };
        let a = &mut self.anims[i];
        let c = a.character.as_mut().unwrap();
        let mut gravity_override = None;
        let mut no_turn_override = None;
        let line = match words[0].as_str() {
            "KQMonster::setCanTurn" => {
                c.no_turn = !on;
                no_turn_override = Some(c.no_turn);
                format!("setCanTurn {}: noTurn now {} (used from 4d-4)", u8::from(on), u8::from(c.no_turn))
            }
            "KQMonster::changeAnmFile" => c.change_anm_file(&mut a.player, value, &self.alt_anms),
            other => {
                c.gravity = on;
                if other == "KQMonster::setMonUseGravity" {
                    c.mon_use_gravity = on;
                }
                gravity_override = Some(on);
                format!("{other} {}: gravity {} (used from 4d-6)", u8::from(on), if on { "on" } else { "off" })
            }
        };
        let name = a.player.name.clone();
        let key = name.to_ascii_lowercase();
        if let Some(g) = gravity_override {
            self.gravity_overrides.insert(key.clone(), g);
        }
        if let Some(nt) = no_turn_override {
            self.no_turn_overrides.insert(key, nt);
        }
        self.character_note(&name, format!("{at}: {line}"));
        "0".into()
    }

    /// `pauseAnim <name>` toggles the pause; `setAnimPos <name> <phase>`
    /// sets the phase (`anim-scripts.md` rules 14, 15). Both print
    /// `<name>, <phase>`. Return values and the usage line are ours (the
    /// note gives none): 0 done, 1 failed.
    pub(super) fn anim_pos(&mut self, words: &[String], at: &str) -> String {
        let set = words[0] == "setAnimPos";
        let (name, phase) = match (set, words) {
            (false, [_, name]) => (name, None),
            (true, [_, name, phase]) => (name, Some(number_value(phase) as f32)),
            _ => {
                let usage = if set { "setAnimPos <object> <phase 0-1>" } else { "pauseAnim <object>" };
                self.note(format!("{at}: usage: {usage}: '{}'", words.join(" ")));
                return "1".into();
            }
        };
        let Some(p) = self.player_mut(name) else {
            // The note's line, with its two spaces.
            self.note(format!("{at}: {}:  could not find anim {name}", words[0]));
            return "1".into();
        };
        let what = match phase {
            Some(v) => {
                p.phase = v;
                "phase set (rule 15)"
            }
            None => {
                p.paused = !p.paused;
                if p.paused { "paused (rule 14)" } else { "resumed (rule 14)" }
            }
        };
        let line = format!("{name}, {}", p.phase);
        self.note(format!("{at}: {}: {line}: {what}", words[0]));
        "0".into()
    }

    /// `setDeleteWhenDone <name> 1|0` (`anim-scripts.md` rule 13): only
    /// for `KQAnimOnce` objects. The usage line's wording is ours (the
    /// note gives none).
    fn set_delete_when_done(&mut self, words: &[String], at: &str) -> String {
        let [_, name, on] = words else {
            self.note(format!("{at}: usage: setDeleteWhenDone <object> <1|0>: '{}'", words.join(" ")));
            return "1".into();
        };
        let on = number_value(on) != 0.0;
        // M5 5d-1: a KQAnimOnce among the other animated objects too.
        if let Some(j) = self.anim_index(name).filter(|&j| self.anims[j].player.once && !self.anims[j].gone) {
            self.anims[j].player.delete_when_done = on;
            self.note(format!("{at}: setDeleteWhenDone {name}: {}", if on { "deleted when its movement ends" } else { "stays when its movement ends" }));
            return "0".into();
        }
        let Some(i) = self.object_index(name).filter(|&i| self.objects[i].player.once && !self.objects[i].gone) else {
            self.note(format!("{at}: setDeleteWhenDone: could not find object '{name}'"));
            return "1".into();
        };
        self.objects[i].delete_when_done = on;
        self.note(format!("{at}: setDeleteWhenDone {name}: {}", if on { "deleted when its movement ends" } else { "stays when its movement ends" }));
        "0".into()
    }

    /// `setActiveCamera <n>` (rule 42): 0 = Connor, any other number =
    /// the camera; the usage line if the word count is not 2.
    fn set_active_camera(&mut self, words: &[String], at: &str) -> String {
        let [_, n] = words else {
            self.note(format!("{at}: usage: setActiveCamera <0|1>: '{}'", words.join(" ")));
            return "1".into();
        };
        let camera = number_value(n) != 0.0;
        self.note(format!("{at}: setActiveCamera {n}: the draw distance is measured from {} from the next frame", if camera { "the camera" } else { "Connor" }));
        self.requests.push(Request::ActiveCamera { camera, at: at.to_string() });
        "0".into()
    }

    /// `makeActive <name> <n>` (rule 42): n not 0 = always near.
    fn make_active(&mut self, words: &[String], at: &str) -> String {
        let [_, name, n] = words else {
            self.note(format!("{at}: usage: makeActive <object> <0|1>: '{}'", words.join(" ")));
            return "1".into();
        };
        if !self.known.contains(&name.to_ascii_lowercase()) {
            self.note(format!("{at}: ERROR makeActive: unknown object '{name}'"));
            return "1".into();
        }
        let on = number_value(n) != 0.0;
        self.make_active_overrides.insert(name.to_ascii_lowercase(), on);
        self.note(format!("{at}: makeActive {name} {n}: {} from the next frame", if on { "always near" } else { "back to the distance test" }));
        self.requests.push(Request::MakeActive { name: name.clone(), on, at: at.to_string() });
        "0".into()
    }

    /// `KQMusic::push|pop|play <file>` (`sound.md` rule 57f): push and pop
    /// go into the event queue and act 0.2 s of game time later, in the
    /// order sent; play acts at once. `create` and `delete` are obsolete.
    fn music_command(&mut self, words: &[String], at: &str) -> String {
        let verb = words[0].trim_start_matches("KQMusic::");
        if verb == "create" || verb == "delete" {
            self.note(format!("{at}: {} is obsolete, use music.kq instead", words[0]));
            return "0".into();
        }
        let Some(name) = words.get(1) else {
            self.note(format!("{at}: Usage: KQMusic::{verb} music_file"));
            return "1".into();
        };
        if verb == "play" {
            self.music.push(MusicRequest::Play(name.clone()));
            self.note(format!("{at}: KQMusic::play {name}: at once (rule 57f)"));
        } else {
            let now = self.now();
            self.queue.send(now, MUSIC_DELAY, MUSIC_TARGET, &words[0], std::slice::from_ref(name), at);
            self.note(format!("{at}: {} {name}: due at {:.4} s (rule 57f: 0.2 later)", words[0], now + MUSIC_DELAY));
        }
        "0".into()
    }

    /// `random [min] [max]` (`anim-scripts.md` rule 36, Q158 b): a whole
    /// number in `$Console::Return`: 0-100, 0-max or min-max; the numbers
    /// read as whole numbers; min + round(u × (max − min)), so the ends come
    /// up half as often. Four or more words: the usage line, 0 (inferred).
    pub(super) fn random(&mut self, words: &[String], at: &str) -> String {
        let whole = |w: &String| number_value(w).trunc() as i64;
        let (min, max) = match words {
            [_] => (0, 100),
            [_, max] => (0, whole(max)),
            [_, min, max] => (whole(min), whole(max)),
            _ => {
                self.note(format!("{at}: usage: random [min] [max]; 0"));
                return "0".into();
            }
        };
        let u = f64::from(self.script_rng.fraction());
        let r = min + (u * (max - min) as f64).round() as i64;
        self.note(format!("{at}: random {min} {max}: {r}"));
        r.to_string()
    }

    /// `anim-scripts.md` rule 35 (Q158 a): a movement's cue `sendEvent
    /// <target> <Event> <numbers…>`, no delay word, queued for now. With an
    /// `@`, everything before it is dropped and the `@` is the name of the
    /// object playing the movement (`owner`). `None`: not a `sendEvent` cue.
    pub fn cue_event(&mut self, owner: &str, cue: &str) -> Option<String> {
        let t = cue.trim();
        if !t.get(..9).is_some_and(|w| w.eq_ignore_ascii_case("sendEvent")) {
            return None;
        }
        let text = match t.find('@') {
            Some(i) => format!("{owner}{}", &t[i + 1..]),
            None => t[9..].to_string(),
        };
        let words: Vec<String> = text.split_whitespace().map(str::to_string).collect();
        let [target, kind, data @ ..] = &words[..] else {
            return Some(format!("sendEvent cue '{t}' without a target and an event; nothing"));
        };
        if !self.known.contains(&target.to_ascii_lowercase()) {
            return Some(format!("sendEvent cue to unknown object '{target}'; not sent"));
        }
        if !EVENT_TYPES.contains(&kind.as_str()) {
            return Some(format!("sendEvent cue: event type '{kind}' unknown to us; not sent"));
        }
        let now = self.now();
        self.queue.send(now, 0.0, target, kind, data, &format!("a cue of {owner}"));
        Some(format!("sendEvent {target} {kind} {} queued for now (anim-scripts.md rule 35)", data.join(" ")))
    }

    /// A cue's action: a `sendEvent` (rule 35), else a sound or the
    /// cut-short switch ([`Self::cue_sound`]).
    pub(super) fn cue_action(&mut self, owner: &str, what: &str, cue: &str, position: [f32; 3]) -> String {
        match self.cue_event(owner, cue) {
            Some(line) => line,
            None => self.cue_sound(what, cue, position).to_string(),
        }
    }

    /// `sendEvent <delay> <object> <type> [data…]`.
    fn send_event(&mut self, words: &[String], at: &str) -> String {
        if words.len() < 4 {
            self.note(format!("{at}: usage: sendEvent <delay> <object> <EventType> [data]: '{}'", words.join(" ")));
            return "1".into();
        }
        let (delay, target, kind) = (&words[1], &words[2], &words[3]);
        if !looks_like_number(delay) {
            self.note(format!("{at}: sendEvent: delay '{delay}' is not a number; not sent"));
            return "1".into();
        }
        if !self.known.contains(&target.to_ascii_lowercase()) {
            self.note(format!("{at}: ERROR sendEvent to unknown object '{target}'; not sent"));
            return "1".into();
        }
        if !EVENT_TYPES.contains(&kind.as_str()) {
            self.note(format!("{at}: ERROR sendEvent: event type '{kind}' unknown to us; not sent"));
            return "1".into();
        }
        let delay = number_value(delay);
        let now = self.now();
        self.queue.send(now, delay, target, kind, &words[4..], at);
        self.note(format!("{at}: sendEvent {delay} {target} {kind} {} (due at {:.4} s)", words[4..].join(" "), now + delay.max(0.0)));
        "0".into()
    }
}

impl ScriptHost for WorldState {
    fn read(&self, name: &str) -> Option<Vec<u8>> {
        let base = name.rsplit(['/', '\\']).next().unwrap_or(name).to_ascii_lowercase();
        self.sources.get(&base).cloned()
    }

    fn world_command(&mut self, words: &[String], at: &str) -> Option<String> {
        match words[0].as_str() {
            "sendEvent" => Some(self.send_event(words, at)),
            "KQObject::collisionType" => Some(self.collision_type(words, at)),
            "KQObject::collision" => Some(self.collision_mask(words, at)),
            "KQConner::setRun" => Some(self.set_run(words, at)),
            "KQConner::setLevel" => Some(self.set_level(words, at)),
            "KQConner::inTrap" => Some(self.connor_in_trap(words, at)),
            "KQConner::removeFromTrap" => Some(self.connor_remove_from_trap(words, at)),
            c if c.starts_with("KQConner::setRope") => self.rope_command(words, at),
            "KQConner::getDoMode" => {
                // pushing.md "Words used here": the hand mode, sword 0, bow
                // 1, empty hands 4 (the game's help text); ranged-weapons.md
                // rule 1 (M5 5f-3).
                let mode = self.weapon_mode.number();
                self.note(format!("{at}: KQConner::getDoMode: {mode} ({:?} ready)", self.weapon_ready));
                Some(mode.to_string())
            }
            "KQConner::setDoMode" => {
                // ranged-weapons.md rule 9 (M5 5f-3): the request waits for
                // the viewer, which puts him into standing and plays the swap.
                // The optional movement word is not used (no Daventry script
                // gives one).
                let Some(mode) = words.get(1).and_then(|w| w.parse::<i64>().ok()).and_then(crate::weapons::WeaponMode::from_number) else {
                    self.note(format!("{at}: usage: KQConner::setDoMode 0|1|4 [movement]; nothing"));
                    return Some("1".into());
                };
                let movement = words.get(2).cloned();
                let extra = movement.as_deref().map_or(String::new(), |m| format!(" (movement {m})"));
                self.note(format!("{at}: KQConner::setDoMode {}: asks for {}{extra} (ranged-weapons.md rule 9)", mode.number(), mode.name()));
                self.ask_weapon(crate::weapons::Ask::Script(mode, movement), &format!("{at}: setDoMode {}", mode.number()));
                Some("0".into())
            }
            "KQConner::JumpDir" => Some(self.jump_dir(at)),
            "KQConner::endJump" => Some(self.end_jump(at)),
            "KQCamera::setRange" => Some(self.set_range(words, at)),
            "KQCamera::addCamLoc" | "KQCamera::flyToCamLoc" | "KQCamera::cutToCamLoc" => Some(self.cam_loc(words, at)),
            "KQCamera::shake" => Some(self.cam_shake(words, at)),
            "KQMonster::inventory" | "give" => Some(self.make_item(words, at)),
            "KQMonster::dropItem" => Some(self.drop_item_command(words, at)),
            "KQMonster::checkInventory" => Some(self.check_inventory(words, at)),
            "KQConner::pay" => {
                if words.len() != 3 {
                    self.note(format!("{at}: usage: KQConner::pay <itemType> <quantity>; nothing"));
                    Some("0".into())
                } else {
                    let qty = number_value(&words[2]).trunc() as i64;
                    Some(crate::connor_inventory::pay(self, &words[1], qty, at))
                }
            }
            "KQConner::setRelDamage" => Some(self.set_rel_damage(words, at)),
            "KQConner::reduceHealth" => Some(self.reduce_health_cmd(words, at)),
            "KQObject::setFootStepSound" => Some(self.set_footstep_sound_cmd(words, at)),
            "KQCamera::setHeight2" => Some(self.camera_set_height2_cmd(words, at)),
            "KQCamera::setHeight" => Some(self.camera_set_height_cmd(words, at)),
            "killGame" => {
                self.note(format!("{at}: killGame: clearing running game state (script-commands.md rule 12l)"));
                self.requests.push(Request::KillGame { at: at.to_string() });
                Some("0".into())
            }
            "doCredits" => {
                self.note(format!("{at}: doCredits: opening Credits screen (script-commands.md rule 12l)"));
                self.requests.push(Request::DoCredits { at: at.to_string() });
                Some("0".into())
            }
            "checkSave" => {
                let v = if self.saved_this_session { "1" } else { "0" };
                self.note(format!("{at}: checkSave -> {v} (script-commands.md rule 12l)"));
                Some(v.into())
            }
            "KQConner::addImmunity" => Some(self.add_immunity(words, at)),
            "KQMonster::preSpecial" => Some(self.pre_special(words, at)),
            "conClickItem" => Some(self.con_click_item(words, at)),
            "cls" => {
                self.note(format!("{at}: cls: debug console clear (no-op, script-commands.md rule 12d)"));
                Some("0".into())
            }
            "getConInventory" => Some(self.get_con_inventory(at)),
            "exist" => Some(self.exist(words, at)),
            "setHaze" => {
                // object-lighting.md rule 33a (Q161): always 0.
                match words {
                    [_, n] => {
                        let haze = number_value(n) as f32;
                        self.current_haze_distance = haze;
                        self.note(format!("{at}: setHaze {n}: haze {haze:.0}, visible {:.0}: handed to the viewer (object-lighting.md rule 33a)", 1.5 * haze));
                        self.requests.push(Request::SetHaze { haze, at: at.to_string(), quiet: false });
                    }
                    _ => self.note(format!("{at}: usage: setHaze hazeVal; nothing changes")),
                }
                Some("0".into())
            }
            "KQMonster::add" => Some(self.monster_add(words, at)),
            "terAnimSwitch" => {
                match words {
                    [_, name] | [_, name, _] => {
                        let flag = words.get(2).map(|w| number_value(w) != 0.0);
                        self.note(format!("{at}: terAnimSwitch {name}{}: handed to the viewer (emitters.md \"terAnimSwitch\")", flag.map_or(String::new(), |f| format!(" repeat {f}"))));
                        self.requests.push(Request::TerAnimSwitch { name: name.to_string(), flag, at: at.to_string() });
                    }
                    _ => self.note(format!("{at}: usage: terAnimSwitch <animator> [repeatFlag]; nothing")),
                }
                Some("0".into())
            }
            "matchHeights" => {
                if words.len() == 6 {
                    let n: [i64; 5] = std::array::from_fn(|k| number_value(&words[k + 1]) as i64);
                    self.note(format!("{at}: matchHeights {n:?}: handed to the viewer (terrain.md \"matchHeights\")"));
                    self.requests.push(Request::MatchHeights { words: n, at: at.to_string() });
                } else {
                    self.note(format!("{at}: usage: matchHeights minX minY maxX maxY frames; nothing"));
                }
                Some("0".into())
            }
            "KQObject::setAccepts" => Some(self.set_accepts(words, at)),
            "getEndLoop" => Some(self.get_end_loop(words, at)),
            "setDeleteWhenDone" => Some(self.set_delete_when_done(words, at)),
            "KQMonster::setState" => Some(self.set_state(words, at)),
            "setCombatLevel" => Some(self.set_combat_level(words, at)),
            "KQMonster::setHome" => Some(self.set_home(words, at)),
            "KQObject::getLoc" | "getLoc" | "getloc" => Some(self.get_loc(words, at)),
            "random" => Some(self.random(words, at)),
            "loadObject" => Some(self.load_object(words, at)),
            "KQObject::tossItems" => Some(self.toss_items(words, at)),
            "checkDistance" => Some(self.check_distance(words, at)),
            "KQMonster::goHome" | "KQMonster::setAlarmRadius" | "KQMonster::setChaseRadius" | "KQMonster::setHomeRadius" => Some(self.monster_ai_command(words, at)),
            "makeTranslucent" => Some(self.make_translucent(words, at)),
            "KQObject::setUseGravity" | "KQMonster::setMonUseGravity" | "KQMonster::setCanTurn" | "KQMonster::changeAnmFile" => {
                Some(self.character_switch(words, at))
            }
            "move" => Some(self.move_command(words, at)),
            "tileExit" | "deadHallTeleport" => Some(self.tile_command(words, at)),
            "KQMonster::setReactPercent" | "KQMonster::setSpecialReact" => Some(self.react_command(words, at)),
            "KQConner::setRequiredWeaponMode" => Some(self.required_weapon_mode_command(words, at)),
            "invClick" => Some(self.inv_click(words, at)),
            "KQObject::lightOnFire" => Some(self.light_on_fire(words, at)),
            "KQCamera::setCamRelConner" | "KQCamera::setCamRelObj" => Some(self.cam_rel(words, at)),
            "KQMonster::walkSlope" => Some(self.walk_slope(words, at)),
            "KQCamera::follow" => Some(self.camera_follow(words, at)),
            "handsOff" => Some(self.hands_off(words, at)),
            "setLowerGui" | "setUpperGui" | "setMapGui" | "getGuiStatus" => Some(self.gui_command(words, at)),
            "KQMap::activate" | "KQMap::deactivate" | "KQMap::stopLoc" | "KQMap::useFog" | "KQMap::setFogRadius" | "addMapIcon" | "removeMapIcon" => Some(self.map_command(words, at)),
            "onTeleport" | "offTeleport" | "earnTeleport" | "teleportersEarned" => Some(self.teleport_command(words, at)),
            "goldCoinPersists" => Some(self.gold_coin_persists(words, at)),
            "setConnorFlag" => Some(self.set_connor_flag(words, at)),
            "getConnorFlag" => Some(self.get_connor_flag(words, at)),
            "KQObject::dither" => Some(self.dither(words, at)),
            "KQObject::changeBmp" => Some(self.change_bmp(words, at)),
            "KQConner::checkInvisible" => {
                let v = u8::from(self.connor_invisible());
                self.note(format!("{at}: KQConner::checkInvisible: {v} (potions.md rule 28)"));
                Some(v.to_string())
            }
            "setThirdPerson" => Some(self.set_third_person(words, at)),
            "setFirstPerson" => Some(self.set_first_person(words, at)),
            "KQConner::walkTo" | "KQConner::runTo" | "pointAndCue" => Some(self.connor_auto(words, at)),
            "walkExit" => {
                self.note(format!("{at}: walkExit: a scripted walk ends now, with its cue (anim-scripts.md rule 24)"));
                self.requests.push(Request::WalkExit { at: at.to_string() });
                Some("0".into())
            }
            "loadKQ" => Some(self.load_kq(words, at)),
            "loadAnim" => Some(self.load_anim(words, at)),
            "pauseAnim" | "setAnimPos" => Some(self.anim_pos(words, at)),
            "setActiveCamera" => Some(self.set_active_camera(words, at)),
            "makeActive" => Some(self.make_active(words, at)),
            "KQSound::play" => Some(self.play_sound(words, at)),
            "KQMusic::push" | "KQMusic::pop" | "KQMusic::play" | "KQMusic::create" | "KQMusic::delete" => {
                Some(self.music_command(words, at))
            }
            "deleteObject" => Some(self.delete_objects(words, at)),
            "KQMonster::speak" => Some(self.speak(words, at)),
            "KQConner::conversation" => Some(self.conversation_command(words, at)),
            "KQMonster::clearSpeak" => Some(self.clear_speak(words, at)),
            "KQMonster::testMessage" => Some(self.test_message(words, at)),
            "KQMonster::stateChangeNotify"
            | "KQMonster::clearStateChangeNotify"
            | "KQMonster::clearstateChangeNotify" => Some(self.state_change_notify(words, at)),
            "KQObject::setScript" => Some(self.set_script(words, at)),
            "KQObject::setDontLook" | "KQObject::setHidden" => Some(self.item_change(words, at)),
            "mouseAction" => Some(self.mouse_action(words, at)),
            "KQGame::selectScreen" => Some(self.select_screen(words, at)),
            "allowShadows" => Some(self.allow_shadows_cmd(words, at)),
            "playMovie" | "playmovie" => Some(self.play_movie_cmd(words, at)),
            "playAvi" | "playavi" => Some(self.play_avi_cmd(words, at)),
            "KQObject::setGroupsActive3D" => Some(self.set_groups_active_cmd(words, false, at)),
            "KQObject::setGroupsActive3DFar" => Some(self.set_groups_active_cmd(words, true, at)),
            "useAlternateLightmap" => Some(self.use_alternate_lightmap(words, at)),
            "doPopup" => Some(self.do_popup(words, at)),
            "notStartingHelp" => Some(self.not_starting_help_cmd(words, at)),
            "stopHelp" | "stophelp" => Some(self.stop_help_cmd(at)),
            "preloadShape"
            | "preloadResource"
            | "KQObject::preloadResources"
            | "purgeResource"
            | "purgeResources"
            | "lockShape"
            | "lockInterior"
            | "KQGame::letCatchUp"
            | "activatePersistMgr"
            | "setLoadProgress" => {
                self.note(format!("{at}: {} (loading/cache hint -> 0; script-commands.md)", words[0]));
                Some("0".into())
            }
            "blackOut" | "loadPalette" | "newSky" | "resetHazeColor" => {
                self.note(format!("{at}: {} (world-start hint; handled on load)", words[0]));
                Some("0".into())
            }
            _ => None,
        }
    }

    fn log(&mut self, line: String) {
        self.note(line);
    }

    fn take_vars(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.vars_out)
    }

    fn take_calls(&mut self) -> Vec<(String, Vec<String>)> {
        std::mem::take(&mut self.calls_out)
    }

    fn event_done(&mut self) {
        self.deleted_this_event.clear();
        self.deleted_this_event_places.clear();
    }
}

impl Active {
    /// Runs `script` with `args` (`$1`, `$2`, ...) at once, as a script
    /// line naming it would (M6 6e-4b: a portal's `exitScript` with its
    /// name and `Exit`, `world-change.md` rule 20.4). False if the world
    /// has no such script.
    pub fn run_script(&mut self, script: &str, args: &[String]) -> bool {
        let file = if script.contains('.') { script.to_string() } else { format!("{script}.cs") };
        if ScriptHost::read(&self.world, &file).is_none() {
            self.world.note(format!("script {file} {}: no such script in this world; nothing", args.join(" ")));
            return false;
        }
        self.world.note(format!("script {file} {}", args.join(" ")));
        self.scripts.call(&file, args, &mut self.world);
        true
    }

    /// A test option (`--command`, viewer): one script command, its words
    /// split at spaces (no variables, no quotes), run as if a script did.
    /// Returns its result, or `None` for a command the world doesn't know.
    pub fn test_command(&mut self, line: &str, at: &str) -> Option<String> {
        let words: Vec<String> = line.split_whitespace().map(str::to_string).collect();
        if words.is_empty() {
            return None;
        }
        self.world.note(format!("{at}: {line}"));
        ScriptHost::world_command(&mut self.world, &words, at)
    }

    /// The viewer's `--command`: one command as a script run of its own,
    /// so its end is an event's end (a name it deleted is free afterwards,
    /// as after any script; K-3's check). Unit tests use
    /// [`Self::test_command`], which keeps the event open.
    pub fn command_event(&mut self, line: &str, at: &str) -> Option<String> {
        let result = self.test_command(line, at);
        self.flush_calls();
        ScriptHost::event_done(&mut self.world);
        result
    }
}
