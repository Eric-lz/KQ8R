//! `kq8-viewer`: shows a world's ground (M1 step 2) or one KQ8 model
//! (M1 step 1) in a window.
//!
//! Usage (`--help` prints the full list of options; `--world` with no
//! name lists the worlds):
//!   kq8-viewer [--world <World>] [--game DIR] [--frames N] [--lift N] [--hold F,T,R[,N|,FROM,N]] [--jump N] [--turn N[,1|-1]]
//!              [--at X,Y,H] [--light x1|x2|off] [--renderer auto|vulkan|dx12]
//!   kq8-viewer --model <model.kqs> [--world <World>] [--palette <file>]
//!              [--game DIR] [--frames N]
//!
//! With no `--model`, the world's ground is shown (the default). `--terrain`
//! is still accepted and does nothing, so older commands keep working.
//! Defaults: world `Daventry`, the world's own palette. `--frames N` closes
//! the window by itself after N frames.
//! Model: left-drag to turn around the model, wheel to zoom; arrows turn,
//! R resets the view. Ground: W/A/S/D fly, Q/E down/up, Shift faster,
//! hold the right mouse button to look around, H shows/hides invisible
//! objects (green: no model, orange: a character whose movement list could
//! not be read; since M4 4d-2 characters are drawn). Connor (M2): keys
//! from Connor.sae (arrows walk/turn, End run on/off); the game camera
//! follows him (right mouse swing/zoom, Shift, Page Up/Down tilt, Home,
//! F11 fixed distance; keys from Camera.sae); F5 switches to the free
//! camera and back; F6 teleports Connor to the camera; F7 / F8 lift him
//! 5,000 / 2,000 to test falling.
//! `--at X,Y,H` starts him on the ground at X, Y facing heading H (radians).
//! Doors (M3): left click on a door uses it (play cursor); `--click NAME,N`
//! clicks object NAME before update N + 1, `--item TYPE` puts an item of
//! that type in Connor's hand (tests). Emitters (M3 step 3b): falling
//! leaves and drips, logged to effects.log; flowing water squares, logged
//! to ground_anim.log. Ground light (M1 step 4): `--light` sets the start
//! (default x1). Models are lit by the world's ambient light and sun
//! (M1 step 5b, `object_light`), buildings by their `.dil` light maps
//! (M1 step 5c, `building_light`). Haze (M1 step 6): objects fade into the
//! haze colour with distance from the camera (`--haze on|off`; toggle in
//! F10 debug menu). `--renderer auto|vulkan|dx12` picks the graphics API
//! (default auto). `--dynamic on|off` stands in for `Options.cs`'s
//! `useDynamicLighting` (M1 7d). Esc quits.
//!
//! What is deliberately simple here (see docs/DESIGN.md, M1 step 1b):
//! no animation in the model view. Back faces are hidden as in the original
//! (docs/behaviour/models-and-textures.md, Q2).

#![cfg_attr(all(windows, feature = "no-console"), windows_subsystem = "windows")]

// The memory allocator: `mimalloc`, see `memory.rs`.
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod anim_gpu;
mod anim_view;
mod audit_view;
mod building_light;
mod connor_view;
mod console;
mod console_words;
mod debug_menu;
mod map_view;
mod rope_view;
mod copies_view;
mod door_view;
mod draw_distance;
mod effects_view;
mod game_camera;
mod gamepad_input;
mod anti_alias;
mod anisotropic;
mod button_hints;
mod modern_aim;
mod ground_haze;
mod ground_anim_view;
mod ground_drain_view;
mod gui_view;
mod item_view;
mod light_view;
mod load;
mod loading_screen;
mod log;
mod memory;
mod fullscreen_switch;
mod menu_enhanced;
mod menu_view;
mod movie_view;
mod object_light;
mod paths;
mod portal_view;
mod potion_view;
mod renderer;
#[cfg(feature = "path-tracing")]
mod path_tracing;
mod scene_lights;
mod shadow_map;
mod shadow_view;
mod smooth_view;
mod sound_view;
mod talk_view;
mod terrain_view;
mod timeline;
mod wall_lights;
mod world_build;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use bevy::asset::RenderAssetUsages;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::prelude::*;
use bevy::render::render_resource::PrimitiveTopology;
use kq8_data::shape::Triangle;
use kq8_data::{GameDir, Lighting};

use load::{Model, World};
use world_build::WorldRead;
use log::Log;

/// Game units per viewer unit. Models are a few hundred game units
/// across; dividing by 100 keeps numbers in a comfortable range for the
/// renderer. A display choice only, not a claim about the game's units.
const UNITS_PER_METRE: f32 = 100.0;

/// Game space is right-handed and Z-up (docs/behaviour/models-and-textures.md,
/// Q2); Bevy is right-handed and Y-up. (x, y, z) -> (x, z, -y) is a
/// rotation, not a mirror.
fn to_bevy(p: [f32; 3], centre: [f32; 3]) -> [f32; 3] {
    let d = [p[0] - centre[0], p[1] - centre[1], p[2] - centre[2]];
    [d[0] / UNITS_PER_METRE, d[2] / UNITS_PER_METRE, -d[1] / UNITS_PER_METRE]
}

const BOUNCE_COUNTS: [u32; 6] = [0, 1, 2, 3, 4, 8];

