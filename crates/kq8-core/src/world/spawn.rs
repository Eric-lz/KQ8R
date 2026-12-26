//! Runtime loading, spawning, hiding, and deleting world objects.

use super::*;

impl WorldState {
    /// `loadKQ <file>` while playing (`objects.md` "Where a world's objects
    /// come from" rule 6, Q90): a file prepared at the start comes into the
    /// world as at the start (a sound starts at once) and its script gets
    /// `Init` at once, during this line. A name still used by a live
    /// object, or deleted during this same event (`clicking.md` rule 22):
    /// the original stops with a fatal error; we log an error and refuse
    /// the load. With a name or a position on the line, or a file not
    /// prepared: not done (logged).
    pub(crate) fn load_kq(&mut self, words: &[String], at: &str) -> String {
        let Some(file) = words.get(1) else {
            self.note(format!("{at}: usage: loadKQ <file> [name [x y z [rx ry rz]]]"));
            return "1".into();
        };
        let key = file.rsplit(['/', '\\']).next().unwrap_or(file).to_ascii_lowercase();
        // T4-5: runtime `loadKQ` of a preloaded `KQEmitter` (`lucfire.kq`).
        if let Some(emitter_name) = self.emitter_templates.get(&key).cloned() {
            let emitter_lc = emitter_name.to_ascii_lowercase();
            self.deleted.remove(&emitter_lc);
            self.switched_off.remove(&emitter_lc);
            self.note(format!("{at}: loadKQ {file}: runtime emitter [{emitter_name}] spawned (T4-5)"));
            self.requests.push(Request::SpawnEmitter { file: key, follow: String::new(), at: at.to_string() });
            return "0".into();
        }
        // M5 5d-2: a name or a place on the line, or no prepared copy: a
        // new copy of its template.
        if words.len() > 2 || !self.dormant.contains_key(&key) {
            if let Some(t) = self.templates.get(&key).cloned() {
                return self.load_copy(&key, t, words, at);
            }
        }
        // M6 6e-6c: a portal file (the teleporters' `GAME/Kq/*tele.kq`).
        if let Some(keys) = self.portal_files.get(&key).cloned() {
            return self.load_portal(&key, keys, words, at);
        }
        if words.len() > 2 {
            self.note(format!("{at}: loadKQ {}: a name or position while playing, and no template of {file}: not done", words[1..].join(" ")));
            return "0".into();
        }
        let Some((name, script)) = self.dormant.get(&key).cloned() else {
            self.note(format!("{at}: loadKQ {file}: no copy prepared at the start (already loaded, or not found): not done"));
            return "0".into();
        };
        let lower = name.to_ascii_lowercase();
        let live = self.known.contains(&lower) && !self.deleted.contains(&lower);
        if live || self.deleted_this_event.contains(&lower) {
            let why = if live { "a live object already has that name" } else { "its name was deleted in this same event and is not free yet" };
            self.note(format!("{at}: ERROR loadKQ {file}: {why} ({name}): the original stops with a fatal error; load refused"));
            return "1".into();
        }
        self.dormant.remove(&key);
        self.loaded_dormant.insert(lower.clone(), (key.clone(), name.clone(), script.clone()));
        self.prior_gone.remove(&lower);
        self.deleted.remove(&lower);
        self.switched_off.remove(&lower);
        if !self.came_in.iter().any(|(_, n)| n.eq_ignore_ascii_case(&name)) {
            self.came_in.push((key.clone(), name.clone()));
        }
        self.loading.insert(lower.clone());
        self.known.insert(lower.clone());
        // A trap: its box is in place from now on (it was off since the start).
        let trap = match self.trap_index(&name) {
            Some(i) => {
                self.traps[i].gone = false;
                // traps.md rule 15a (D-9a): held until it is handed over.
                let now = self.now();
                self.queue.send(now, 0.0, &name, TRAP_LOOKUP, &[], &format!("trap {name} entered the world ({at}: loadKQ; traps.md rule 15a)"));
                "; its trap box is in place now (traps.md rules 1, 2)"
            }
            None => "",
        };
        self.note(format!("{at}: loadKQ {file}: {name} comes into the world (as at the start){}{trap}", if script.is_some() { "; its script gets Init now" } else { "; no script" }));
        // A character brought in by a script can speak, as the ones placed
        // at the start (`talking.md` rule 6; found 2026-10-22: Castle
        // Daventry's `mirror.cs` loads `lucreto.kq`, then has him speak).
        if let Some(k) = self.dormant_monsters.iter().position(|m| m.name.eq_ignore_ascii_case(&name)) {
            let m = self.dormant_monsters.remove(k);
            self.note(format!("{at}: loadKQ {file}: {} is a character: it can speak now (talking.md rule 6)", m.name));
            self.monsters.push(m);
        }
        // Its click box, made at the start and off until now (as a
        // character placed at the start: doors.md rule 10, clicking.md).
        if let Some(c) = self.clickables.iter_mut().find(|c| c.gone && c.name.eq_ignore_ascii_case(&name)) {
            c.gone = false;
            self.note(format!("{at}: loadKQ {file}: {name} can be clicked now (its box from the start)"));
        }
        // Activate dormant animated objects / characters synchronously so
        // commands on the next script line (e.g. `setState Lucreto Special
        // appear` in `icelord.cs`) see them immediately (`objects.md` rule 6).
        if let Some(a) = self.dormant_anims.get(&lower).cloned() {
            self.push_anim(a);
            self.note(format!("{at}: loadKQ {file}: {name} animation/character is live now (objects.md rule 6)"));
        }
        self.requests.push(Request::Load { file: key, name: name.clone(), at: at.to_string() });
        if let Some(script) = script {
            self.calls_out.push((script, vec![name, "Init".into()]));
        }
        "0".into()
    }

