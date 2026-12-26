//! Sound effects in the viewer (M3 step 3h-2): takes the sounds the
//! world's objects and scripts start (`kq8-core` `active.rs`), finds and
//! decodes their files (`kq8-data` `aud.rs`, `sound.md` rule 13), runs
//! the rules each frame (`kq8-core` `sound.rs`) with Connor's position and
//! the drawn camera's axes, and hands the orders to the mixer and sound
//! card (`kq8-audio`). Everything goes to `kq8-artifacts/logs/sound.log`.
//! World music (M3 step 3h-5): the world's music object starts its tune on
//! the first frame and takes the scripts' requests (`kq8-core` `music.rs`).

use std::collections::HashMap;
use std::sync::Arc;

use bevy::prelude::*;
use kq8_audio::{Command, Output};
use kq8_core::music::Music;
use kq8_core::sound::{Audible, Ears, Found, Groups, Order, SoundSystem, Start, View, GROUPS};
use kq8_data::aud::{self, Sound};
use kq8_data::GameDir;

use crate::connor_view::ConnorSim;
use crate::door_view::DoorSim;
use crate::log::Log;
use crate::object_light::ObjectLight;
use crate::UNITS_PER_METRE;

/// Reserved mixer voice ID used for AVI/movie audio playback so it never
/// collides with `SoundSystem`'s sequential IDs.
const MOVIE_VOICE_ID: u64 = u64::MAX - 1;

/// A file found and decoded, or why not, by lower-case sound name.
type Cached = Result<(Arc<Sound>, String), String>;

#[derive(Resource)]
pub struct SoundSim {
    system: SoundSystem,
    /// The world's sound objects (M3 step 3h-3).
    audibles: Vec<Audible>,
    /// The world's music object (M3 step 3h-5); `None`: requests ignored.
    music: Option<Music>,
    output: Option<Output>,
    cache: HashMap<String, Cached>,
    game: GameDir,
    world: String,
    log: Log,
    frames: u64,
    /// Speech (M4 4a-3): each playing line's sound id.
    voices: HashMap<u64, u64>,
    /// Handle-based looping sounds from core (`KQWeepBolt::suckSound`, U-11).
    loops: HashMap<u64, u64>,
    /// Main menu one-shot sounds queued in group 1 (`main-menu.md` rules 15, 18, 19).
    menu_starts: Vec<Start>,
    /// Main menu theme music (`theme.aud`, group 4; `main-menu.md` rules 8, 9).
    menu_theme: Option<u64>,
    want_menu_theme: bool,
}

impl SoundSim {
    pub fn output_off(&self) -> bool {
        self.output.is_none()
    }

    /// Current world-music tune stack, bottom first (`KQMusic`, `savefile.md` rule 12).
    pub fn music_stack(&self) -> Option<Vec<String>> {
        self.music
            .as_ref()
            .map(|m| m.tunes.iter().map(|t| t.name.clone()).collect())
    }

    /// Pauses or resumes world sound groups 0, 2, 3, and 5 (`sound.md` rule 54,
    /// `main-menu.md` rules 7.2, 8, 9).
    pub fn set_game_paused(&mut self, paused: bool) {
        self.system.set_game_paused(paused);
    }

    /// Plays a decoded movie soundtrack directly through `kq8-audio`.
    pub fn start_movie_audio(&mut self, sound: Arc<Sound>, label: &str) {
        let frames = self.frames;
        let secs = sound.seconds();
        let (rate, channels) = (sound.rate, sound.channels);
        self.log.detail(format!(
            "frame {frames} movie audio start: {label} ({rate} Hz, {channels} ch, {secs:.2} s)"
        ));
        if let Some(out) = &self.output {
            out.send([
                Command::Stop { id: MOVIE_VOICE_ID },
                Command::Start {
                    id: MOVIE_VOICE_ID,
                    sound,
                    looping: false,
                    gains: [1.0, 1.0],
                },
            ]);
        }
    }

    /// Stops any active movie soundtrack playing through `kq8-audio`.
    pub fn stop_movie_audio(&mut self) {
        if let Some(out) = &self.output {
            out.send([Command::Stop { id: MOVIE_VOICE_ID }]);
        }
    }

    /// Queues a menu sound effect (`click.aud`, `intrface.aud`) in group 1.
    pub fn play_menu_sound(&mut self, file: &str, why: String) {
        self.menu_starts.push(Start::menu_one_shot(file, why));
    }

    /// Starts `theme.aud` in group 4 at full loudness with no fade-in (`main-menu.md` rule 8).
    pub fn start_menu_theme(&mut self) {
        if let Some(id) = self.menu_theme.take() {
            if self.system.is_playing(id) {
                self.system.stop(id, "restarting menu theme");
            }
        }
        self.want_menu_theme = true;
    }