// Values match the live sunlight shader's material selector.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
enum BounceMaterial {
    #[default]
    Original = 0,
    Corrected = 1,
    Neutral = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FillMode {
    Off,
    Flat,
    Occluded,
}

#[derive(Clone)]
struct PtLights {
    fill_mode: FillMode,
    fill: f32,
    range: f32,
    power: f32,
    only: Option<String>,
}

impl Default for PtLights {
    fn default() -> Self {
        Self { range: 8., power: 1., only: None, fill_mode: FillMode::Occluded, fill: 0.02 }
    }
}

struct Args {
    /// `--model NAME`: show this model alone instead of the ground.
    model: Option<String>,
    world: String,
    /// True if `--world` was explicitly given on the command line.
    world_explicit: bool,
    /// `--skip-menu` / `--no-menu`: launch straight into the world instead of
    /// starting on the Main Menu (M4 4f-3).
    skip_menu: bool,
    /// `--original`: run in classic 1998 mode (original Options/Graphics menus,
    /// `kq8r.cfg` ignored, M7 settings off by default).
    original: bool,
    path_tracing: bool,
    surface_views: bool,
    ray_check: bool,
    direct_sun: bool,
    pt_fog: bool,
    fog_quality: Option<kq8_core::kq8r_settings::FogQuality>,
    fog_profile: bool,
    bounce: bool,
    bounce_count: u32,
    bounces_explicit: bool,
    bounce_material: BounceMaterial,
    material_explicit: bool,
    ambient_explicit: bool,
    fill_explicit: bool,
    light_range_explicit: bool,
    light_power_explicit: bool,
    pt_lights: PtLights,
    /// `--menu`: start on the Main Menu even when other options are passed.
    menu: bool,
    palette: Option<String>,
    game: Option<PathBuf>,
    frames: Option<u64>,
    /// Test: lift Connor this much at the start (like the O/L keys).
    lift: Option<f32>,
    /// Test: hold this intent (forward,turn,run e.g. `1,0,0`) for Connor,
    /// optionally only for the first N updates (`1,0,0,30`).
    hold: Vec<([i8; 3], u64, Option<u64>)>,
    /// Test: press Jump once, before update N + 1.
    jump: Vec<u64>,
    /// Test: press a turn key before update N + 1 and hold it (`N` or
    /// `N,1` left, `N,-1` right).
    turn: Option<(u64, i8)>,
    /// Test: start Connor on the ground at X, Y facing heading H (radians).
    at: Option<[f32; 3]>,
    /// Test: click object NAME before update N + 1 (may be given more
    /// than once).
    click: Vec<(String, u64)>,
    /// `--aim NAME,N`: a ray from the camera to NAME at update N (3e-4b).
    aim: Vec<(String, u64)>,
    /// `--swing NAME,N[,big]`: at update N Connor readies his hand weapon
    /// (if none is ready) and swings at NAME, as a click on it with the
    /// weapon ready (Shift with `big`; M5 5c-5 test, repeatable).
    swing: Vec<(String, u64, bool)>,
    /// `--combat-level 1|2|3`: the combat level before the world's
    /// characters enter it (M5 5c-10; stand-in for the menu).
    combat_level: Option<i64>,
    /// `--no-ai`: start with the AI test switch on (F4 flips it).
    no_ai: bool,
    /// `--god`: start with god mode on (F3 flips it).
    god: bool,
    camera: Option<kq8_core::kq8r_settings::CameraStyle>,
    /// `--special ITEMS,N`: before update N + 1, Connor gets
    /// `KQMonster::setState Connor special ITEMS` as if from a script
    /// (M3 3i-7 test; ITEMS uses `;` between items, e.g.
    /// `AnimList=bricks.anm;AnimListOn;push`).
    special: Option<(String, u64)>,
    /// `--command "WORDS",N`: before update N + 1, one script command
    /// runs as if a script did (M4 4d-5 test; repeatable).
    command: Vec<(String, u64)>,
    /// `--console "WORDS",N`: before update N + 1, a line typed in the
    /// console (M6 6e-2 test; repeatable, e.g. `reload`).
    console: Vec<(String, u64)>,
    /// `--begin`: run `world.cs <World> Begin` at launch too (M6 6e-5;
    /// `world-change.md` rule 9 runs it on every arrival; at launch it is
    /// off by default because Daventry's plays the opening scene).
    begin: bool,
    /// `--check-pack`: compare the packed animations with their models.
    check_pack: bool,
    /// `--right N`: the camera-move (right) button counts as held from
    /// update N on, for a conversation's stay test (M4 4e-5 test).
    right: Option<u64>,
    /// Test: Connor holds an item of this type.
    item: Option<String>,
    /// `--kept-maps SAVE` (M6 6d-6 test): other worlds' maps from an
    /// original saved game (read only), marked visited.
    kept_maps: Option<String>,
    /// `--key NAME,N`: a panel key pressed before update N + 1 (M4 4c-2;
    /// `space`).
    key: Vec<(String, u64)>,
    /// `--light x1|x2|off`: how the ground's light map is applied at the
    /// start (M1 step 4c; default x1, the user's check); F7 changes it.
    light: light_view::LightMode,
    /// `--haze on|off`: haze at the start (M1 step 6); F8 switches it.
    haze: bool,
    /// `--corners on|off`: the bottom bar's corner panels at the window's
    /// edges (M4 4c-11, default off); F6 switches it.
    corners: bool,
    corners_explicit: bool,
    /// `--renderer auto|vulkan|dx12`: the graphics API (default auto).
    renderer: renderer::Renderer,
    /// `--dynamic on|off`: overrides `Options.cs`'s `useDynamicLighting`
    /// (M1 7d); `None` = as `Options.cs` says.
    dynamic: Option<bool>,
    /// `--smooth` (ours; DESIGN S-1): smooth animation on; without it, off.
    smooth: bool,
    smooth_explicit: bool,
    /// `--sound on|off`: open the sound card (default on); off still runs
    /// the sound rules and `sound.log` (M3 3h-2).
    sound: bool,
    /// `--turbo`: fast-forward virtual clock (`1/15` s per frame, VSync off,
    /// sound off, compact window, movies skipped).
    turbo: bool,
    /// `--audit-watchdog`: monitor a single run for cutscene softlocks.
    audit_watchdog: bool,
    /// `--audit-file <path>`: run an automated cutscene audit manifest.
    audit_file: Option<PathBuf>,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args {
        model: None,
        world: "Daventry".into(),
        world_explicit: false,
        skip_menu: false,
        original: false,
        path_tracing: false,
        surface_views: false,
        ray_check: false,
        direct_sun: false,
        pt_fog: false,
        fog_quality: None,
        fog_profile: false,
        bounce: false,
        bounce_count: 1,
        bounces_explicit: false,
        bounce_material: BounceMaterial::Original,
        material_explicit: false,
        ambient_explicit: false,
        fill_explicit: false,
        light_range_explicit: false,
        light_power_explicit: false,
        pt_lights: PtLights::default(),
        menu: false,
        palette: None,
        game: std::env::var_os("KQ8_GAME_DIR").map(PathBuf::from),
        frames: None,
        lift: None,
        hold: Vec::new(),
        jump: Vec::new(),
        turn: None,
        at: None,
        click: Vec::new(),
        aim: Vec::new(),
        swing: Vec::new(),
        combat_level: None,
        no_ai: false,
        god: false,
        camera: None,
        special: None,
        command: Vec::new(),
        console: Vec::new(),
        begin: false,
        check_pack: false,
        right: None,
        item: None,
        kept_maps: None,
        key: Vec::new(),
        light: light_view::LightMode::X1,
        haze: true,
        corners: false,
        corners_explicit: false,
        renderer: renderer::Renderer::Auto,
        dynamic: None,
        smooth: false,
        smooth_explicit: false,
        sound: true,
        turbo: false,
        audit_watchdog: false,
        audit_file: None,
    };
    let mut it = std::env::args().skip(1);
    let mut positional = Vec::new();
    while let Some(arg) = it.next() {
        let mut value = || it.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--world" => {
                a.world = value()?;
                a.world_explicit = true;
            }
            "--skip-menu" | "--no-menu" => a.skip_menu = true,
            "--original" => a.original = true,
            "--path-tracing" => a.path_tracing = true,
            "--pt-surfaces" => a.surface_views = true,
            "--pt-fog" => a.pt_fog = true,
            "--pt-fog-profile" => a.fog_profile = true,
            "--pt-fog-quality" => {
                a.fog_quality = Some(kq8_core::kq8r_settings::FogQuality::parse_value(&value()?)
                    .ok_or("--pt-fog-quality needs off, medium, high, ultra or experimental")?);
            }
            "--pt-rays" => a.ray_check = true,
            "--pt-sun" => { a.direct_sun = true; a.ray_check = true; }
            "--pt-ambient" => {
                a.pt_lights.fill_mode = match value()?.as_str() {
                    "off" => FillMode::Off,
                    "flat" => FillMode::Flat,
                    "ao" => FillMode::Occluded,
                    _ => return Err("--pt-ambient needs off, flat or ao".into()),
                };
                a.ambient_explicit = true;
            }
            "--pt-fill" => {
                a.pt_lights.fill = value()?.parse::<f32>().ok()
                    .filter(|v| (0.001..=0.1).contains(v))
                    .ok_or("--pt-fill needs a level from 0.001 to 0.1")?;
                a.fill_explicit = true;
            }
            "--pt-light-only" => a.pt_lights.only = Some(value()?),
            "--pt-light-range" => {
                a.pt_lights.range = value()?.parse::<f32>().ok()
                    .filter(|v| (1.0..=16.0).contains(v))
                    .ok_or("--pt-light-range needs a multiplier from 1 to 16")?;
                a.light_range_explicit = true;
            }
            "--pt-light-power" => {
                a.pt_lights.power = value()?.parse::<f32>().ok()
                    .filter(|v| (0.0..=16.0).contains(v))
                    .ok_or("--pt-light-power needs a multiplier from 0 to 16")?;
                a.light_power_explicit = true;
            }
            "--pt-bounce" | "--pt-bounces" | "--pt-material" => {
                if arg == "--pt-material" {
                    a.bounce_material = match value()?.as_str() {
                        "original" => BounceMaterial::Original,
                        "corrected" => BounceMaterial::Corrected,
                        "neutral" => BounceMaterial::Neutral,
                        _ => return Err("--pt-material needs original, corrected or neutral".into()),
                    };
                    a.material_explicit = true;
                }
                if arg == "--pt-bounces" {
                    a.bounce_count = value()?.parse::<u32>().ok()
                        .filter(|n| BOUNCE_COUNTS.contains(n))
                        .ok_or("--pt-bounces needs 0, 1, 2, 3, 4 or 8")?;
                    a.bounces_explicit = true;
                }
                a.bounce = true;
                a.direct_sun = true;
                a.ray_check = true;
            }
            "--menu" => a.menu = true,
            "--palette" => a.palette = Some(value()?),
            "--game" => a.game = Some(value()?.into()),
            // The ground is the default now; kept so older commands still run.
            "--terrain" => {}
            "--model" => a.model = Some(value()?),
            "--hold" => {
                let v = value()?;
                let n: Vec<i64> = v.split(',').map(|x| x.trim().parse::<i64>()).collect::<Result<_, _>>().map_err(|_| "--hold needs forward,turn,run[,updates] e.g. 1,0,0".to_string())?;
                // Optional 4th number: let go after that many updates; with
                // five, the 4th is when to press (M6 6a-4; repeatable).
                let (keys, from, until) = match n[..] {
                    [f, t, r] => ([f, t, r], 0, None),
                    [f, t, r, u] if u >= 0 => ([f, t, r], 0, Some(u as u64)),
                    [f, t, r, s, u] if s >= 0 && u >= s => ([f, t, r], s as u64, Some(u as u64)),
                    _ => return Err("--hold needs three, four or five numbers, e.g. 1,0,0 or 1,0,0,30 or 1,0,0,200,230".into()),
                };
                a.hold.push((keys.map(|k| k.clamp(-1, 1) as i8), from, until));
            }
            "--at" => {
                let v = value()?;
                let n: Vec<f32> = v.split(',').map(|x| x.trim().parse::<f32>()).collect::<Result<_, _>>().map_err(|_| "--at needs x,y,heading e.g. 286169,190211,0.291".to_string())?;
                let [x, y, h] = n[..] else { return Err("--at needs three numbers, e.g. 286169,190211,0.291".into()) };
                a.at = Some([x, y, h]);
            }
            "--click" => {
                let v = value()?;
                let (name, n) = v.rsplit_once(',').ok_or("--click needs NAME,UPDATE e.g. Condoor,30".to_string())?;
                let n = n.trim().parse::<u64>().map_err(|_| "--click needs NAME,UPDATE e.g. Condoor,30".to_string())?;
                a.click.push((name.trim().to_string(), n));
            }
            "--combat-level" => {
                let v = value()?;
                let n = v.trim().parse::<i64>().ok().filter(|n| (1..=3).contains(n)).ok_or("--combat-level needs 1, 2 or 3".to_string())?;
                a.combat_level = Some(n);
            }
            "--no-ai" => a.no_ai = true,
            "--god" => a.god = true,
            "--camera" => {
                let name = value()?;
                a.camera = Some(kq8_core::kq8r_settings::CameraStyle::launch_value(&name)
                    .ok_or_else(|| format!("--camera expects classic, orbit or modern, got {name}"))?);
            }
            "--swing" => {
                let v = value()?;
                let usage = "--swing needs NAME,UPDATE[,big] e.g. goblin22,60".to_string();
                let w: Vec<&str> = v.split(',').map(str::trim).collect();
                let (name, n, big) = match w[..] {
                    [name, n] => (name, n, false),
                    [name, n, b] if b.eq_ignore_ascii_case("big") => (name, n, true),
                    _ => return Err(usage),
                };
                a.swing.push((name.to_string(), n.parse::<u64>().map_err(|_| usage.clone())?, big));
            }
            "--aim" => {
                let v = value()?;
                let (name, n) = v.rsplit_once(',').ok_or("--aim needs NAME,UPDATE e.g. smlchst3,30".to_string())?;
                let n = n.trim().parse::<u64>().map_err(|_| "--aim needs NAME,UPDATE e.g. smlchst3,30".to_string())?;
                a.aim.push((name.trim().to_string(), n));
            }
            "--aim-point" => {
                // M5 5f-5 test: a click along the line from the camera to (x, y, z).
                let v = value()?;
                let w: Vec<&str> = v.split(',').map(str::trim).collect();
                let bad = || "--aim-point needs X,Y,Z,UPDATE e.g. 146500,247000,16000,60".to_string();
                if w.len() != 4 || w[..3].iter().any(|x| x.parse::<f32>().is_err()) {
                    return Err(bad());
                }
                let n = w[3].parse::<u64>().map_err(|_| bad())?;
                a.aim.push((format!("@{}:{}:{}", w[0], w[1], w[2]), n));
            }
            "--special" => {
                let v = value()?;
                let (items, n) = v.rsplit_once(',').ok_or("--special needs ITEMS,UPDATE e.g. kneel;kneelstop,30".to_string())?;
                let n = n.trim().parse::<u64>().map_err(|_| "--special needs ITEMS,UPDATE e.g. kneel;kneelstop,30".to_string())?;
                a.special = Some((items.replace(';', ","), n));
            }
            "--command" => {
                let v = value()?;
                let usage = "--command needs \"WORDS\",UPDATE e.g. \"KQMonster::speak Wizard Connor 1000 4 0 8 1 1\",30".to_string();
                let (words, n) = v.rsplit_once(',').ok_or(usage.clone())?;
                let n = n.trim().parse::<u64>().map_err(|_| usage)?;
                a.command.push((words.trim().to_string(), n));
            }
            "--begin" => a.begin = true,
            "--check-pack" => a.check_pack = true,
            "--console" => {
                let v = value()?;
                let usage = "--console needs \"WORDS\",UPDATE e.g. reload,60".to_string();
                let (words, n) = v.rsplit_once(',').ok_or(usage.clone())?;
                let n = n.trim().parse::<u64>().map_err(|_| usage)?;
                a.console.push((words.trim().to_string(), n));
            }
            "--right" => a.right = Some(value()?.trim().parse::<u64>().map_err(|_| "--right needs an update number, e.g. 60".to_string())?),
            "--item" => a.item = Some(value()?),
            "--kept-maps" => a.kept_maps = Some(value()?),
            "--key" => {
                let v = value()?;
                let (name, n) = v.rsplit_once(',').ok_or("--key needs NAME,UPDATE e.g. space,30".to_string())?;
                let n = n.trim().parse::<u64>().map_err(|_| "--key needs NAME,UPDATE e.g. space,30".to_string())?;
                a.key.push((name.trim().to_string(), n));
            }
            "--light" => a.light = light_view::LightMode::parse(&value()?)?,
            "--haze" => {
                a.haze = match value()?.to_ascii_lowercase().as_str() {
                    "on" | "1" => true,
                    "off" | "0" => false,
                    v => return Err(format!("--haze needs on or off, not '{v}'")),
                }
            }
            "--corners" => {
                a.corners = match value()?.to_ascii_lowercase().as_str() {
                    "on" | "1" => true,
                    "off" | "0" => false,
                    v => return Err(format!("--corners needs on or off, not '{v}'")),
                };
                a.corners_explicit = true;
            }
            "--renderer" => a.renderer = renderer::Renderer::parse(&value()?)?,
            "--sound" => {
                a.sound = match value()?.as_str() {
                    "on" => true,
                    "off" => false,
                    v => return Err(format!("--sound needs on or off, not '{v}'")),
                }
            }
            "--dynamic" => {
                a.dynamic = Some(match value()?.to_ascii_lowercase().as_str() {
                    "on" | "1" => true,
                    "off" | "0" => false,
                    v => return Err(format!("--dynamic needs on or off, not '{v}'")),
                })
            }
            "--smooth" => {
                a.smooth = true;
                a.smooth_explicit = true;
            }
            "--turbo" => {
                a.turbo = true;
                a.sound = false;
            }
            "--audit-watchdog" => a.audit_watchdog = true,
            "--audit-file" => {
                a.audit_file = Some(PathBuf::from(value()?));
                a.turbo = true;
                a.audit_watchdog = true;
                a.skip_menu = true;
                a.sound = false;
            }
            "--lift" => a.lift = Some(value()?.parse().map_err(|_| "--lift needs a number".to_string())?),
            "--jump" => a.jump.push(value()?.parse().map_err(|_| "--jump needs an update number".to_string())?),
            "--turn" => {
                let v = value()?;
                let n: Vec<i64> = v.split(',').map(|x| x.trim().parse::<i64>()).collect::<Result<_, _>>().map_err(|_| "--turn needs updates[,1 left / -1 right] e.g. 40,-1".to_string())?;
                a.turn = match n[..] {
                    [u] if u >= 0 => Some((u as u64, 1)),
                    [u, t] if u >= 0 && (t == 1 || t == -1) => Some((u as u64, t as i8)),
                    _ => return Err("--turn needs updates[,1 left / -1 right] e.g. 40 or 40,-1".into()),
                };
            }
            "--frames" => a.frames = Some(value()?.parse().map_err(|_| "--frames needs a number".to_string())?),
            s if s.starts_with("--") => return Err(format!("unknown option {s}")),
            _ => positional.push(arg),
        }
    }
    if !positional.is_empty() {
        return Err(format!("a model is given with --model, e.g. --model {}", positional[0]));
    }
    Ok(a)
}

