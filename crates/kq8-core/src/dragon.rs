//! IceWorld's two-headed Ice Dragon (`KQDragonHead` and `KQDragonBody`),
//! Batch 6 (`docs/behaviour/fighting.md` section 7c).

use crate::world::{AnimObject, Request, TemplateKind, WorldState};
use crate::talk::CONNOR;
use crate::character::State;
use crate::fight::{FLAME_SWORD, HitKind};
use crate::named_anim::NamedAnimPlayer;
use crate::weapons::WeaponMode;

/// World object names for the IceWorld Ice Dragon encounter (`fighting.md` 7c).
pub const DRAGON_BODY_NAME: &str = "dragbody";
pub const DRAGON_LEFT_NAME: &str = "draglhed";
pub const DRAGON_RIGHT_NAME: &str = "dragrhed";
pub const DRAGON_WALL_NAME: &str = "dragwall";
pub const DRAGON_CORPSE_BOX: &str = "dragdbox.kq";
pub const DRAGON_CUT_LEFT: &str = "dl_cut.kqs";
pub const DRAGON_CUT_RIGHT: &str = "dr_cut.kqs";

/// Collision restored when a severed `KQDragonHead` finishes `rebirth` (`fighting.md` 7c).
pub const DRAGON_RESURFACE_TYPE: u32 = 0x42;
pub const DRAGON_RESURFACE_MASK: u32 = 0x201f;

/// Fixed cooldown (s) after starting a bite or fire-breath attack (`fighting.md` 7c).
pub const DRAGON_ATTACK_COOLDOWN: f64 = 5.0;

/// Per-instance state for `KQDragonHead` (`fighting.md` 7c).
#[derive(Debug, Clone)]
pub struct DragonHead {
    pub dead_pause: f32,
    pub bite_rad: f32,
    pub fire_file: Option<String>,
    pub orig_health: i64,
    pub cauterized: bool,
    pub cut_pending: bool,
    pub regrow_at: Option<f64>,
    pub rebirthing: bool,
    pub last_attack_fire: bool,
}

impl DragonHead {
    pub fn new(dead_pause: f32, bite_rad: f32, fire_file: Option<String>, orig_health: i64) -> Self {
        DragonHead {
            dead_pause,
            bite_rad,
            fire_file,
            orig_health,
            cauterized: false,
            cut_pending: false,
            regrow_at: None,
            rebirthing: false,
            last_attack_fire: false,
        }
    }
}

/// Which cut-head `.kqs` animation belongs to this dragon head (`dl_cut.kqs` / `dr_cut.kqs`).
pub fn dragon_cut_file(head_name: &str) -> &'static str {
    if head_name.to_ascii_lowercase().starts_with("dragl") {
        DRAGON_CUT_LEFT
    } else {
        DRAGON_CUT_RIGHT
    }
}