    /// Fades `theme.aud` out over 1 s at 1.0 / s (`main-menu.md` rule 9).
    pub fn fade_menu_theme(&mut self) {
        self.want_menu_theme = false;
        if let Some(id) = self.menu_theme {
            if self.system.is_playing(id) {
                self.system.fade(id, 0.0, kq8_core::sound::MENU_THEME_FADE_RATE);
            }
        }
    }

    /// Updates Music, SFX, and Speech group sliders live (`submenus.md` rule 14).
    pub fn set_group_volumes(&mut self, music: f32, sfx: f32, speech: f32) {
        self.system.set_sliders(music, sfx, speech);
    }

    /// Mutes SFX (`0..=2`) and speech (`3`) for world load / save restore,
    /// leaving music (`4..=5`) untouched (`interface.md` rule 26a, Q209 a).
    pub fn mute_for_world_load(&mut self) {
        if self.system.is_world_load_muted() {
            return;
        }
        self.system.mute_for_world_load();
        let frame = self.frames;
        for line in self.system.log.drain(..) {
            self.log.detail(format!("frame {frame} {line}"));
        }
    }

    /// Restores SFX (`0..=2`) and speech (`3`) sliders saved by
    /// [`Self::mute_for_world_load`] (`interface.md` rule 26a, Q209 a).
    pub fn restore_after_world_load(&mut self) {
        if !self.system.is_world_load_muted() {
            return;
        }
        self.system.restore_after_world_load();
        let frame = self.frames;
        for line in self.system.log.drain(..) {
            self.log.detail(format!("frame {frame} {line}"));
        }
    }

    /// Whether SFX and speech are currently muted for world load / restore.
    pub fn is_world_load_muted(&self) -> bool {
        self.system.is_world_load_muted()
    }

    /// Number of frames `sound_step` has run for this world's `SoundSim`.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// A sound object prepared for a script's `loadKQ` comes into the
    /// world (M3 3k-4): it plays as any other from now on.
    pub fn wake(&mut self, name: &str) -> bool {
        let mut found = false;
        for a in self.audibles.iter_mut().filter(|a| a.name.eq_ignore_ascii_case(name)) {
            a.wake();
            found = true;
        }
        found
    }

    /// Reads the sliders from `MASK/Options.cs` and, if `on`, opens the
    /// sound card. Without a card the rules and the log still run.
    pub fn new(game: &GameDir, world: &str, on: bool, audibles: Vec<Audible>, music: Option<Music>) -> Option<SoundSim> {
        let mut log = match Log::create("sound") {
            Ok(l) => l,
            Err(e) => {
                eprintln!("sound: cannot create sound.log: {e}");
                return None;
            }
        };
        log.detail(format!("world {world}; rules from docs/behaviour/sound.md (M3 step 3h-2)"));
        let mut groups = Groups::default();
        match crate::menu_view::read_user_or_game(game, "Options.cs") {
            Some(bytes) => {
                for line in groups.apply_script(&bytes) {
                    log.detail(format!("Options.cs: {line}"));
                }
            }
            None => log.detail("Options.cs not found: every group at 1 (rule 52)"),
        }
        let values: Vec<String> = (0..GROUPS).map(|g| format!("{g}: {:.2}", groups.loudness(g))).collect();
        log.summary(format!("sound: group loudness {}", values.join(", ")));
        let output = if on {
            match Output::open() {
                Ok(o) => {
                    log.summary(format!("sound: output {}", o.description));
                    Some(o)
                }
                Err(e) => {
                    log.summary(format!("sound: no output ({e}); the rules and this log still run"));
                    None
                }
            }
        } else {
            log.summary("sound: output off (--sound off); the rules and this log still run");
            None
        };
        log.summary(format!("sound: {} sound objects (KQAudibleObject)", audibles.len()));
        match &music {
            Some(m) => log.summary(format!("sound: music object {} with [{}] (rule 57)", m.object, m.names().join(", "))),
            None => log.summary("sound: no music object; KQMusic requests will be ignored (rule 57f)"),
        }
        Some(SoundSim {
            system: SoundSystem::new(groups),
            audibles,
            music,
            output,
            cache: HashMap::new(),
            game: game.clone(),
            world: world.to_string(),
            log,
            frames: 0,
            voices: HashMap::new(),
            loops: HashMap::new(),
            menu_starts: Vec::new(),
            menu_theme: None,
            want_menu_theme: false,
        })
    }
}