impl Args {
    /// True when the program should skip the startup Main Menu and load the
    /// world directly: `--skip-menu` / `--no-menu`, or when `--world` or any
    /// gameplay/test option is given without `--menu` (unless `--key` is used
    /// solely with `menu:...` commands to test the startup Main Menu).
    fn should_skip_menu(&self) -> bool {
        if self.menu {
            return false;
        }
        if self.skip_menu || self.world_explicit || self.audit_file.is_some() {
            return true;
        }
        let non_menu_key = self.key.iter().any(|(k, _)| !k.to_ascii_lowercase().starts_with("menu:"));
        self.lift.is_some()
            || !self.hold.is_empty()
            || !self.jump.is_empty()
            || self.turn.is_some()
            || self.at.is_some()
            || !self.click.is_empty()
            || !self.aim.is_empty()
            || !self.swing.is_empty()
            || self.combat_level.is_some()
            || self.no_ai
            || self.god
            || self.special.is_some()
            || !self.command.is_empty()
            || !self.console.is_empty()
            || self.begin
            || self.check_pack
            || self.right.is_some()
            || self.item.is_some()
            || self.kept_maps.is_some()
            || non_menu_key
    }
}

/// Shared with `main` so the final numbers can be written after the
/// window closes.
#[derive(Resource, Clone)]
struct Shared {
    log: Arc<Mutex<Log>>,
    stats: Arc<Mutex<Stats>>,
    audit_failed: Arc<std::sync::atomic::AtomicBool>,
}

#[derive(Default)]
struct Stats {
    frames: u64,
    first_frame_after_ms: Option<u128>,
    worst_frame_ms: f32,
    total_frame_ms: f64,
    /// The slowest frame since the last report (2 s), and their number.
    window_worst_ms: f32,
    window_frames: u64,
}

#[derive(Resource)]
struct Settings {
    frame_limit: Option<u64>,
    started: Instant,
    last_report: Instant,
    radius: f32,
}

#[derive(Resource)]
struct Orbit {
    yaw: f32,
    pitch: f32,
    distance: f32,
    default_distance: f32,
}

#[derive(Resource)]
struct Loaded(Option<Model>);

/// `--help` / `-h`: the launch options, grouped as in `docs/FEATURES.md`
/// ("Launch options").
const HELP: &str = "\
kq8-viewer: launches the game window.

Usage:
  cargo play [OPTIONS]                  (= cargo run --release -p kq8-viewer -- [OPTIONS])
  cargo play --world <world> [OPTIONS]  loads a specific world. 