impl WorldState {
    /// `KQDragonHead` death (`fighting.md` 7c): turns off collision and gravity, checks Flame Sword
    /// (ID 1110) + melee mode (`doMode == 0`) to play `synge` (cauterized) or `lopt`, and spawns a
    /// temporary `KQAnimOnce` playing `dl_cut.kqs`/`dr_cut.kqs` that sends `Cue 300` on end.
    pub(crate) fn dragon_head_dies(&mut self, j: usize, kind: HitKind, now: f64) {
        let weapon_cauterizes = self.weapon_mode == WeaponMode::Hand && self.items.count(CONNOR, FLAME_SWORD) > 0;
        let (head_name, placement, home, fire_note, speak_cauterize) = {
            let a = &mut self.anims[j];
            let name = a.player.name.clone();
            let Some(c) = a.character.as_deref_mut() else { return };
            let Some(dh) = c.dragon_head.as_mut() else { return };
            if c.fight.as_ref().is_some_and(|f| f.dying.is_some()) || dh.cut_pending {
                return;
            }
            if let Some(f) = c.fight.as_mut() {
                f.stats.0[0] = 0;
                f.last_kind = Some(kind);
                f.flinching = None;
                // Keep `dying` set so hits during lopt/synge cannot re-kill, while `None` prevents
                // ordinary `death_ended` from deleting the head when lopt/synge loops.
                f.dying = Some(None);
            }
            c.special_hold = false;
            c.state = State::Die;
            c.gravity = false;
            c.collision_type = 0;
            c.collision_mask = 0;
            c.turn_to = None;
            let home = c.ai.as_ref().map(|ai| ai.home);
            if let Some(ai) = c.ai.as_mut() {
                ai.active = false;
                ai.alarmed = false;
                ai.hunting = false;
                ai.on_way_home = false;
            }
            if let Some(h) = home {
                a.player.base.position = h;
            }
            dh.cauterized = weapon_cauterizes;
            dh.cut_pending = true;
            dh.regrow_at = None;
            dh.rebirthing = false;
            let anim = if weapon_cauterizes { "synge" } else { "lopt" };
            let st = a.player.start(anim);
            let speak_cauterize = weapon_cauterizes && !self.dragon_cauterize_spoken;
            (
                name,
                a.player.base,
                home,
                format!(
                    "dies (fighting.md 7c): Flame Sword melee cauterize={weapon_cauterizes}; '{anim}' starts{}; collision 0/0, gravity off",
                    if st.unknown { " (not in list)" } else { "" }
                ),
                speak_cauterize,
            )
        };
        let _ = home;
        self.active_list.retain(|n| !n.eq_ignore_ascii_case(&head_name));
        let cut_name = self.spawn_dragon_cut(&head_name, placement);
        self.fight_note(&head_name, format!("{fire_note}; spawned cut '{cut_name}' with getEndLoop -> {head_name} (Cue 300) at now={now:.3}"));
        if speak_cauterize {
            self.dragon_cauterize_spoken = true;
            let words: Vec<String> = ["KQMonster::speak", CONNOR, CONNOR, "6000", "35", "14", "106", "1", "1"]
                .into_iter()
                .map(str::to_string)
                .collect();
            self.speak(&words, &format!("{head_name} cauterized"));
        }
    }