/// The decoded file for a sound name, looked up once.
fn load(cache: &mut HashMap<String, Cached>, game: &GameDir, world: &str, name: &str) -> Cached {
    let key = name.to_ascii_lowercase();
    if let Some(c) = cache.get(&key) {
        return c.clone();
    }
    let got = match aud::find(game, world, name) {
        None => Err(format!("'{name}' not found (tried {})", aud::name_variants(name).join(", "))),
        Some(path) => {
            let rel = path.strip_prefix(game.root()).unwrap_or(&path).to_string_lossy().replace('\\', "/");
            match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| aud::parse(&b)) {
                Ok(s) => Ok((Arc::new(s), rel)),
                Err(e) => Err(format!("{rel}: {e}")),
            }
        }
    };
    cache.insert(key, got.clone());
    got
}

fn found(c: &Cached) -> Result<Found, String> {
    c.as_ref().map(|(snd, path)| Found { path: path.clone(), seconds: snd.seconds() }).map_err(Clone::clone)
}

/// Game-space point from a Bevy one (the inverse of `to_bevy` with centre
/// 0: (x, y, z) -> (x, -z, y), metres to units).
fn to_game(v: Vec3) -> [f32; 3] {
    [v.x * UNITS_PER_METRE, -v.z * UNITS_PER_METRE, v.y * UNITS_PER_METRE]
}

fn direction_to_game(v: Vec3) -> [f32; 3] {
    [v.x, -v.z, v.y]
}