Showing things:
  --camera classic|orbit|modern  third-person camera for this run only
  --original                 classic 1998 mode (original menus & options, M7 settings disabled)
  --path-tracing             enhanced Daventry ground lighting (requires path-tracing build, ] compares)
  --pt-surfaces              Daventry surface diagnostics without baking (path-tracing build, ] cycles)
  --pt-rays                  check Daventry, Swamp, CastleD or IceWorld ray hits on the display GPU without baking (path-tracing build)
  --pt-fog-quality LEVEL     off, medium, high, ultra or experimental
  --pt-fog-profile           time 32 fog passes after warmup (1920x1080 with --turbo)
  --pt-fog                   opt into Daventry, Swamp, CastleD or IceWorld volumetric mist with live tracing and Enhanced height fog
  --pt-sun                   Daventry, Swamp, CastleD or IceWorld real-time sunlight and shadows (path-tracing build, ] compares)
  --pt-bounce                Daventry, Swamp, CastleD or IceWorld bounce mode ([ steps depth, Shift+[ reverses, ] compares)
  --pt-ambient MODE          bounce shadow fill off, flat or ao (default). Backslash cycles
  --pt-fill N                shadow fill level (0.001..0.1, default 0.02). Shift+Backslash steps
  --pt-light-range N         bounce light reach multiplier (1..16, default 8, extension capped at 65 m, pub chandelier 96 m)
  --pt-light-power N         bounce light intensity multiplier (0..16, default 1)
  --pt-light-only NAME       isolate one owner in bounce mode (Ctrl+] toggles local lights)
  --pt-material MODE         start bounce mode with original (default), corrected or neutral (Shift+] cycles)
  --pt-bounces N             start bounce mode with 0, 1 (default), 2, 3, 4 or 8 reflections
  --skip-menu, --no-menu     skip the Main Menu and launch straight into the world
  --menu                     start on the Main Menu even when other options are passed
  --world <name>             world to load (default Daventry; implies --skip-menu; no name: list the worlds)
  --at X,Y,H                 start Connor at X, Y facing heading H (radians)
  --renderer auto|vulkan|dx12  graphics API (default auto)
  --game <folder>            where the game is (default MASK; or KQ8_GAME_DIR)
  --sound on|off             play sound through the sound card (default on)
  --light x1|x2|off          light of the ground and objects at the start (default x1)
  --dynamic on|off           dynamic lights, instead of what Options.cs says
  --smooth                   smooth animation, drawn between frames (default off; console: smooth)
  --haze on|off              distance fog at the start (default on; F10 menu toggles)
  --corners on|off           bottom bar's corner panels at the window's edges (default off)

Used mostly for debugging:
  --model <file>             show one model, e.g. --model smlchest.KQS
  --palette <file>           another palette for --model
  --frames <number>          close the window by itself after that many frames