    fn spawn_dragon_cut(&mut self, head_name: &str, placement: crate::collide::Placement) -> String {
        let name = self.items.next_name();
        let lower = name.to_ascii_lowercase();
        let key = dragon_cut_file(head_name);
        let template_player = self.templates.get(key).and_then(|t| match &t.kind {
            TemplateKind::Anim { player: p, .. } => Some(p.as_ref().clone()),
            TemplateKind::Still { .. } | TemplateKind::Trap(_) => None,
        });
        let mut player = template_player.unwrap_or_else(|| {
            let mut p = NamedAnimPlayer::new(
                &name,
                vec![crate::door::DoorMovement {
                    name: "die".to_string(),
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
        self.known.insert(lower.clone());
        self.end_loop_listeners.insert(lower, head_name.to_string());
        self.anims.push(AnimObject {
            player,
            script: None,
            gone: false,
            character: None,
            translucency: None,
            boulder: None,
            lava_tile: None,
            push_tile: None,
        });
        self.requests.push(Request::Spawn {
            file: key.to_string(),
            name: name.clone(),
            placement,
            at: format!("KQDragonHead {head_name} cut"),
        });
        name
    }

    /// `Cue 300` on `KQDragonHead` when `dl_cut.kqs`/`dr_cut.kqs` finishes (`fighting.md` 7c).
    pub(crate) fn dragon_head_cut_ended(&mut self, j: usize, now: f64) {
        let (head_name, cauterized, regrow_delay) = {
            let a = &mut self.anims[j];
            let Some(c) = a.character.as_deref_mut() else { return };
            let Some(dh) = c.dragon_head.as_mut() else { return };
            if !dh.cut_pending {
                return;
            }
            dh.cut_pending = false;
            if !dh.cauterized {
                dh.regrow_at = Some(now + f64::from(dh.dead_pause));
            }
            (a.player.name.clone(), dh.cauterized, dh.dead_pause)
        };
        if !cauterized {
            self.fight_note(
                &head_name,
                format!("Cue 300 cut ended: NOT cauterized -> regrowth scheduled at {:.2} (now + deadPause {regrow_delay} s; fighting.md 7c)", now + f64::from(regrow_delay)),
            );
            return;
        }
        self.dragon_cauterized_count += 1;
        let count = self.dragon_cauterized_count;
        self.fight_note(&head_name, format!("Cue 300 cut ended: CAUTERIZED ({count}/2; fighting.md 7c)"));
        if count < 2 {
            return;
        }
        let at = format!("KQDragonHead both cauterized ({head_name})");
        let icon_words: Vec<String> = ["addMapIcon", "ic_cave.bmp", "48", "42"].into_iter().map(str::to_string).collect();
        self.map_command(&icon_words, &at);
        if let Some(bi) = self.character_index(DRAGON_BODY_NAME) {
            if !self.anims[bi].gone {
                self.character_dies(bi, HitKind::Normal, false);
            }
        }
        let load_words: Vec<String> = ["loadKQ", DRAGON_CORPSE_BOX].into_iter().map(str::to_string).collect();
        self.load_kq(&load_words, &at);
        self.delete_one(DRAGON_LEFT_NAME, &at);
        self.delete_one(DRAGON_RIGHT_NAME, &at);
        self.delete_one(DRAGON_WALL_NAME, &at);
        self.fight_note(
            DRAGON_BODY_NAME,
            format!("both dragon heads cauterized (fighting.md 7c): ic_cave.bmp added at (48, 42), {DRAGON_BODY_NAME} dying, {DRAGON_CORPSE_BOX} loaded, heads & {DRAGON_WALL_NAME} deleted"),
        );
    }

    /// Wakes severed non-cauterized `KQDragonHead` instances once `deadPause` elapses (`fighting.md` 7c).
    pub(crate) fn dragon_regrow_step(&mut self, now: f64) {
        let mut due = Vec::new();
        for (i, a) in self.anims.iter().enumerate() {
            if a.gone {
                continue;
            }
            if let Some(t) = a.character.as_deref().and_then(|c| c.dragon_head.as_ref()).and_then(|dh| dh.regrow_at) {
                if now + 1e-6 >= t {
                    due.push(i);
                }
            }
        }
        for i in due {
            let speak_regrow = !self.dragon_regrow_spoken;
            let (name, health) = {
                let a = &mut self.anims[i];
                let name = a.player.name.clone();
                let c = a.character.as_deref_mut().unwrap();
                let dh = c.dragon_head.as_mut().unwrap();
                dh.regrow_at = None;
                dh.rebirthing = true;
                let health = dh.orig_health;
                if let Some(f) = c.fight.as_mut() {
                    f.stats.0[0] = health;
                    f.dying = None;
                    f.last_kind = None;
                }
                if let Some(ai) = c.ai.as_ref() {
                    a.player.base.position = ai.home;
                }
                let st = a.player.start("rebirth");
                let _ = st;
                (name, health)
            };
            self.fight_note(&name, format!("deadPause elapsed: 'rebirth' starts, health restored to {health} (fighting.md 7c)"));
            if speak_regrow {
                self.dragon_regrow_spoken = true;
                let words: Vec<String> = ["KQMonster::speak", CONNOR, CONNOR, "6000", "35", "12", "105", "1", "1"]
                    .into_iter()
                    .map(str::to_string)
                    .collect();
                self.speak(&words, &format!("{name} regrows"));
            }
        }
    }

    /// Completes `KQDragonHead` `rebirth` when the animation ends (`fighting.md` 7c).
    pub(crate) fn dragon_head_rebirth_ended(&mut self, j: usize, now: f64) -> bool {
        let a = &mut self.anims[j];
        let Some(c) = a.character.as_deref_mut() else { return false };
        let Some(dh) = c.dragon_head.as_mut() else { return false };
        if !dh.rebirthing {
            return false;
        }
        dh.rebirthing = false;
        c.collision_type = DRAGON_RESURFACE_TYPE;
        c.collision_mask = DRAGON_RESURFACE_MASK;
        if let Some(ai) = c.ai.as_ref() {
            a.player.base.position = ai.home;
        }
        c.state = State::None;
        let w = c.set_state(&mut a.player, "Wait", &[], now);
        let name = a.player.name.clone();
        self.fight_note(
            &name,
            format!("rebirth ended (fighting.md 7c): collision 0x{DRAGON_RESURFACE_TYPE:x}/0x{DRAGON_RESURFACE_MASK:x} restored; {w}"),
        );
        true
    }
}