    /// `KQMonster::add <name> <type> …` while playing (K-2,
    /// `characters.md` rule 3): a new character copied from the prototype
    /// the loader made from this line, every time it runs. A live `<name>`
    /// is the original's fatal error: refused.
    pub(super) fn monster_add(&mut self, words: &[String], at: &str) -> String {
        let Some(name) = words.get(1).cloned() else {
            self.note(format!("{at}: usage: KQMonster::add <name> <type> [18 more fields]; nothing"));
            return "1".into();
        };
        let lower = name.to_ascii_lowercase();
        let Some(proto) = self.add_prototypes.get(&lower).cloned() else {
            self.note(format!("{at}: KQMonster::add {name}: no prototype from the start (its line was not found in the scripts); not made"));
            return "0".into();
        };
        let live = self.known.contains(&lower) && !self.deleted.contains(&lower) && self.anims.iter().any(|a| !a.gone && a.player.name.eq_ignore_ascii_case(&name));
        if live || self.deleted_this_event.contains(&lower) {
            let why = if live { "a live object already has that name" } else { "its name was deleted in this same event and is not free yet" };
            self.note(format!("{at}: ERROR KQMonster::add {name}: {why}: the original stops with a fatal error; refused"));
            return "1".into();
        }
        let script = self.dormant_monsters.iter().find(|m| m.name.eq_ignore_ascii_case(&proto)).and_then(|m| m.script.clone());
        let p = self.dormant_monsters.iter().find(|m| m.name.eq_ignore_ascii_case(&proto)).map_or([0.0; 3], |m| m.position);
        self.known.insert(lower.clone());
        self.deleted.remove(&lower);
        self.switched_off.remove(&lower);
        self.prior_gone.remove(&lower);
        let mut extra = Vec::new();
        if let Some(c) = self.clickables.iter().find(|c| c.name.eq_ignore_ascii_case(&proto)).cloned() {
            self.clickables.push(Clickable { name: name.clone(), gone: false, ..c });
            extra.push("clickable");
        }
        if let Some(m) = self.dormant_monsters.iter().find(|m| m.name.eq_ignore_ascii_case(&proto)).cloned() {
            self.monsters.retain(|o| !o.name.eq_ignore_ascii_case(&name));
            self.monsters.push(Monster { name: name.clone(), ..m });
            extra.push("can speak");
        }
        self.note(format!(
            "{at}: KQMonster::add {name}: a new copy of {proto} comes into the world at ({:.0}, {:.0}, {:.0}){}{} (characters.md rule 3)",
            p[0],
            p[1],
            p[2],
            if extra.is_empty() { String::new() } else { format!("; {}", extra.join(", ")) },
            if script.is_some() { "; its script gets Init" } else { "" }
        ));
        self.requests.push(Request::SpawnCharacter { prototype: proto, name: name.clone(), at: at.to_string() });
        if let Some(script) = script {
            self.calls_out.push((script, vec![name, "Init".into()]));
        }
        "0".into()
    }