Test options (drive Connor from the command line; ground view only).
N is an update number (15 updates per second):
  --at X,Y,H                 start Connor at X, Y facing heading H (radians)
  --lift <number>            lift him that high once at the start, then let him fall
  --hold F,T,R[,N]           hold forward (1 / -1 back), turn (1 left / -1 right),
                             run (1 / 0); let go of forward and turn after N updates;
                             F,T,R,FROM,N: held from update FROM to N (repeatable)
  --turn N[,1|-1]            press a turn key before update N + 1 and keep it pressed
  --jump N                   press Jump before update N + 1 (repeatable)
  --click NAME,N             click object NAME before update N + 1 (repeatable;
                             skips the line-of-sight test)
  --aim NAME,N               like --click, but only if the camera can see it
  --aim-point X,Y,Z,N        a click along the line from the camera to X,Y,Z
                             at update N (the ground, a shot's aim)
  --swing NAME,N[,big]       at update N ready the hand weapon and swing at NAME
                             (big: the Shift swing)
  --combat-level 1|2|3       the combat level (0.66 / 1.0 / 1.5) before the
                             characters enter the world
  --no-ai                    creatures never notice or attack Connor (F4 flips it)
  --god                      god mode: Connor can't be hurt or die from a fall (F3 flips it)
  --item TYPE                give Connor an item of that type and hold it
  --key pad:BUTTON,N         simulate a controller tap at frame N in Enhanced mode
  --key NAME,N               press space, tab, f3, f4, f5 or 1-8, or click a bar control
                             (left:NAME / right:NAME), before update N + 1 (repeatable);
                             mappan:DX:DY / mapzoom:DX drag the magic map (layout pixels)
  --kept-maps SAVE           other worlds' maps from an original saved game (read only)
  --special ITEMS,N          play Connor's special movements (separated by ;)
  --command \"WORDS\",N      run one script command at update N (repeatable)
  --console \"WORDS\",N      type one console line at update N (repeatable; e.g. reload)
  --begin                    run the world's world.cs Begin at launch too (Daventry: the opening scene)
  --turbo                    fast-forward clock (1/15 s per frame, VSync off, sound off, movies skipped)
  --audit-watchdog           check this run for cutscene softlocks and exit on verdict
  --audit-file <path>        run a batch cutscene audit manifest (implies --turbo --audit-watchdog)
  --check-pack               test: compare the animations packed for the graphics card with their models (logged)
  --right N                the right (camera-move) button counts as held from update N on (conversations)

  -h, --help                 show this list

Keys while playing are listed in README.md; details of every option in
docs/FEATURES.md (\"Launch options\").
";

fn show_startup_error(msg: &str) {
    eprintln!("error: {msg}");
    #[cfg(all(windows, feature = "no-console"))]
    {
        #[link(name = "user32")]
        extern "system" {
            fn MessageBoxW(hwnd: isize, text: *const u16, caption: *const u16, flags: u32) -> i32;
        }
        let text: Vec<u16> = msg.encode_utf16().chain(std::iter::once(0)).collect();
        let title: Vec<u16> = "KQ8R".encode_utf16().chain(std::iter::once(0)).collect();
        const MB_OK_ICONERROR: u32 = 0x0000_0010;
        unsafe {
            MessageBoxW(0, text.as_ptr(), title.as_ptr(), MB_OK_ICONERROR);
        }
    }
}

#[cfg(windows)]
fn apply_window_icon(
    mut done: Local<bool>,
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
) {
    if *done {
        return;
    }
    let Ok(win) = windows.single() else {
        return;
    };
    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(lp_module_name: *const u16) -> isize;
    }
    #[link(name = "user32")]
    extern "system" {
        fn FindWindowW(lp_class_name: *const u16, lp_window_name: *const u16) -> isize;
        fn GetWindowThreadProcessId(hwnd: isize, lpdw_process_id: *mut u32) -> u32;
        fn LoadImageW(hinst: isize, name: *const u16, ty: u32, cx: i32, cy: i32, fuload: u32) -> isize;
        // PostMessageW (not SendMessageW): Update systems can run on Bevy worker threads while
        // the main thread waits for Update to finish, so a synchronous SendMessageW deadlocks.
        fn PostMessageW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> i32;
    }
    const IMAGE_ICON: u32 = 1;
    const WM_SETICON: u32 = 0x0080;
    const ICON_SMALL: usize = 0;
    const ICON_BIG: usize = 1;

    let wide_title: Vec<u16> = win.title.encode_utf16().chain(std::iter::once(0)).collect();
    let hwnd = unsafe { FindWindowW(std::ptr::null(), wide_title.as_ptr()) };
    if hwnd == 0 {
        return;
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    if pid != std::process::id() {
        return;
    }
    let hinst = unsafe { GetModuleHandleW(std::ptr::null()) };
    let res_id = 1usize as *const u16;
    let big = unsafe { LoadImageW(hinst, res_id, IMAGE_ICON, 32, 32, 0) };
    let small = unsafe { LoadImageW(hinst, res_id, IMAGE_ICON, 16, 16, 0) };
    unsafe {
        if big != 0 {
            PostMessageW(hwnd, WM_SETICON, ICON_BIG, big);
        }
        if small != 0 {
            PostMessageW(hwnd, WM_SETICON, ICON_SMALL, small);
        }
    }
    *done = true;
}

fn format_missing_game_error(explicit: Option<&std::path::Path>, err: &str) -> String {
    if explicit.is_some() {
        format!(
            "{err}\n\nCheck that the path points to your King's Quest: Mask of Eternity installation folder (the folder containing Mask.exe and data/)."
        )
    } else {
        "Could not find a King's Quest: Mask of Eternity installation.\n\nPlace kq8r and the kq8r/ folder directly inside your game installation folder (the folder containing Mask.exe and data/), or pass --game <folder> / KQ8_GAME_DIR.".to_string()
    }
}

fn main() -> ExitCode {
    memory::set_allocator();
    timeline::start();
    let raw: Vec<String> = std::env::args().skip(1).collect();
    if raw.iter().any(|a| a == "--help" || a == "-h") {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    }
    // `--world` with no name after it (the end, or another option next):
    // the list of worlds.
    if raw.iter().enumerate().any(|(i, a)| a == "--world" && raw.get(i + 1).is_none_or(|next| next.starts_with('-'))) {
        println!("Worlds (not case-sensitive), e.g. cargo play --world swamp:");
        for w in kq8_data::game_dir::WORLDS {
            println!("  {w}{}", if w == "Daventry" { "  (default)" } else { "" });
        }
        return ExitCode::SUCCESS;
    }
    let mut args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            show_startup_error(&format!("{e}\n\nRun `--help` for the list of options."));
            return ExitCode::FAILURE;
        }
    };
    let audit_runner = match &args.audit_file {
        Some(path) => match audit_view::AuditRunner::from_file(path) {
            Ok((runner, first)) => {
                args.world = first.world;
                args.world_explicit = true;
                args.begin = first.begin;
                args.no_ai = first.no_ai;
                args.god = first.god;
                args.at = first.at;
                args.item = first.item;
                args.console = first.cmds;
                args.click = first.clicks;
                args.hold = first.holds;
                args.skip_menu = true;
                args.sound = false;
                Some(runner)
            }
            Err(e) => {
                show_startup_error(&e);
                return ExitCode::FAILURE;
            }
        },
        None if args.audit_watchdog => {
            let last_c = args.console.iter().map(|(_, u)| *u).max().unwrap_or(0);
            let last_k = args.command.iter().map(|(_, u)| *u).max().unwrap_or(0);
            let last_cl = args.click.iter().map(|(_, u)| *u).max().unwrap_or(0);
            let last_h = args.hold.iter().map(|(_, from, to)| to.unwrap_or(*from)).max().unwrap_or(0);
            let last_trigger = last_c.max(last_k).max(last_cl).max(last_h);
            let has_trigger = !args.console.is_empty()
                || !args.command.is_empty()
                || !args.click.is_empty()
                || !args.hold.is_empty()
                || args.begin;
            Some(audit_view::AuditRunner::single(args.world.clone(), last_trigger, args.begin, has_trigger))
        }
        None => None,
    };
    let game_mode = if args.original {
        kq8_core::kq8r_settings::GameMode::Original
    } else {
        kq8_core::kq8r_settings::GameMode::Enhanced
    };
    let app_paths = paths::init(args.game.as_deref(), game_mode);
    let game_dir = match GameDir::open(&app_paths.game_dir) {
        Ok(g) => g,
        Err(e) => {
            show_startup_error(&format_missing_game_error(args.game.as_deref(), &e.to_string()));
            return ExitCode::FAILURE;
        }
    };
    if let Some(on) = args.dynamic {
        load::override_dynamic_lighting(on);
    }
    let mut kq8r_settings = if game_mode.is_enhanced() {
        std::fs::read(paths::config_file(kq8_core::kq8r_settings::KQ8R_CONFIG_FILE))
            .map(|b| kq8_core::kq8r_settings::Kq8rSettings::parse(&b))
            .unwrap_or_default()
    } else {
        kq8_core::kq8r_settings::Kq8rSettings::default()
    };
    let effective_smooth = if game_mode.is_original() {
        false
    } else if args.smooth_explicit {
        args.smooth
    } else {
        kq8r_settings.smooth_animations
    };
    let effective_corners = if game_mode.is_original() {
        false
    } else if args.corners_explicit {
        args.corners
    } else {
        kq8r_settings.widescreen_hud
    };
    let effective_fps_limit = if game_mode.is_original() {
        kq8_core::kq8r_settings::FpsLimit::Cap15
    } else {
        kq8r_settings.fps_limit
    };
    let saved_style = kq8r_settings.camera_style;
    let effective_camera_style = args.camera.unwrap_or(saved_style).for_mode(game_mode);
    let effective_enhanced_1p = if game_mode.is_original() {
        false
    } else {
        kq8r_settings.enhanced_1p_camera
    };
    kq8r_settings.fps_limit = effective_fps_limit;
    kq8r_settings.smooth_animations = effective_smooth;
    kq8r_settings.widescreen_hud = effective_corners;
    kq8r_settings.camera_style = effective_camera_style;
    kq8r_settings.enhanced_1p_camera = effective_enhanced_1p;
    if game_mode.is_original() {
        smooth_view::lock_off_for_original();
    }
    let smooth_line = smooth_view::set(effective_smooth);
    let join_line = if game_mode.is_enhanced() {
        Some(smooth_view::set_join(kq8r_settings.smooth_join_ms as f32 / 1000.0))
    } else {
        None
    };
    let mut log = match Log::create("viewer") {
        Ok(l) => l,
        Err(e) => {
            show_startup_error(&format!("Cannot create log file: {e}"));
            return ExitCode::FAILURE;
        }
    };
    let started = Instant::now();
    log.summary(format!("log file: {}", log.path().display()));
    let requested = args.path_tracing || args.surface_views || args.ray_check || args.pt_fog || args.fog_quality.is_some() || args.fog_profile;
    // In Enhanced path-tracing builds (outside model/bake/surface diagnostics),
    // prepare the display ray-tracing pass so the Options -> Graphics -> Ray Tracing
    // submenu can toggle Ray Tracing live without restarting (zero tracing cost while Off).
    let rt_menu_capable = cfg!(feature = "path-tracing")
        && game_mode.is_enhanced()
        && args.model.is_none()
        && !args.path_tracing
        && !args.surface_views;
    let trace = (requested || rt_menu_capable) && game_mode.is_enhanced() && cfg!(feature = "path-tracing") && args.model.is_none();
    if game_mode.is_original() {
        kq8r_settings.rt_mode = kq8_core::kq8r_settings::RayTracingMode::Off;
    } else {
        use kq8_core::kq8r_settings::FogQuality;
        if let Some(quality) = args.fog_quality {
            kq8r_settings.rt_fog = quality;
        } else if args.pt_fog && kq8r_settings.rt_fog == FogQuality::Off {
            kq8r_settings.rt_fog = FogQuality::High;
        }
        if args.bounce {
            kq8r_settings.rt_mode = kq8_core::kq8r_settings::RayTracingMode::Bounce;
        } else if args.direct_sun {
            kq8r_settings.rt_mode = kq8_core::kq8r_settings::RayTracingMode::DirectSun;
        }
        if args.bounces_explicit {
            kq8r_settings.rt_bounces = args.bounce_count;
        }
        if args.material_explicit {
            kq8r_settings.rt_material = match args.bounce_material {
                BounceMaterial::Original => kq8_core::kq8r_settings::RayTracingMaterial::Original,
                BounceMaterial::Corrected => kq8_core::kq8r_settings::RayTracingMaterial::Corrected,
                BounceMaterial::Neutral => kq8_core::kq8r_settings::RayTracingMaterial::Neutral,
            };
        }
        if args.ambient_explicit {
            kq8r_settings.rt_shadow_fill = match args.pt_lights.fill_mode {
                FillMode::Off => kq8_core::kq8r_settings::RayTracingFill::Off,
                FillMode::Flat => kq8_core::kq8r_settings::RayTracingFill::Flat,
                FillMode::Occluded => kq8_core::kq8r_settings::RayTracingFill::Ao,
            };
        }
        if args.fill_explicit {
            kq8r_settings.rt_shadow_fill_level =
                kq8_core::kq8r_settings::RayTracingFillLevel::from_f32(args.pt_lights.fill);
        }
        if args.light_range_explicit {
            kq8r_settings.rt_light_reach =
                kq8_core::kq8r_settings::RayTracingLightReach::from_f32(args.pt_lights.range);
        }
        if args.light_power_explicit {
            kq8r_settings.rt_light_power =
                kq8_core::kq8r_settings::RayTracingLightPower::from_f32(args.pt_lights.power);
        }
    }
    if requested {
        log.summary(if trace { "PT: requested" } else if args.original { "PT: bypassed by --original" } else { "PT: unavailable in this build or view, using normal lighting" });
    }
    log.summary(format!(
        "paths: mode={}, game={}, user={}, config={}, logs={}",
        if app_paths.standalone { "standalone" } else { "dev" },
        app_paths.game_dir.display(),
        app_paths.user_dir.display(),
        app_paths.config_dir.display(),
        app_paths.logs_dir.display(),
    ));
    log.summary(format!(
        "mode: {} (display={}, fps={}, smooth={}, join_ms={}, widescreen_hud={}, enhanced_3p={}, enhanced_1p={}, first_person_sensitivity={}%)",
        game_mode.label(),
        kq8r_settings.display_mode.config_value(),
        effective_fps_limit.config_value(),
        effective_smooth,
        kq8r_settings.smooth_join_ms,
        effective_corners,
        effective_camera_style,
        effective_enhanced_1p,
        kq8r_settings.first_person_sensitivity,
    ));
    log.summary(smooth_line);
    if let Some(j) = join_line {
        log.summary(j);
    }
    timeline::mark(&mut log, "the program runs, its log is open (cargo's own checks come before this)");
    // Made once at start-up, so the size difference between the two
    // kinds does not matter.
    #[allow(clippy::large_enum_variant)]
    enum Scene {
        Model(Model, Option<object_light::ObjectLight>),
        Ground(Option<WorldRead>),
    }
    // How any world is built (M6 6e-1).
    let opts = world_build::Options {
        #[cfg(feature = "path-tracing")]
        trace_api: (trace && args.path_tracing && !args.surface_views && !args.ray_check).then_some(args.renderer.name()),
        #[cfg(feature = "path-tracing")]
        ray_check: trace && (args.ray_check || rt_menu_capable),
        #[cfg(feature = "path-tracing")]
        direct_sun: trace && (args.direct_sun || rt_menu_capable) && !args.surface_views,
        #[cfg(feature = "path-tracing")]
        bounce: trace && (args.bounce || rt_menu_capable) && !args.surface_views,
        surface_views: trace && args.surface_views,
        game: app_paths.game_dir.clone(),
        light: args.light,
        haze: args.haze,
        corners: effective_corners,
        camera_style: effective_camera_style,
        enhanced_1p_camera: effective_enhanced_1p,
        first_person_sensitivity: kq8r_settings.first_person_sensitivity,
        sound: args.sound,
        kept_maps: args.kept_maps.clone(),
        check_pack: args.check_pack,
    };
    let skip_menu = args.should_skip_menu();
    let loaded = match &args.model {
        // With `--skip-menu` (or test options), the world is read at
        // startup (6e-1); otherwise we start on the Main Menu (M4 4f-3)
        // and load Daventry when `New` is chosen.
        None if skip_menu => world_build::read_world(&game_dir, &args.world, &opts, None, None, &mut log)
            .map(|r| Scene::Ground(Some(r))),
        None => Ok(Scene::Ground(None)),
        Some(name) => (|| -> Result<Scene, String> {
            let world = World::open(&game_dir, &args.world)?;
            log.summary(format!("world: {}", world.name));
            // M1 step 5b: the lights for models; step 6: the haze (no
            // terrain in the model view: the note's defaults).
            let lights = load::load_object_lights(&game_dir, &world, &mut log);
            let model = load::load_model(&game_dir, &world, name, args.palette.as_deref(), None, &mut log)?;
            let haze = load::load_haze(&game_dir, &world, None, &mut log);
            Ok(Scene::Model(model, Some(object_light::ObjectLight::new(lights, args.light, haze, args.haze))))
        })(),
    };
    let mut scene = match loaded {
        Ok(s) => s,
        Err(e) => {
            log.summary(format!("error: {e}"));
            log.summary("RESULT: FAIL");
            show_startup_error(&e);
            return ExitCode::FAILURE;
        }
    };
    log.summary(format!("loading took {} ms", started.elapsed().as_millis()));
    timeline::mark(&mut log, "the world is read; the app (engine, window, graphics card) starts");
    // Written before the window opens: if the API is missing, Bevy stops
    // with "Unable to find a GPU" and this is the last line.
    log.summary(format!("renderer: asking for {}", args.renderer.name()));

    let shared = Shared {
        log: Arc::new(Mutex::new(log)),
        stats: Arc::new(Mutex::new(Stats::default())),
        audit_failed: Arc::new(std::sync::atomic::AtomicBool::new(false)),
    };
    let title = match &scene {
        Scene::Model(m, _) => format!("KQ8 viewer - {}", m.label),
        Scene::Ground(Some(_)) => format!("KQ8 viewer - {} ground", args.world),
        Scene::Ground(None) => "King's Quest: Mask of Eternity".into(),
    };
    let mut app = App::new();
    let window = if args.turbo {
        Window {
            title,
            resolution: if trace && args.fog_profile { (1920u32, 1080u32) } else { (320, 240) }.into(),
            decorations: false,
            present_mode: bevy::window::PresentMode::AutoNoVsync,
            ..default()
        }
    } else {
        Window {
            title,
            resolution: (
                kq8_core::kq8r_settings::DEFAULT_WINDOW_WIDTH,
                kq8_core::kq8r_settings::DEFAULT_WINDOW_HEIGHT,
            )
                .into(),
            mode: menu_enhanced::to_bevy_window_mode(kq8r_settings.display_mode),
            ..default()
        }
    };
    app.add_plugins(
        DefaultPlugins
            .set(WindowPlugin {
                primary_window: Some(window),
                ..default()
            })
            .set(args.renderer.plugin(trace && (args.ray_check || rt_menu_capable))),
    )
    .insert_resource(renderer::RendererChoice(args.renderer))
    .insert_resource(gui_view::NoOsCursorGrab(
        args.frames.is_some()
            || args.turbo
            || args.audit_file.is_some()
            || args.audit_watchdog,
    ))
    .add_systems(Update, renderer::report_renderer)
    .add_systems(Last, gui_view::release_cursor_on_exit);
    if args.turbo {
        app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
            std::time::Duration::from_nanos(66_666_667),
        ))
        .insert_resource(audit_view::TurboMode(true));
    }
    #[cfg(windows)]
    app.add_systems(Update, apply_window_icon);
    app.insert_resource(ClearColor(Color::srgb(0.18, 0.2, 0.24)))
    .insert_resource(shared.clone())
    .insert_resource(match &mut scene {
        Scene::Model(_, light) => light.take().expect("the model's light is put in once"),
        Scene::Ground(Some(read)) => world_build::object_light(read, &opts),
        Scene::Ground(None) => object_light::ObjectLight::new(
            kq8_data::lights::Lights::default(),
            opts.light,
            kq8_data::haze::Haze::new(10000.0, 20000.0, [0.18, 0.2, 0.24]),
            opts.haze,
        ),
    });
    object_light::add(&mut app, game_mode);
    building_light::add(&mut app);
    ground_haze::add(&mut app);
    draw_distance::add(&mut app);
    match scene {
        Scene::Model(model, _) => {
            let size: [f32; 3] = std::array::from_fn(|i| model.max[i] - model.min[i]);
            let radius = 0.5 * (size[0] * size[0] + size[1] * size[1] + size[2] * size[2]).sqrt() / UNITS_PER_METRE;
            app.insert_resource(Loaded(Some(model)))
                .insert_resource(Settings { frame_limit: args.frames, started, last_report: Instant::now(), radius })
                .insert_resource(Orbit { yaw: 0.6, pitch: 0.35, distance: radius * 3.0, default_distance: radius * 3.0 })
                .add_systems(Startup, (setup, object_light::report_lights).chain())
                .add_systems(Update, (orbit_input, place_camera, frame_stats).chain());
        }
        Scene::Ground(maybe_read) => {
            // The world's resources and start-up systems (6e-1): put in
            // and run by `world_build::build_pending` at Startup (or later
            // when a New game is started from the Main Menu, M4 4f-3).
            world_build::add(&mut app);
            shadow_map::install(&mut app, game_mode, kq8r_settings.improved_shadows);
            #[cfg(feature = "path-tracing")]
            if opts.direct_sun {
                let mut rt_lights = args.pt_lights.clone();
                if !args.ambient_explicit {
                    rt_lights.fill_mode = match kq8r_settings.rt_shadow_fill {
                        kq8_core::kq8r_settings::RayTracingFill::Off => FillMode::Off,
                        kq8_core::kq8r_settings::RayTracingFill::Flat => FillMode::Flat,
                        kq8_core::kq8r_settings::RayTracingFill::Ao => FillMode::Occluded,
                    };
                }
                if !args.fill_explicit {
                    rt_lights.fill = kq8r_settings.rt_shadow_fill_level.value();
                }
                if !args.light_range_explicit {
                    rt_lights.range = kq8r_settings.rt_light_reach.value();
                }
                if !args.light_power_explicit {
                    rt_lights.power = kq8r_settings.rt_light_power.value();
                }
                let rt_mat = match kq8r_settings.rt_material {
                    kq8_core::kq8r_settings::RayTracingMaterial::Original => BounceMaterial::Original,
                    kq8_core::kq8r_settings::RayTracingMaterial::Corrected => BounceMaterial::Corrected,
                    kq8_core::kq8r_settings::RayTracingMaterial::Neutral => BounceMaterial::Neutral,
                };
                path_tracing::add_sun(
                    &mut app,
                    opts.bounce.then_some(kq8r_settings.rt_bounces),
                    rt_mat,
                    rt_lights,
                    &kq8r_settings,
                    args.fog_profile,
                );
            }
            #[cfg(feature = "path-tracing")]
            if trace && (!args.ray_check || args.surface_views || args.direct_sun || rt_menu_capable) {
                app.add_systems(Update, path_tracing::toggle.before(light_view::paint_ground).run_if(world_build::running));
            }
            if game_mode.is_enhanced() {
                gamepad_input::install(&mut app, &mut args.key);
                modern_aim::install(&mut app);
                anti_alias::install(&mut app);
                app.add_systems(PostUpdate, (anisotropic::sync, object_light::sync_fog_settings));
                app.add_systems(Update, menu_enhanced::sync_display.before(menu_view::menu_step));
            }
            world_build::remember_options(app.world_mut(), &opts);
            if args.begin && maybe_read.is_some() {
                app.insert_resource(world_build::BeginNow(args.world.clone()));
            }
            if let Ok(game_dir) = GameDir::open(&opts.game) {
                let mut menu_res = menu_view::MenuView::load(
                    &game_dir,
                    skip_menu,
                    game_mode,
                    kq8r_settings.clone(),
                    &mut shared.log.lock().unwrap(),
                );
                if game_mode.is_enhanced() && args.camera.is_some() {
                    menu_res.style_before_override = Some(saved_style);
                }
                let factor = kq8_core::submenus::brightness_factor(menu_res.options.brightness);
                let (haze, haze_on, haze_buf) = {
                    let mut haze_res = app.world_mut().resource_mut::<object_light::HazeBuffer>();
                    haze_res.set_world(&args.world);
                    haze_res.apply_settings(&menu_res.kq8r_settings);
                    let haze_buf = haze_res.clone();
                    let mut light = app.world_mut().resource_mut::<object_light::ObjectLight>();
                    light.brightness = factor;
                    light.haze_buffer = haze_buf.clone();
                    (light.haze, light.haze_on, haze_buf)
                };
                object_light::write_haze_buffer(
                    app.world_mut().resource_mut::<Assets<bevy::render::storage::ShaderBuffer>>().as_mut(),
                    &haze_buf,
                    &haze,
                    haze_on,
                    factor,
                );
                app.insert_resource(menu_res);
                if maybe_read.is_none() {
                    if let Some(snd) = sound_view::SoundSim::new(&game_dir, "Daventry", opts.sound, Vec::new(), None) {
                        app.insert_resource(snd);
                    }
                }
            }
            app.init_resource::<gui_view::ScreenFrame>()
                .init_resource::<movie_view::MoviePlayer>()
                .init_resource::<terrain_view::DebugHudShown>()
                .insert_resource(menu_enhanced::FpsLimiter::new(effective_fps_limit))
                .add_systems(Last, menu_enhanced::fps_limit_step);
            if let Some(read) = maybe_read {
                app.world_mut().resource_mut::<world_build::PendingWorld>().0 = Some((read, opts));
            }
            app.insert_resource(Settings { frame_limit: args.frames, started, last_report: Instant::now(), radius: 0.0 })
                .insert_resource(connor_view::StartLift(args.lift))
                .insert_resource(connor_view::HoldIntent(args.hold))
                .insert_resource(connor_view::JumpAt(args.jump.clone()))
                .insert_resource(connor_view::TurnAt(args.turn))
                .insert_resource(connor_view::StartAt(args.at))
                .insert_resource(door_view::ClickAt(args.click))
                .insert_resource(door_view::SpecialAt(args.special))
                .insert_resource(door_view::CommandAt(args.command))
                .insert_resource(if args.turbo { console::Console::disabled() } else { console::Console::start() })
                .insert_resource(console::ConsoleAt(args.console))
                .init_resource::<menu_view::ConsoleSaveRequests>()
                .insert_resource(door_view::RightAt(args.right))
                .init_resource::<object_light::SetHaze>()
                .init_resource::<ground_anim_view::GroundAsks>()
                .init_resource::<effects_view::EmitterAsks>()
                .init_resource::<ground_drain_view::DrainSim>()
                .insert_resource(door_view::AimAt(args.aim))
                .insert_resource(door_view::SwingAt(args.swing))
                .insert_resource(door_view::HeldItem(args.item, args.combat_level))
                .insert_resource(door_view::AiOff(args.no_ai))
                .insert_resource(door_view::GodStart(args.god))
                .insert_resource(gui_view::KeyAt(args.key))
                .init_resource::<debug_menu::DebugMenu>()
                .init_resource::<terrain_view::HiddenObjectsShown>()
                // Game logic at the original's 15 updates per second
                // (docs/DESIGN.md, M2 "Physics rate").
                .insert_resource(Time::<Fixed>::from_hz(kq8_core::UPDATES_PER_SECOND))
                // Doors first, so a door's box is where it is drawn when
                // Connor moves (M3 step 3a).
                .add_systems(FixedUpdate, (console::console_step, draw_distance::apply_collider_switches, game_camera::camera_flight_step, door_view::door_step, connor_view::late_set_step, door_view::character_gravity, connor_view::connor_step, connor_view::push_apply, rope_view::rope_step, door_view::trap_step, connor_view::first_person_step, talk_view::talk_step, door_view::apply_loads, copies_view::spawn_copies, game_camera::camera_step, effects_view::effects_step, anim_view::anim_step).chain().run_if(world_build::running))
                .add_systems(Startup, (menu_view::setup_menu, world_build::build_pending).chain())
                .add_systems(world_build::BuildWorld, (terrain_view::setup_ground, terrain_view::setup_objects, terrain_view::setup_h_label, ground_anim_view::setup_ground_anim, light_view::setup_light_label, object_light::report_lights, ground_haze::report_ground_haze).chain())
                .add_systems(Update, ((game_camera::camera_input, terrain_view::fly_input, game_camera::teleport_to_camera).chain(), connor_view::connor_keys, door_view::door_click_input, connor_view::connor_draw, door_view::door_draw, door_view::hide_deleted, (item_view::item_draw, item_view::corpse_draw, item_view::bolt_draw), effects_view::effects_draw, ground_anim_view::ground_anim_step, ground_anim_view::ground_anim_draw, (anim_view::anim_draw, terrain_view::static_bmp_swap_step), potion_view::dither_step, connor_view::unlit_step, game_camera::camera_draw, (terrain_view::toggle_markers, terrain_view::toggle_debug_hud, door_view::toggle_ai, door_view::toggle_god), light_view::report_light, terrain_view::update_camera_label, terrain_view::report_camera).chain().run_if(world_build::running))
                .add_systems(Update, frame_stats.after(terrain_view::report_camera))
                // Haze (M1 step 6): its on-screen line, the log (toggled from F10 debug menu).
                .add_systems(world_build::BuildWorld, (object_light::setup_haze_label, door_view::setup_ai_label, door_view::setup_god_label))
                // Captions (M4 4a-4).
                .add_systems(world_build::BuildWorld, (talk_view::setup_caption, talk_view::setup_caption_picture, gui_view::setup_gui))
                // The panels (M4 4c-2), before the caption is placed on them.
                .add_systems(FixedUpdate, map_view::map_install.before(console::console_step).run_if(world_build::running))
                // Arriving through a portal (M6 6e-4b), before the doors'
                // update takes the requests.
                .add_systems(FixedUpdate, portal_view::arrival_step.after(console::console_step).before(door_view::door_step).run_if(world_build::running))
                // The Portal state's hand-over after Yes (M6 6e-6b).
                .add_systems(FixedUpdate, portal_view::leave_step.after(door_view::door_step).before(door_view::trap_step).run_if(world_build::running))
                // world.cs Begin on a new world's first update (M6 6e-5).
                .add_systems(FixedUpdate, world_build::begin_step.after(console::console_step).before(portal_view::arrival_step).run_if(world_build::running))
                .add_systems(FixedUpdate, ground_drain_view::ground_drain_step.after(door_view::trap_step).run_if(world_build::running))
                .add_systems(FixedUpdate, map_view::map_step.after(door_view::trap_step).before(gui_view::gui_step).run_if(world_build::running))
                .add_systems(FixedUpdate, gui_view::gui_step.after(talk_view::talk_step).run_if(world_build::running))
                .add_systems(FixedUpdate, (potion_view::orbit_step, potion_view::look_step, potion_view::translucent_step).after(gui_view::gui_step).run_if(world_build::running))
                .add_systems(FixedUpdate, audit_view::audit_step.after(anim_view::anim_step).after(gui_view::gui_step).run_if(world_build::running))
                .add_systems(Update, (audit_view::audit_batch_input_sync, audit_view::audit_advance_step).chain().after(movie_view::movie_step))
                // Characters' shadows (M4 4d-7b-2), with this frame's poses.
                .add_systems(Update, gui_view::fit_screen)
                .add_systems(Update, debug_menu::debug_menu_toggle.before(menu_view::menu_step))
                .add_systems(Update, (debug_menu::debug_menu_interact, debug_menu::debug_menu_scroll).chain().after(debug_menu::debug_menu_toggle))
                .add_systems(Update, (menu_view::menu_camera_step, menu_view::menu_step, movie_view::movie_step, menu_view::menu_pointer_draw).chain().after(gui_view::fit_screen))
                .add_systems(Update, gui_view::pointer_draw.after(menu_view::menu_pointer_draw).after(door_view::door_click_input))
                .add_systems(Update, (gui_view::gui_layout_log, gui_view::popup_step, gui_view::gui_draw.before(game_camera::camera_input), talk_view::caption_draw, talk_view::caption_picture_draw, talk_view::mouth_draw).chain().after(menu_view::menu_step).run_if(world_build::playing))
                // Sound effects (M3 3h-2) and menu theme / SFX (M4 4f-3).
                .add_systems(Update, sound_view::sound_step.after(menu_view::menu_step).after(game_camera::camera_draw))
                .add_systems(Update, (object_light::apply_set_haze, object_light::sync_background, object_light::report_haze, draw_distance::update_activity, scene_lights::gather_lights, smooth_view::write_joins, light_view::paint_ground, wall_lights::light_walls).chain().after(game_camera::camera_draw).run_if(world_build::running));
            if let Some(runner) = audit_runner {
                app.insert_resource(runner);
            }
        }
    }
    timeline::add_marks(&mut app);
    {
        let _cursor_clip_guard = gui_view::OsCursorClipGuard;
        app.run();
    }
    // The console's typing line gives the terminal back.
    console::close_screen();

    let mut log = shared.log.lock().unwrap();
    let s = shared.stats.lock().unwrap();
    let avg = if s.frames > 0 { s.total_frame_ms / s.frames as f64 } else { 0.0 };
    log.summary(format!(
        "window closed: frames={} first_frame_after_ms={:?} average_frame_ms={avg:.2} worst_frame_ms={:.2}",
        s.frames, s.first_frame_after_ms, s.worst_frame_ms
    ));
    let audit_failed = shared.audit_failed.load(std::sync::atomic::Ordering::Relaxed);
    let ok = s.frames > 0 && !audit_failed;
    log.summary(if ok {
        "RESULT: PASS (window ran; whether it looks right needs your eyes)"
    } else if audit_failed {
        "RESULT: FAIL (cutscene audit reported failure(s))"
    } else {
        "RESULT: FAIL (no frames drawn)"
    });
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn setup(
    mut commands: Commands,
    mut loaded: ResMut<Loaded>,
    shared: Res<Shared>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<object_light::ObjectMaterial>>,
    mut images: ResMut<Assets<Image>>,
    light: Res<object_light::ObjectLight>,
) {
    let model = loaded.0.take().expect("model is loaded once");
    let centre: [f32; 3] = std::array::from_fn(|i| 0.5 * (model.min[i] + model.max[i]));
    let mut log = shared.log.lock().unwrap();
    let mut vertices = 0;
    let (mut outward, mut triangles) = (0, 0);
    // Corner light in the model's own orientation (M1 5b), for the log.
    let (mut lit_min, mut lit_max, mut lit_sum, mut lit_n) = (f32::MAX, f32::MIN, 0.0f32, 0usize);
    let (mut normals, mut normals_out) = (0, 0);
    for group in model.groups {
        for t in &group.triangles {
            // Check from the numbers: does the front face point away from
            // the model's centre? (Expected for most triangles of a
            // box-like model such as the chest.)
            let [a, b, c] = [0, 2, 1].map(|k| Vec3::from(to_bevy(t.positions[k], centre)));
            triangles += 1;
            outward += ((b - a).cross(c - a).dot((a + b + c) / 3.0) > 0.0) as usize;
            // The same check for the corner normals (M1 5b).
            for (n, p) in t.normals.iter().zip(t.positions) {
                normals += 1;
                normals_out += usize::from(Vec3::from(direction_to_bevy(*n)).dot(Vec3::from(to_bevy(p, centre))) > 0.0);
            }
            if group.shading.lighting == Lighting::Smooth {
                for n in t.normals {
                    let l = light.corner_light(Vec3::from(direction_to_bevy(n)))[0];
                    (lit_min, lit_max, lit_sum, lit_n) = (lit_min.min(l), lit_max.max(l), lit_sum + l, lit_n + 1);
                }
            }
        }
        vertices += group.triangles.len() * 3;
        let material = object_light::object_material(group.look, group.shading, &light, &mut images);
        commands.spawn((Mesh3d(meshes.add(model_mesh(&group.triangles, group.shading.lighting, centre))), MeshMaterial3d(materials.add(material))));
        log.detail(format!("spawned mesh for material {} ({} triangles)", group.material, group.triangles.len()));
    }
    log.summary(format!("corner normals pointing away from the model centre: {normals_out} of {normals}"));
    if lit_n > 0 {
        log.summary(format!(
            "corner light (red) over {lit_n} smooth corners, model unturned: min {lit_min:.3} mean {:.3} max {lit_max:.3}",
            lit_sum / lit_n as f32
        ));
    }
    log.summary(format!(
        "front faces pointing away from the model centre: {outward} of {triangles} triangles"
    ));
    log.summary(format!(
        "spawned: vertices={vertices} centre_moved_to_origin=({:.1}, {:.1}, {:.1}) game units",
        centre[0], centre[1], centre[2]
    ));
    // Colours as computed, no tone-mapping curve (M1 step 4b).
    // No tone mapping, so no dithering either (it would do nothing).
    commands.spawn((
        Camera3d::default(),
        bevy::core_pipeline::tonemapping::Tonemapping::None,
        bevy::core_pipeline::tonemapping::DebandDither::Disabled,
        // 4c-10: no smoothing of the panels' edges.
        bevy::ui_render::UiAntiAlias::Off,
        Transform::default(),
    ));
}