/// Each frame, after the camera is placed: start what the world asked for,
/// redo the placed sounds, send the orders.
pub fn sound_step(
    sim: Option<ResMut<SoundSim>>,
    doors: Option<ResMut<DoorSim>>,
    connor: Option<ResMut<ConnorSim>>,
    camera: Query<&Transform, With<Camera3d>>,
    light: Option<Res<ObjectLight>>,
    speech: Option<ResMut<crate::talk_view::Speech>>,
    rules: Option<Res<crate::draw_distance::ActiveRules>>,
    time: Res<Time<Real>>,
) {
    let Some(mut sim) = sim else { return };
    let sim = &mut *sim;
    sim.frames += 1;
    let view = match camera.single() {
        Ok(cam) => View {
            position: to_game(cam.translation),
            right: direction_to_game(*cam.right()),
            forward: direction_to_game(*cam.forward()),
        },
        Err(_) => View {
            position: [0.0; 3],
            right: [1.0, 0.0, 0.0],
            forward: [0.0, 1.0, 0.0],
        },
    };
    // Rule 28: distance from Connor; no Connor in this world: the camera.
    let mut connor = connor;
    let listener = connor.as_ref().map_or(view.position, |c| c.mover.position);
    let ears = Ears { listener, view };
    // Advance already-playing sounds by the time elapsed since the previous
    // frame BEFORE starting this frame's new sounds, so a slow spawn/load
    // frame is never charged against sounds that only start at the end of it.
    sim.system.update(time.delta_secs_f64(), &ears);
    let mut decoded: HashMap<String, Arc<Sound>> = HashMap::new();
    let (game, world) = (&sim.game, sim.world.as_str());

    // Menu sounds (group 1) and menu theme (group 4) play even while the game is paused.
    for s in std::mem::take(&mut sim.menu_starts) {
        let file = load(&mut sim.cache, game, world, &s.name);
        if let Ok((snd, _)) = &file {
            decoded.insert(s.name.clone(), snd.clone());
        }
        sim.system.start(&s, found(&file), &ears);
    }
    if std::mem::take(&mut sim.want_menu_theme) {
        let s = Start::menu_theme(kq8_core::main_menu::THEME_MUSIC, "main menu shown (main-menu.md rule 8)".into());
        let file = load(&mut sim.cache, game, world, &s.name);
        if let Ok((snd, _)) = &file {
            decoded.insert(s.name.clone(), snd.clone());
        }
        sim.menu_theme = sim.system.start(&s, found(&file), &ears);
    }

    if !sim.system.is_game_paused() {
        let mut doors = doors;
        let mut starts = doors.as_mut().map(|d| std::mem::take(&mut d.active.world.sounds)).unwrap_or_default();
        // Connor's own cues: footsteps and playsound (M3 3h-4).
        starts.extend(connor.as_mut().map(|c| std::mem::take(&mut c.sounds)).unwrap_or_default());
        for s in &starts {
            let file = load(&mut sim.cache, game, world, &s.name);
            if let Ok((snd, _)) = &file {
                decoded.insert(s.name.clone(), snd.clone());
            }
            sim.system.start(s, found(&file), &ears);
        }
        if let Some(d) = doors.as_deref_mut() {
            for order in std::mem::take(&mut d.active.world.loop_sounds) {
                match order {
                    kq8_core::sound::LoopOrder::Start { id, start } => {
                        let file = load(&mut sim.cache, game, world, &start.name);
                        if let Ok((snd, _)) = &file {
                            decoded.insert(start.name.clone(), snd.clone());
                        }
                        if let Some(sid) = sim.system.start(&start, found(&file), &ears) {
                            sim.loops.insert(id, sid);
                        }
                    }
                    kq8_core::sound::LoopOrder::Stop { id, why } => {
                        if let Some(sid) = sim.loops.remove(&id) {
                            sim.system.stop(sid, &why);
                        }
                    }
                }
            }
        }
        // Speech (M4 4a-3, talking.md rules 10-11, 15): the voices, then the
        // ducking of groups 0, 2, 5 while a line plays.
        if let Some(mut speech) = speech {
            use crate::talk_view::VoiceOrder;
            for order in std::mem::take(&mut speech.voices) {
                match order {
                    VoiceOrder::Start { line, path, at, why } => {
                        let file = load(&mut sim.cache, game, world, &path);
                        if let Ok((snd, _)) = &file {
                            decoded.insert(path.clone(), snd.clone());
                        }
                        if let Some(id) = sim.system.start(&Start::speech(&path, at, why), found(&file), &ears) {
                            sim.voices.insert(line, id);
                        }
                    }
                    VoiceOrder::Stop { line } => {
                        if let Some(id) = sim.voices.remove(&line) {
                            sim.system.stop(id, &format!("line #{line} cut short (clearSpeak or a press, talking.md rules 15-16)"));
                        }
                    }
                }
            }
            sim.system.set_ducking(speech.ducking);
            let system = &sim.system;
            sim.voices.retain(|_, id| system.is_playing(*id));
        }
        // Sound objects (M3 3h-3): on while near or far (rules 46-47), stopped
        // by deleteObject (rule 48). Respects `makeActive` and `setActiveCamera`
        // (`object-lighting.md` rule 42).
        let base_visible = light.map_or(kq8_data::haze::NO_TERRAIN_VISIBLE_DISTANCE, |l| l.haze.visible);
        let distance_from = if rules.as_ref().is_some_and(|r| r.camera) {
            ears.view.position
        } else {
            ears.listener
        };
        for a in &mut sim.audibles {
            let deleted = doors.as_ref().is_some_and(|d| d.active.world.is_deleted(&a.name));
            let always_near = rules.as_ref().is_some_and(|r| r.always_near.contains(&a.name.to_ascii_lowercase()));
            let visible = if always_near { f32::INFINITY } else { base_visible };
            let (cache, decoded) = (&mut sim.cache, &mut decoded);
            a.update_with_ref(&mut sim.system, &ears, distance_from, visible, deleted, &mut |name| {
                let file = load(cache, game, world, name);
                if let Ok((snd, _)) = &file {
                    decoded.insert(name.to_string(), snd.clone());
                }
                found(&file)
            });
        }
        // World music (M3 3h-5): the tune on the first frame (rule 57b), then
        // the scripts' requests now due (rule 57f).
        let requests = doors.as_mut().map(|d| std::mem::take(&mut d.active.world.music)).unwrap_or_default();
        let mut music_lines = Vec::new();
        if let Some(m) = &mut sim.music {
            let (cache, decoded, system) = (&mut sim.cache, &mut decoded, &mut sim.system);
            let mut file = |name: &str| {
                let file = load(cache, game, world, name);
                if let Ok((snd, _)) = &file {
                    decoded.insert(name.to_string(), snd.clone());
                }
                found(&file)
            };
            m.enter(system, &ears, &mut file);
            for r in &requests {
                music_lines.push(m.apply(r, system, &ears, &mut file));
            }
        } else {
            music_lines.extend(requests.iter().map(|r| format!("{}: no music object in this world; ignored (rule 57f)", r.describe())));
        }
        for line in music_lines {
            sim.system.log.push(format!("music: {line}"));
        }
    }
    // Apply any ducking, level or placement updates from this frame without
    // advancing playback time again.
    sim.system.update(0.0, &ears);
    let orders = std::mem::take(&mut sim.system.orders);
    let lines = std::mem::take(&mut sim.system.log);
    let frame = sim.frames;
    for line in lines {
        sim.log.detail(format!("frame {frame} {line}"));
    }
    if let Some(out) = &sim.output {
        let commands = orders.into_iter().filter_map(|o| match o {
            Order::Start { id, name, looping, gains } => decoded.get(&name).map(|sound| Command::Start { id, sound: sound.clone(), looping, gains }),
            Order::Gains { id, gains } => Some(Command::Gains { id, gains }),
            Order::Pause { id } => Some(Command::Pause { id }),
            Order::Resume { id } => Some(Command::Resume { id }),
            Order::Stop { id } => Some(Command::Stop { id }),
        });
        out.send(commands);
    }
}