    /// `loadKQ <portal file> [name ...]` while playing (M6 6e-6c,
    /// `magic-map.md` rule 39: the teleport scripts load the shown world's
    /// `TeleportPortalKQ` at their pad, then start the Portal state with
    /// `$ObjectName`): the portal is known by its new name (`@`: the next
    /// `NoName<n>`); `$ObjectName` is set. It is not drawn (its model is a
    /// marker, `clicker.kqs`) and has no collider (`colliderType=0`).
    fn load_portal(&mut self, key: &str, mut keys: kq8_data::magic_map::PortalKeys, words: &[String], at: &str) -> String {
        let name = match words.get(2).map(String::as_str) {
            None | Some("same") => keys.name.clone(),
            Some("@") => self.items.next_name(),
            Some(n) => n.to_string(),
        };
        let lower = name.to_ascii_lowercase();
        if self.known.contains(&lower) && !self.deleted.contains(&lower) {
            self.note(format!("{at}: ERROR loadKQ {key}: a live object already has that name ({name}): load refused"));
            return "1".into();
        }
        self.deleted.remove(&lower);
        self.switched_off.remove(&lower);
        self.known.insert(lower.clone());
        keys.name = name.clone();
        self.note(format!("{at}: loadKQ {key}: the portal {name} to {:?} (magic-map.md rule 39); $ObjectName = {name}", keys.world));
        self.portals.insert(lower, keys);
        self.vars_out.push(("ObjectName".into(), name));
        "0".into()
    }

    /// The portal files a script may load while playing, by lower-case
    /// file name (M6 6e-6c), from the viewer at the start.
    pub fn set_portal_files(&mut self, files: impl IntoIterator<Item = (String, kq8_data::magic_map::PortalKeys)>) {
        self.portal_files.extend(files.into_iter().map(|(f, k)| (f.to_ascii_lowercase(), k)));
    }

    /// The template files (M5 5d-2), from the viewer at the start.
    pub fn set_templates(&mut self, t: impl IntoIterator<Item = (String, Template)>) {
        self.templates.extend(t.into_iter().map(|(f, t)| (f.to_ascii_lowercase(), t)));
    }