/// A direction (a normal) from game space to Bevy space, length kept.
fn direction_to_bevy(n: [f32; 3]) -> [f32; 3] {
    [n[0], n[2], -n[1]]
}

/// A mesh of model triangles for `object_light::ObjectMaterial` (M1
/// step 5b). The game's front faces list their corners clockwise; Bevy's
/// are counter-clockwise, so the corners go in reverse order
/// (models-and-textures.md, Q2); the axis change in `to_bevy` is a
/// rotation, so it does not change the order. Each corner carries its
/// normal; for flat lighting all three carry the first corner's
/// (object-lighting.md rule 7).
fn model_mesh(triangles: &[Triangle], lighting: Lighting, centre: [f32; 3]) -> Mesh {
    let mut positions = Vec::with_capacity(triangles.len() * 3);
    let mut uvs = Vec::with_capacity(triangles.len() * 3);
    let mut normals = Vec::with_capacity(triangles.len() * 3);
    let mut balls = Vec::with_capacity(triangles.len() * 3);
    for t in triangles {
        // The part's ball for point lights (object-lighting.md rule 24).
        let [x, y, z, radius] = t.part_ball;
        let c = to_bevy([x, y, z], centre);
        for k in [0, 2, 1] {
            positions.push(to_bevy(t.positions[k], centre));
            uvs.push(t.uvs[k]);
            let n = if lighting == Lighting::Flat { t.normals[0] } else { t.normals[k] };
            normals.push(direction_to_bevy(n));
            balls.push([c[0], c[1], c[2], radius]);
        }
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(object_light::ATTRIBUTE_PART_BALL, balls)
}

/// A building's mesh for `building_light::BuildingMaterial` (M1 step 5c):
/// `model_mesh` plus each corner's place in the building's light picture,
/// in the same corner order.
fn building_mesh(group: &load::Group, corners: &building_light::WallCorners) -> Mesh {
    let light_uvs: Vec<[f32; 2]> = group.light_uvs.iter().flat_map(|uv| [0, 2, 1].map(|k| uv[k])).collect();
    model_mesh(&group.triangles, Lighting::None, [0.0; 3])
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, light_uvs)
        .with_inserted_attribute(building_light::ATTRIBUTE_WALL_SURFACE, corners.attribute(&group.triangles))
}