    /// `loadObject <name> <file> [x y z [rx ry rz]]` (`anim-scripts.md`
    /// rule 34, Q157): `.kqs` / `.dts` make a plain object with no
    /// animation, script or sound, not solid and not clickable: drawn as
    /// the corpses are (`fighting.md` rule 32, made the same way). Missing
    /// numbers are 0; `@` gives `NoName<n>`; no duplicate check; z −1 / −2:
    /// the ground height (inferred by A).
    pub(super) fn load_object(&mut self, words: &[String], at: &str) -> String {
        let [_, name, file, rest @ ..] = words else {
            self.note(format!("{at}: usage: loadObject <name> <file> [x y z [rx ry rz]]; nothing"));
            return "1".into();
        };
        let ext = file.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_ascii_lowercase());
        if ext != "kqs" && ext != "dts" {
            let what = if ext == "dig" { "a building (not done)" } else { "unknown object" };
            self.note(format!("{at}: loadObject {name} {file}: {what} '{ext}'; nothing made"));
            return "1".into();
        }
        let name = if name.starts_with('@') { self.items.next_name() } else { name.clone() };
        let n: Vec<f32> = (0..6).map(|k| rest.get(k).filter(|w| looks_like_number(w)).map_or(0.0, |w| number_value(w) as f32)).collect();
        let mut position = [n[0], n[1], n[2]];
        if position[2] == -1.0 || position[2] == -2.0 {
            match self.heights.as_ref().and_then(|h| h(position[0], position[1], position[2] == -1.0)) {
                Some(g) => position[2] = g,
                None => self.note(format!("{at}: loadObject {name}: z {} at ({:.0}, {:.0}): no ground height known; kept", position[2], position[0], position[1])),
            }
        }
        let rotation = kq8_data::objects::rotation([n[3], n[4], n[5]]);
        self.corpses.push(crate::fight::Corpse { name: name.clone(), shape: file.clone(), position, rotation, loaded: true, solid: false });
        // A world object by that name now (`deleteObject` finds it).
        let key = name.to_ascii_lowercase();
        self.deleted.remove(&key);
        self.switched_off.remove(&key);
        self.known.insert(key);
        self.note(format!(
            "{at}: loadObject {name} {file}: a still plain object at ({:.0}, {:.0}, {:.0}) turned ({:.3}, {:.3}, {:.3}); no script, not solid, not clickable (anim-scripts.md rule 34)",
            position[0], position[1], position[2], n[3], n[4], n[5]
        ));
        "0".into()
    }

    /// `loadKQ <file> [name [x y z [rx ry rz]]]` making a new copy of a
    /// template (M5 5d-2; `objects.md` rules 2, 6; `anim-scripts.md` rule
    /// 12): the name (`same` or none: the file's; `@`: `NoName<n>` now; else
    /// that name), the place (x y z and the angles, 0 0 0 if missing,
    /// replace the file's; z −1 / −2: the floor / surface height), refused
    /// for a name in use as today; `$ObjectName` set; the object is in the
    /// world at once (core side), its script gets `Init` now, and the
    /// viewer is asked to draw it.
    fn load_copy(&mut self, key: &str, t: Template, words: &[String], at: &str) -> String {
        let name = match words.get(2).map(String::as_str) {
            None | Some("same") => t.name.clone(),
            Some("@") => self.items.next_name(),
            Some(n) => n.to_string(),
        };
        let lower = name.to_ascii_lowercase();
        let live = self.known.contains(&lower) && !self.deleted.contains(&lower);
        if live || self.deleted_this_event.contains(&lower) {
            let why = if live { "a live object already has that name" } else { "its name was deleted in this same event and is not free yet" };
            self.note(format!("{at}: ERROR loadKQ {key}: {why} ({name}): the original stops with a fatal error; load refused"));
            return "1".into();
        }
        let num = |k: usize| words.get(k).filter(|w| looks_like_number(w)).map(|w| number_value(w) as f32);
        let placement = match (num(3), num(4), num(5)) {
            (Some(x), Some(y), Some(mut z)) => {
                if z == -1.0 || z == -2.0 {
                    match self.heights.as_ref().and_then(|h| h(x, y, z == -1.0)) {
                        Some(g) => z = g,
                        None => self.note(format!("{at}: loadKQ {key}: z {z} at ({x:.0}, {y:.0}): no ground height known; kept")),
                    }
                }
                let angles = [num(6).unwrap_or(0.0), num(7).unwrap_or(0.0), num(8).unwrap_or(0.0)];
                Placement { rotation: kq8_data::objects::rotation(angles), position: [x, y, z] }
            }
            _ => t.placement,
        };
        self.spawn_prepared_copy(key, t, &name, placement, at, true);
        "0".into()
    }

    /// `loadAnim` (`script-commands.md` rule 11, Edge cases): spawns a live
    /// `KQAnimOnce` (`deleteWhenDone = 0` initially), sets `$ObjectName`,
    /// snaps `z == -1 / -2` synchronously via `heights`, and asks the viewer
    /// to draw it.
    pub(super) fn load_anim(&mut self, words: &[String], at: &str) -> String {
        let Some(raw_name) = words.get(1) else {
            self.note(format!("{at}: usage: loadAnim <name> <file> ...; nothing"));
            return "1".into();
        };
        let Some(file) = words.get(2) else {
            self.note(format!("{at}: usage: loadAnim <name> <file> ...; nothing"));
            return "1".into();
        };
        let key = file.rsplit(['/', '\\']).next().unwrap_or(file).to_ascii_lowercase();
        let ext = key.rsplit_once('.').map_or("", |(_, e)| e);
        enum Form {
            Shape { anim_pos: f32, time_scale: f32, cyclic: bool, interruptable: bool, rest_start: usize },
            Anm { loop_name: String, rest_start: usize },
        }
        let form = match ext {
            "kqs" | "dts" => {
                if !(7..=13).contains(&words.len()) {
                    self.note(format!("{at}: usage: loadAnim <name> <file.kqs|.dts> <animPos> <timeScale> <cyclic> <interruptable> [x y z [rx ry rz]]; nothing"));
                    return "1".into();
                }
                Form::Shape {
                    anim_pos: number_value(&words[3]) as f32,
                    time_scale: number_value(&words[4]) as f32,
                    cyclic: number_value(&words[5]) != 0.0,
                    interruptable: number_value(&words[6]) != 0.0,
                    rest_start: 7,
                }
            }
            "anm" => {
                if !(4..=10).contains(&words.len()) {
                    self.note(format!("{at}: usage: loadAnim <name> <file.anm> <loopName> [x y z [rx ry rz]]; nothing"));
                    return "1".into();
                }
                Form::Anm { loop_name: words[3].clone(), rest_start: 4 }
            }
            _ => {
                self.note(format!("{at}: loadAnim {raw_name} {file}: expected .kqs, .dts or .anm; nothing"));
                return "1".into();
            }
        };
        let name = if raw_name == "@" { self.items.next_name() } else { raw_name.clone() };
        let lower = name.to_ascii_lowercase();
        let live = self.known.contains(&lower) && !self.deleted.contains(&lower);
        if live || self.deleted_this_event.contains(&lower) {
            let why = if live { "a live object already has that name" } else { "its name was deleted in this same event and is not free yet" };
            self.note(format!("{at}: ERROR loadAnim {file}: {why} ({name}): refused"));
            return "1".into();
        }
        let rest_start = match &form {
            Form::Shape { rest_start, .. } | Form::Anm { rest_start, .. } => *rest_start,
        };
        let rest = &words[rest_start..];
        let num = |k: usize| rest.get(k).filter(|w| looks_like_number(w)).map_or(0.0, |w| number_value(w) as f32);
        let mut position = [num(0), num(1), num(2)];
        if position[2] == -1.0 || position[2] == -2.0 {
            match self.heights.as_ref().and_then(|h| h(position[0], position[1], position[2] == -1.0)) {
                Some(g) => position[2] = g,
                None => self.note(format!("{at}: loadAnim {name}: z {} at ({:.0}, {:.0}): no ground height known; kept", position[2], position[0], position[1])),
            }
        }
        let angles = [num(3), num(4), num(5)];
        let placement = Placement { rotation: kq8_data::objects::rotation(angles), position };
        let template_player = self.templates.get(&key).and_then(|t| match &t.kind {
            TemplateKind::Anim { player: p, .. } => Some((**p).clone()),
            TemplateKind::Still { .. } | TemplateKind::Trap(_) => None,
        });
        let fallback = |mov_name: &str, shape: &str, start: f32, speed: f32, repeat: bool, cut_short: bool| {
            let mut p = NamedAnimPlayer::new(
                &name,
                vec![crate::door::DoorMovement {
                    name: mov_name.to_string(),
                    shape: shape.to_string(),
                    start,
                    speed,
                    repeat,
                    cut_short,
                    play_time: 1.0,
                    frame_steps: vec![crate::door::identity(); 15],
                    first_in_file: true,
                    frame_parts: Vec::new(),
                    cues: Vec::new(),
                    transitions: Vec::new(),
                }],
                0,
                placement,
            );
            p.started_this_update = true;
            p
        };
        let mut player = match form {
            Form::Shape { anim_pos, time_scale, cyclic, interruptable, .. } => {
                let mut p = template_player.unwrap_or_else(|| fallback(crate::named_anim::STOP_NAME, &key, anim_pos, time_scale, cyclic, interruptable));
                if let Some(m) = p.movements.first_mut() {
                    m.name = crate::named_anim::STOP_NAME.to_string();
                    m.shape = key.clone();
                    m.start = anim_pos;
                    m.speed = time_scale;
                    m.repeat = cyclic;
                    m.cut_short = interruptable;
                }
                p.current = 0;
                p.current_name = crate::named_anim::STOP_NAME.to_string();
                p.phase = anim_pos;
                p.playing = time_scale != 0.0;
                p.cut_short = interruptable;
                p
            }
            Form::Anm { loop_name, .. } => {
                let mut p = template_player.unwrap_or_else(|| fallback(&loop_name, "", 0.0, 1.0, false, false));
                p.start(&loop_name);
                p
            }
        };
        player.name = name.clone();
        player.base = placement;
        player.once = true;
        player.delete_when_done = false;
        player.waiting = None;
        player.started_this_update = true;
        self.deleted.remove(&lower);
        self.switched_off.remove(&lower);
        self.known.insert(lower);
        self.anims.push(AnimObject { player, script: None, gone: false, character: None, translucency: None, boulder: None, lava_tile: None, push_tile: None });
        self.vars_out.push(("ObjectName".into(), name.clone()));
        self.note(format!(
            "{at}: loadAnim {name} {file}: KQAnimOnce at ({:.0}, {:.0}, {:.0}) turned ({:.3}, {:.3}, {:.3}) (script-commands.md rule 11)",
            position[0], position[1], position[2], angles[0], angles[1], angles[2]
        ));
        self.requests.push(Request::Spawn { file: key, name, placement, at: at.to_string() });
        "0".into()
    }

    /// Spawns auto-deleted `swmpgas.kqs` above a `KQSwampTile` (`tile-puzzle.md` rules 39–40).
    pub fn spawn_swamp_gas(&mut self, height_num: i32, tile_pos: [f32; 3], at: &str) -> String {
        let name = self.items.next_name();
        let lower = name.to_ascii_lowercase();
        let pos = [tile_pos[0], tile_pos[1], tile_pos[2] + crate::swamp_tile::gas_z_offset(height_num)];
        let placement = Placement::at(pos);
        let key = crate::swamp_tile::GAS_FILE;
        let template_player = self.templates.get(key).and_then(|t| match &t.kind {
            TemplateKind::Anim { player: p, .. } => Some((**p).clone()),
            TemplateKind::Still { .. } | TemplateKind::Trap(_) => None,
        });
        let mut player = template_player.unwrap_or_else(|| {
            let mut p = NamedAnimPlayer::new(
                &name,
                vec![crate::door::DoorMovement {
                    name: crate::named_anim::STOP_NAME.to_string(),
                    shape: key.to_string(),
                    start: 0.0,
                    speed: 1.0,
                    repeat: false,
                    cut_short: false,
                    play_time: 1.0,
                    frame_steps: vec![crate::door::identity(); 15],
                    first_in_file: true,
                    frame_parts: Vec::new(),
                    cues: Vec::new(),
                    transitions: Vec::new(),
                }],
                0,
                placement,
            );
            p.started_this_update = true;
            p
        });
        if let Some(m) = player.movements.first_mut() {
            m.speed = 1.0;
            m.repeat = false;
        }
        player.name = name.clone();
        player.base = placement;
        player.current = 0;
        player.phase = 0.0;
        player.playing = true;
        player.once = true;
        player.delete_when_done = true;
        player.waiting = None;
        player.started_this_update = true;
        self.deleted.remove(&lower);
        self.switched_off.remove(&lower);
        self.known.insert(lower);
        self.anims.push(AnimObject { player, script: None, gone: false, character: None, translucency: None, boulder: None, lava_tile: None, push_tile: None });
        self.requests.push(Request::Spawn { file: key.into(), name: name.clone(), placement, at: at.to_string() });
        name
    }

    /// Spawns a copy of prepared template `file` named `name` at `placement`
    /// (`false` if no such template exists; U-11 chain pieces also call this).
    pub(crate) fn spawn_template(&mut self, file: &str, name: &str, placement: Placement, at: &str) -> bool {
        let key = file.to_ascii_lowercase();
        let Some(t) = self.templates.get(&key).cloned() else { return false };
        self.spawn_prepared_copy(&key, t, name, placement, at, false);
        true
    }

    fn spawn_prepared_copy(&mut self, key: &str, t: Template, name: &str, placement: Placement, at: &str, set_object_name: bool) {
        let lower = name.to_ascii_lowercase();
        self.deleted.remove(&lower);
        self.switched_off.remove(&lower);
        // objects.md "Dithered objects" rule 8 (Q165): every class applies
        // its file's `dithered=` when it is added to the world.
        if t.dithered != 0 {
            self.dithered.insert(lower.clone(), t.dithered);
            self.note(format!("{at}: loadKQ {key}: {name} dithered={} from its file (objects.md \"Dithered objects\" rule 8)", t.dithered));
        } else {
            self.dithered.remove(&lower);
        }
        self.known.insert(lower);
        let what = match &t.kind {
            TemplateKind::Anim { player: p, click } => {
                let mut player = (**p).clone();
                player.name = name.to_string();
                player.base = placement;
                self.anims.push(AnimObject { player, script: t.script.clone(), gone: false, character: None, translucency: None, boulder: None, lava_tile: None, push_tile: None });
                if let Some(tc) = click {
                    let mut c = Clickable::plain(name, &t.class, tc.bounds.0, tc.bounds.1, placement, tc.collision_type);
                    c.script = t.script.clone();
                    c.accepts_inventory = tc.accepts_inventory.clone();
                    c.accept_all_items = tc.accept_all_items;
                    c.too_far_away_action = tc.too_far_away_action;
                    c.do_not_point_at = tc.do_not_point_at;
                    self.clickables.push(c);
                    "animated, with its box"
                } else {
                    "animated"
                }
            }
            TemplateKind::Still { bounds: Some((min, max)), collision_type, gravity } => {
                let mut c = Clickable::plain(name, &t.class, *min, *max, placement, *collision_type);
                c.script = t.script.clone();
                self.clickables.push(c);
                if let Some(g) = gravity {
                    let mover = crate::connor_mover::Mover::character(
                        placement.position,
                        true,
                        *min,
                        *max,
                        (*collision_type, g.collision_mask),
                        (g.step_up, g.step_down),
                        g.keep_on_ground,
                    );
                    self.still_movers.push((name.to_string(), g.collision_mask, Box::new(mover)));
                    "still, with its box and gravity"
                } else {
                    "still, with its box"
                }
            }
            TemplateKind::Still { bounds: None, .. } => "still, no box",
            TemplateKind::Trap(ts) => {
                let mut settings = (**ts).clone();
                settings.name = name.to_string();
                settings.position = placement.position;
                settings.rotation = placement.rotation;
                self.traps.push(crate::trap::Trap::new(settings));
                "trap"
            }
        };
        if set_object_name {
            let a = angles_of(&placement.rotation);
            let p = placement.position;
            let spec = format!("{key} {name} {} {} {} {} {} {}", p[0], p[1], p[2], a[0], a[1], a[2]);
            self.came_in.push((spec, name.to_string()));
            self.vars_out.push(("ObjectName".into(), name.to_string()));
        }
        let p = placement.position;
        if set_object_name {
            self.note(format!(
                "{at}: loadKQ {key}: a new copy {name} ({what}) at ({:.0}, {:.0}, {:.0}); $ObjectName = {name}{} (objects.md rules 2, 6)",
                p[0],
                p[1],
                p[2],
                if t.script.is_some() { "; its script gets Init now" } else { "; no script" }
            ));
        } else {
            self.note(format!("{at}: spawn_template {key}: a new copy {name} ({what}) at ({:.0}, {:.0}, {:.0})", p[0], p[1], p[2]));
        }
        self.requests.push(Request::Spawn { file: key.to_ascii_lowercase(), name: name.to_string(), placement, at: at.to_string() });
        if let Some(script) = t.script {
            self.calls_out.push((script, vec![name.to_string(), "Init".into()]));
        }
    }

    /// `deleteObject <name…>` (`clicking.md` rule 22): each named object
    /// is deleted at once: no longer clicked, collided with or drawn, and
    /// events to it are dropped. `0` when something was deleted; an unknown
    /// name prints an error (and leaves `1` if nothing was deleted). The
    /// original stops after the first name that exists; we delete every
    /// listed one ("Do not reproduce"; no data passes more than one).
    pub(super) fn delete_objects(&mut self, words: &[String], at: &str) -> String {
        if words.len() < 2 {
            self.note(format!("{at}: usage: deleteObject <object>"));
            return "1".into();
        }
        let mut any = false;
        for name in &words[1..] {
            if self.delete_one(name, at) {
                any = true;
            } else {
                self.note(format!("{at}: deleteObject: Object \"{name}\" doesn't exist"));
            }
        }
        if any { "0" } else { "1" }.into()
    }

    /// Deletes one object; `false` if there is no such object (or it was
    /// already deleted).
    pub(crate) fn delete_one(&mut self, name: &str, at: &str) -> bool {
        let key = name.to_ascii_lowercase();
        if self.deleted.contains(&key) {
            return false;
        }
        let prev_place = self.place_of(name);
        let same = |n: &str| n.eq_ignore_ascii_case(name);
        // An animated object stops playing; the rest as for its kind.
        let was_anim = if let Some(i) = self.anim_index(name).filter(|&i| !self.anims[i].gone) {
            self.anims[i].gone = true;
            true
        } else {
            false
        };
        self.still_movers.retain(|(n, _, _)| !same(n));
        // T4-5: runtime `KQEmitter` (`deleteObject lucfire`) can be spawned again later.
        if self.emitter_templates.values().any(|n| same(n)) {
            self.note(format!("{at}: deleteObject {name}: runtime emitter stopped (T4-5)"));
            self.requests.push(Request::StopEmitter { name: name.to_string(), at: at.to_string() });
            return true;
        }
        let what = if let Some(i) = self.items.index(name) {
            if self.items.objects[i].place == Place::Gone {
                return false;
            }
            self.items.objects[i].place = Place::Gone;
            let line = format!("{at}: deleteObject {name}: item gone");
            self.item_note(line);
            self.trap_visitor_deleted(name, "deleteObject");
            self.deleted_this_event.insert(key.clone());
            if let Some(p) = prev_place {
                self.deleted_this_event_places.insert(key.clone(), p);
            }
            self.deleted.insert(key);
            return true;
        } else if let Some(i) = self.object_index(name) {
            let o = &mut self.objects[i];
            (o.gone, o.hidden) = (true, true);
            "scripted object"
        } else if let Some(c) = self.clickables.iter_mut().find(|c| !c.gone && same(&c.name)) {
            c.gone = true;
            "clickable object"
        } else if let Some(i) = self.door_index(name) {
            self.doors[i].gone = true;
            "door"
        } else if let Some(i) = self.chest_index(name) {
            let c = &mut self.chests[i];
            (c.gone, c.hidden) = (true, true);
            "chest"
        } else if let Some(i) = self.trap_index(name) {
            self.traps[i].gone = true;
            "trap"
        } else if let Some(i) = self.river_control_index(name) {
            self.river_controls[i].gone = true;
            "river control"
        } else if let Some(i) = self.hazers.iter().position(|h| !h.gone && same(&h.name)) {
            if let Some(orig) = self.hazers[i].remove() {
                if (orig - self.current_haze_distance).abs() >= 0.5 {
                    self.current_haze_distance = orig;
                    self.requests.push(Request::SetHaze {
                        haze: orig,
                        at: format!("{at}: deleteObject {name}: hazer restores origHazeEdge {orig:.0} (object-lighting.md rule 23d)"),
                        quiet: false,
                    });
                }
            }
            "hazer"
        } else if let Some(b) = self.buildings.iter_mut().find(|b| same(&b.name)) {
            b.collision_type = 0;
            "building (not clicked any more; its solid space for Connor and the camera stays: not built)"
        } else if was_anim {
            "animated object"
        } else if self.known.contains(&key) {
            "placed object"
        } else {
            return false;
        };
        self.note(format!("{at}: deleteObject {name}: {what} deleted (not drawn, not clickable, no collision; events to it dropped)"));
        self.trap_visitor_deleted(name, "deleteObject");
        self.requests.push(Request::Delete { name: name.to_string(), at: at.to_string() });
        self.deleted_this_event.insert(key.clone());
        if let Some(p) = prev_place {
            self.deleted_this_event_places.insert(key.clone(), p);
        }
        self.deleted.insert(key.clone());
        if let Some((file_key, orig_name, script)) = self.loaded_dormant.get(&key).cloned() {
            self.dormant.entry(file_key).or_insert((orig_name, script));
        }
        true
    }

    /// Whether `name` was deleted (events to it are dropped).
    pub(crate) fn is_gone(&self, name: &str) -> bool {
        self.deleted.contains(&name.to_ascii_lowercase())
    }

    /// Whether `name` was deleted (`deleteObject`, including prior saves/visits).
    pub fn is_deleted(&self, name: &str) -> bool {
        self.is_gone(name) || self.prior_gone.contains(&name.to_ascii_lowercase())
    }

    /// Whether `name`'s collider is out of the collision world now
    /// (`object-lighting.md` rule 41).
    pub fn is_switched_off(&self, name: &str) -> bool {
        self.switched_off.contains(&name.to_ascii_lowercase())
    }

    /// Whether placed object `name` is hidden now: a script's `setHidden`
    /// wins over its file's `hidden=` (`file_hidden`); scripted objects,
    /// chests and items as [`Self::is_hidden`].
    pub fn hidden_now(&self, name: &str, file_hidden: bool) -> bool {
        if let Some(h) = self.plain_hidden.get(&name.to_ascii_lowercase()) {
            return *h;
        }
        // M5 5g-7: a tracked object starts from its file's `hidden=`, so
        // its own state wins (`wizchest1` shown by `setHidden 0`).
        if self.object_index(name).is_some() || self.chest_index(name).is_some() || self.items.get(name).is_some() {
            return self.is_hidden(name);
        }
        file_hidden
    }

    /// Whether `name` is hidden now (scripted objects, chests, items;
    /// `objects.md` "Hidden objects"). Other objects: `false` (their
    /// hiding is fixed at load and known to the caller).
    pub fn is_hidden(&self, name: &str) -> bool {
        if let Some(i) = self.object_index(name) {
            return self.objects[i].hidden;
        }
        if let Some(i) = self.chest_index(name) {
            return self.chests[i].hidden;
        }
        self.items.get(name).is_some_and(|o| o.hidden)
    }

}