/// A triangle list (corners already in Bevy's counter-clockwise order).
fn mesh_from(positions: Vec<[f32; 3]>, uvs: Vec<[f32; 2]>) -> Mesh {
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    mesh.compute_flat_normals();
    mesh
}

fn orbit_input(
    mut orbit: ResMut<Orbit>,
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    time: Res<Time>,
    mut commands: Commands,
) {
    if buttons.pressed(MouseButton::Left) {
        orbit.yaw -= motion.delta.x * 0.005;
        orbit.pitch += motion.delta.y * 0.005;
    }
    let turn = 1.5 * time.delta_secs();
    if keys.pressed(KeyCode::ArrowLeft) {
        orbit.yaw += turn;
    }
    if keys.pressed(KeyCode::ArrowRight) {
        orbit.yaw -= turn;
    }
    if keys.pressed(KeyCode::ArrowUp) {
        orbit.pitch += turn;
    }
    if keys.pressed(KeyCode::ArrowDown) {
        orbit.pitch -= turn;
    }
    orbit.pitch = orbit.pitch.clamp(-1.5, 1.5);
    if scroll.delta.y != 0.0 {
        orbit.distance *= 0.9f32.powf(scroll.delta.y.signum());
    }
    if keys.just_pressed(KeyCode::KeyR) {
        orbit.yaw = 0.6;
        orbit.pitch = 0.35;
        orbit.distance = orbit.default_distance;
    }
    if keys.just_pressed(KeyCode::Escape) {
        commands.write_message(AppExit::Success);
    }
}

fn place_camera(orbit: Res<Orbit>, settings: Res<Settings>, mut camera: Single<&mut Transform, With<Camera3d>>) {
    let d = orbit.distance.max(settings.radius * 0.2);
    let eye = Vec3::new(
        d * orbit.pitch.cos() * orbit.yaw.sin(),
        d * orbit.pitch.sin(),
        d * orbit.pitch.cos() * orbit.yaw.cos(),
    );
    **camera = Transform::from_translation(eye).looking_at(Vec3::ZERO, Vec3::Y);
}

fn frame_stats(
    mut benchmark: Local<(Option<Instant>, Vec<u128>)>,
    mut settings: ResMut<Settings>,
    shared: Res<Shared>,
    orbit: Option<Res<Orbit>>,
    time: Res<Time>,
    mut commands: Commands,
) {
    let mut s = shared.stats.lock().unwrap();
    s.frames += 1;
    // A bounded run can use a simulated clock. Measure real frame intervals
    // after warm-up separately from the game's delta time.
    if let Some(limit) = settings.frame_limit {
        if s.frames > 120 {
            if let Some(last) = benchmark.0.replace(Instant::now()) {
                benchmark.1.push(last.elapsed().as_micros());
            }
            if s.frames == limit && !benchmark.1.is_empty() {
                let samples = &mut benchmark.1;
                samples.sort_unstable();
                let n = samples.len();
                shared.log.lock().unwrap().summary(format!(
                    "wall clock after warm-up: {n} frames, median {} us, p95 {} us",
                    samples[n / 2], samples[(95 * n).div_ceil(100) - 1]
                ));
            }
        }
    }
    let ms = time.delta_secs() * 1000.0;
    if s.frames == 1 {
        s.first_frame_after_ms = Some(settings.started.elapsed().as_millis());
        if let Ok(mut log) = shared.log.try_lock() {
            timeline::mark(&mut log, "the first frame is drawn");
        }
    } else {
        // The first frame's time includes start-up, so it is left out.
        s.total_frame_ms += ms as f64;
        s.worst_frame_ms = s.worst_frame_ms.max(ms);
        s.window_worst_ms = s.window_worst_ms.max(ms);
        s.window_frames += 1;
    }
    if settings.last_report.elapsed().as_secs_f32() >= 2.0 {
        settings.last_report = Instant::now();
        // try_lock: while a world is read on its thread (6e-4a) the
        // reader holds the log; this line is skipped then.
        if let Ok(mut log) = shared.log.try_lock() {
            log.detail(format!(
                "frames={} last_frame_ms={ms:.2} worst_frame_ms={:.2} last_2s: {} frames, slowest {:.2} ms; {}{}",
                s.frames,
                s.worst_frame_ms,
                s.window_frames,
                s.window_worst_ms,
                smooth_view::report(),
                orbit.map_or(String::new(), |o| format!(" camera yaw={:.2} pitch={:.2} distance={:.2}", o.yaw, o.pitch, o.distance))
            ));
        }
        (s.window_worst_ms, s.window_frames) = (0.0, 0);
    }
    if settings.frame_limit.is_some_and(|n| s.frames >= n) {
        commands.write_message(AppExit::Success);
    }
}

#[cfg(test)]
mod tests {
    use super::format_missing_game_error;
    use std::path::Path;

    #[test]
    fn missing_game_error_hides_dev_mask_default_and_preserves_explicit_error() {
        let auto_msg = format_missing_game_error(None, "MASK does not look like a KQ8 install");
        assert!(!auto_msg.contains("MASK"));
        assert!(auto_msg.contains("Mask.exe and data/"));

        let explicit_msg = format_missing_game_error(
            Some(Path::new("D:\\Bad")),
            "D:\\Bad does not look like a KQ8 install",
        );
        assert!(explicit_msg.contains("D:\\Bad does not look like a KQ8 install"));
        assert!(explicit_msg.contains("Mask.exe and data/"));
    }
}
