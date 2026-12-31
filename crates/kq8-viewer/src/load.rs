//! Finding a model, its textures and the palette in the game files, and
//! turning them into plain triangle lists and RGBA images. No Bevy here.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;

use kq8_data::game_dir::{VOLUMES, WORLDS};
use kq8_data::palette::Rgb;
use kq8_data::shape::{bounds, Triangle};
use kq8_data::{Bitmap, GameDir, Lighting, MaterialKind, Palette, Shape, VolArchive};

use crate::log::Log;

/// The archives of one world, opened once.
pub struct World {
    pub name: String,
    patch_dir: Option<std::path::PathBuf>,
    vols: Vec<(String, VolArchive)>,
    /// Textures already read and converted, by name and palette (2,855
    /// loads were 264 textures in Daventry; the user asked for faster
    /// loading, 2026-10-23).
    textures: std::sync::Mutex<std::collections::HashMap<(String, u64), Look>>,
    /// Model files already read and parsed, by the name asked for, with
    /// where they were found and their size (974 reads were 863 files in
    /// Daventry; one parse also lets the packer share a file's points).
    shapes: std::sync::Mutex<std::collections::HashMap<String, ParsedModel>>,
    /// Small entries already unpacked (under `KEEP_UNPACKED` bytes: the
    /// palette was unpacked 235 times in Daventry, each object's `.kq` once
    /// per copy), by their label.
    unpacked: std::sync::Mutex<std::collections::HashMap<String, Vec<u8>>>,
    /// Palettes already read, by what was asked for (each still model read
    /// the world's palette again: 235 times in Daventry).
    palettes: std::sync::Mutex<std::collections::HashMap<Option<String>, [Rgb; 256]>>,
}

/// Entries up to this size are kept once unpacked (models and textures
/// have their own caches).
const KEEP_UNPACKED: usize = 64 * 1024;

/// A model file parsed: where it was found, the parse, its size.
type ParsedModel = (String, std::sync::Arc<Shape>, usize);

impl World {
    pub fn open(game: &GameDir, name: &str) -> Result<Self, String> {
        let canonical = WORLDS
            .iter()
            .find(|w| w.eq_ignore_ascii_case(name))
            .ok_or(format!("unknown world '{name}'; known: {}", WORLDS.join(", ")))?;
        let mut vols = Vec::new();
        for v in VOLUMES {
            if let Some(path) = game.volume_path(canonical, v) {
                let a = VolArchive::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                vols.push((v.to_string(), a));
            }
        }
        let patch_dir = game.find(&format!("{canonical}/patch"));
        Ok(World { name: canonical.to_string(), patch_dir, vols, textures: Default::default(), shapes: Default::default(), unpacked: Default::default(), palettes: Default::default() })
    }

    fn patch_files(&self) -> Vec<(String, std::path::PathBuf)> {
        let Some(dir) = &self.patch_dir else { return Vec::new() };
        let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
        let mut files: Vec<_> = entries
            .filter_map(Result::ok)
            .filter_map(|e| {
                let path = e.path();
                if !path.is_file() {
                    return None;
                }
                let name = e.file_name().to_str()?.to_string();
                Some((name, path))
            })
            .collect();
        files.sort_by_key(|(n, _)| n.to_ascii_lowercase());
        files
    }

    pub fn patch_override_names(&self) -> Vec<String> {
        self.patch_files().into_iter().map(|(n, _)| n).collect()
    }

    fn load_patch(&self, name: &str) -> Option<Result<(String, Vec<u8>), String>> {
        let dir = self.patch_dir.as_ref()?;
        let path = kq8_data::game_dir::find_ci(dir, name)?;
        if !path.is_file() {
            return None;
        }
        let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or(name);
        let label = format!("patch:{}/{}", self.name, file_name);
        Some(std::fs::read(&path).map(|data| (label, data)).map_err(|e| format!("{}: {e}", path.display())))
    }

    /// Unpacks the first entry called `name` (any case) from `<World>/patch/`
    /// or any archive. Returns `patch:<World>/<NAME>` or `vol:<World>/<volume>/<NAME>`.
    pub fn load(&self, name: &str) -> Option<Result<(String, Vec<u8>), String>> {
        if let Some(found) = self.load_patch(name) {
            return Some(found);
        }
        self.vols.iter().find_map(|(v, a)| {
            let e = a.find(name)?;
            let label = format!("vol:{}/{v}/{}", self.name, e.name);
            Some(self.unpack(a, e, &label).map(|data| (label, data)))
        })
    }

    /// Unpacks `name` (any case) from the specific volume `volume` (e.g.
    /// `"8gui"`, `"resource"`).
    pub fn load_from(&self, volume: &str, name: &str) -> Option<Result<(String, Vec<u8>), String>> {
        self.vols.iter().find_map(|(v, a)| {
            if !v.eq_ignore_ascii_case(volume) {
                return None;
            }
            let e = a.find(name)?;
            let label = format!("vol:{}/{v}/{}", self.name, e.name);
            Some(self.unpack(a, e, &label).map(|data| (label, data)))
        })
    }

    /// Unpacks entry `e` of archive `a`, small ones only once.
    fn unpack(&self, a: &VolArchive, e: &kq8_data::vol::VolEntry, label: &str) -> Result<Vec<u8>, String> {
        if let Some(data) = self.unpacked.lock().unwrap().get(label) {
            return Ok(data.clone());
        }
        let _t = crate::timeline::Timer::new(crate::timeline::Counter::Unpack);
        crate::timeline::seen(crate::timeline::Counter::Unpack, label);
        let data = a.unpack(e).map(|u| u.data).map_err(|e| e.to_string())?;
        if data.len() <= KEEP_UNPACKED {
            self.unpacked.lock().unwrap().insert(label.to_string(), data.clone());
        }
        Ok(data)
    }

    /// Every entry whose name ends with `ext` (any case), with official
    /// `<World>/patch/` files overriding matching archive entries.
    pub fn entries_ending(&self, ext: &str) -> Vec<(String, String, Result<Vec<u8>, String>)> {
        let ext = ext.to_ascii_lowercase();
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for (name, path) in self.patch_files() {
            if !name.to_ascii_lowercase().ends_with(&ext) {
                continue;
            }
            seen.insert(name.to_ascii_lowercase());
            let label = format!("patch:{}/{}", self.name, name);
            let data = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()));
            out.push((name, label, data));
        }
        for (v, a) in &self.vols {
            for e in a.entries() {
                let lower = e.name.to_ascii_lowercase();
                if !lower.ends_with(&ext) || seen.contains(&lower) {
                    continue;
                }
                let label = format!("vol:{}/{v}/{}", self.name, e.name);
                let data = self.unpack(a, e, &label);
                out.push((e.name.clone(), label, data));
            }
        }
        out
    }
}

/// Everything the window needs, already converted.
pub struct Model {
    pub label: String,
    /// One group per material index that has triangles.
    pub groups: Vec<Group>,
    /// Model-space bounds in game units (Z up).
    pub min: [f32; 3],
    pub max: [f32; 3],
    /// Which sequence was drawn and why, for the log.
    pub frame_note: String,
    /// Buildings only: the light maps of all surfaces in one picture (M1
    /// 5c, `building_light`); `None` for models.
    pub light_atlas: Option<crate::building_light::LightAtlas>,
    /// Buildings only (`object-lighting.md` rule 12): alternate `.dil`
    /// light map swapped in by `useAlternateLightmap`.
    pub alt_light_atlas: Option<crate::building_light::LightAtlas>,
    /// Buildings only: each surface's corners in model space (game units),
    /// for the walls' haze (M1 6f, object-lighting.md rule 29); empty for
    /// models.
    pub surfaces: Vec<Vec<[f32; 3]>>,
    /// The lights the model carries in the shown frame (object-lighting.md
    /// rule 26b, M1 7c-1), model space.
    pub lights: Vec<kq8_data::shape::ModelLight>,
    /// Buildings with a usable `.dil` only: what point lights on its
    /// surfaces need (M1 7d, rule 16).
    pub wall_light: Option<std::sync::Arc<crate::wall_lights::WallData>>,
    /// Buildings with a valid alternate `.dil` only (`object-lighting.md` rule 12).
    pub alt_wall_light: Option<std::sync::Arc<crate::wall_lights::WallData>>,
    /// Whether this building starts on its alternate light map (`usingAltLighting=1`).
    pub start_alt_light: bool,
    /// The ball stored in its `.kqs` file (radius, centre in its own
    /// space; `characters.md` rule 37 (2), Q135); `None` for buildings.
    pub ball: Option<(f32, [f32; 3])>,
}

pub struct Group {
    pub material: i32,
    pub triangles: Vec<Triangle>,
    pub look: Look,
    /// How the material is lit and hazed (object-lighting.md rules 7, 20).
    pub shading: Shading,
    /// Buildings only: per triangle, its corners' coordinates in the
    /// building's light picture (same corner order); empty for models.
    pub light_uvs: Vec<[[f32; 2]; 3]>,
}

/// How a model material is lit and hazed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shading {
    /// object-lighting.md rule 7.
    pub lighting: Lighting,
    /// Material flag `0x10000`: half the haze (rule 20).
    pub haze_halved: bool,
}

impl Shading {
    /// Full brightness, normal haze (buildings, missing materials).
    pub const PLAIN: Shading = Shading { lighting: Lighting::None, haze_halved: false };
}

/// A model material's lighting kind (object-lighting.md rule 7) and haze
/// flag (rule 20). Shading bits the note doesn't cover, or no material:
/// full brightness (STAND-IN; no model material in the data has other
/// bits).
pub fn material_shading(m: Option<&kq8_data::Material>) -> Shading {
    Shading {
        lighting: m.and_then(|m| m.lighting()).unwrap_or(Lighting::None),
        haze_halved: m.is_some_and(|m| m.flags & 0x10000 != 0),
    }
}

/// Which animation frame to draw: (sequence/loop name, start 0..1, repeats).
pub type StartAt<'a> = Option<(&'a str, f32, bool)>;

#[derive(Clone)]
pub enum Look {
    Texture { name: String, width: u32, height: u32, rgba: Vec<u8> },
    Color([u8; 3]),
    /// No usable material: drawn in a warning colour.
    Missing(String),
}

pub fn load_model(
    game: &GameDir,
    world: &World,
    model: &str,
    palette_spec: Option<&str>,
    start: StartAt,
    log: &mut Log,
) -> Result<Model, String> {
    let _t = crate::timeline::Timer::new(crate::timeline::Counter::Model);
    crate::timeline::seen(crate::timeline::Counter::Parse, model);
    let (label, shape, size) = model_shape(game, world, model)?;
    log.summary(format!("model: {label} ({size} bytes)"));
    let (rest, frame_note) = match start {
        None => (shape.rest_sequence(), "first frame".to_string()),
        Some((name, at, repeat)) => match shape.start_sequence(name, at, repeat) {
            Some(f) => {
                // Frame transforms are steps the whole object makes during
                // an animation (models-and-textures.md Q1 b). Starting past
                // frame 0 would mean the earlier steps have been taken;
                // they are not applied here, so say whether there are any.
                let first = f.sequence - f.frame;
                let moving = (first + 1..=f.sequence).any(|q| {
                    shape.sequences.get(q).is_some_and(|s| s.transform.p != [0.0; 3] || s.transform.rotates())
                });
                (
                    f.sequence,
                    format!(
                        "frame {} of {} in loop '{name}'{}{}",
                        f.frame,
                        f.frames,
                        if f.fell_back { " (no loop by that name; first loop used)" } else { "" },
                        if moving { " WARNING: earlier frames move the object; those steps are not applied" } else { "" }
                    ),
                )
            }
            None => (shape.rest_sequence(), format!("loop '{name}' has no frames; first frame")),
        },
    };
    let geometry = shape.geometry(rest);
    log.summary(format!(
        "shape: v{} nodes={} sequences={} loops={} meshes={} lights={} rest_sequence={}",
        shape.version,
        shape.nodes.len(),
        shape.sequences.len(),
        shape.loops.len(),
        shape.meshes.len(),
        shape.lights.len(),
        rest
    ));
    for p in &geometry.problems {
        log.summary(format!("  geometry problem: {p}"));
    }
    // A start frame with no triangles is drawn as nothing (the Wizard's
    // magic map: `Map1.KQS` frame 0 is empty, the map appears as `Map1`
    // plays); its box is then every frame's together (ours). No triangles
    // in any frame: no model.
    let (min, max) = match bounds(&geometry.triangles) {
        Some(b) => b,
        None => {
            let all: Vec<Triangle> = (0..shape.sequences.len()).flat_map(|q| shape.geometry(q).triangles).collect();
            let b = bounds(&all).ok_or(format!("{label}: sequence {rest} ({frame_note}) has no triangles, nor any other frame"))?;
            log.summary(format!("{label}: sequence {rest} ({frame_note}) has no triangles: nothing drawn in it; box from all {} frames", shape.sequences.len()));
            b
        }
    };
    log.summary(format!(
        "rest pose: triangles={} min=({:.1}, {:.1}, {:.1}) max=({:.1}, {:.1}, {:.1}) (game units, Z up)",
        geometry.triangles.len(),
        min[0], min[1], min[2], max[0], max[1], max[2]
    ));

    let palette = load_palette(world, palette_spec, game, log)?;
    let list = shape.materials.as_ref().map(|m| m.materials.as_slice()).unwrap_or(&[]);
    let mut by_material: BTreeMap<i32, Vec<Triangle>> = BTreeMap::new();
    for t in geometry.triangles {
        by_material.entry(t.material).or_default().push(t);
    }
    let mut groups = Vec::new();
    for (index, triangles) in by_material {
        let look = match usize::try_from(index).ok().and_then(|i| list.get(i)) {
            None => Look::Missing(format!("material index {index} not in list of {}", list.len())),
            Some(m) => match m.kind() {
                MaterialKind::Texture => load_texture(world, game, &m.texture, &palette, log),
                MaterialKind::Rgb => Look::Color(m.rgb),
                k => Look::Missing(format!("material kind {k:?}")),
            },
        };
        let what = match &look {
            Look::Texture { name, width, height, .. } => format!("texture {name} {width}x{height}"),
            Look::Color(c) => format!("colour {c:?}"),
            Look::Missing(why) => format!("MISSING ({why}), drawn magenta"),
        };
        let m = usize::try_from(index).ok().and_then(|i| list.get(i));
        let shading = material_shading(m);
        log.summary(format!(
            "  material {index}: flags={} triangles={} {shading:?} -> {what}",
            m.map_or("-".into(), |m| format!("0x{:X}", m.flags)),
            triangles.len()
        ));
        groups.push(Group { material: index, triangles, look, shading, light_uvs: Vec::new() });
    }
    let lights = shape.sequence_lights(rest);
    if !lights.is_empty() {
        log.summary(format!("  carries {} light(s) in its shown frame (rule 26b)", lights.len()));
    }
    Ok(Model { label, groups, min, max, frame_note, light_atlas: None, alt_light_atlas: None, surfaces: Vec::new(), lights, wall_light: None, alt_wall_light: None, start_alt_light: false, ball: Some((shape.radius, shape.center)) })
}

/// The movements M2 uses: step 2b (connor-movement.md "Which movement
/// plays"), the falls of step 2c/2e (connor-physics.md "Falling off an
/// edge"), the crash (2d-4), the jumps (2e), the start and stop transitions (2g,
/// connor-movement.md "Starting and stopping") and wading (2h, water.md).
/// Transitions to or via a movement not listed here are skipped. M4 4e-7
/// adds his gestures; M5 5c-4 his flinch and deaths from a hit.
pub const CONNOR_MOVEMENTS: [&str; 63] = [
    "stop",
    "walk",
    "run",
    "back",
    "left",
    "right",
    "jumphold",
    "jumpend",
    "jumpdie",
    "crash",
    "stopwalk",
    "stoprun",
    "walkstopleft",
    "stopwalkstop",
    "walkstopright",
    "runstopright",
    "runstopleft",
    "stoprunstop",
    "jump",
    "runJump",
    "runJumpHold",
    "runJumpDie",
    "jumprun",
    "jumpstop",
    "backJump",
    "backJumpHold",
    "backJumpEnd",
    "backJumpDie",
    "waterwalk",
    "waterrun",
    "walkwaterwalk",
    "waterwalkwalk",
    "runwaterrun",
    "waterrunrun",
    // Pushing (M3 3j, pushing.md rule 6) and its stops.
    "push",
    "pushleft",
    "pushright",
    // His gestures (M4 4e-7, conversation.md rule 18: lip-sync codes 8-15).
    "gesturea",
    "gestureb",
    "gesturec",
    "gestured",
    "gesturee",
    "gesturef",
    "gestureg",
    "gestureh",
    // Hit (M5 5c-4, fighting.md rule 29): the flinch, the deaths.
    "react",
    "reactback",
    "magicReact",
    "pullunder",
    "die",
    "dropweapon",
    "firedie",
    "icedie",
    // Leaving and arriving through portals (M6 6e-4b, world-change.md
    // rules 4, 20; the portal files' enterAnim / exitAnim from his own
    // list).
    "teleportdown",
    "teleportup",
    "out",
    "portal",
    "portalx",
    "walkend",
    // The stone jumps of the tile states (batch 2 D-4, tile-puzzle.md
    // rule 11; Dead City, Swamp, Barren).
    "tilejump1",
    "tilejump2",
    "tilebackjump",
    "tilebackjump2",
];

/// One of Connor's movements: its animation and playback speed.
pub struct ConnorMovement {
    pub name: &'static str,
    /// Index into `ConnorAssets::animations`.
    pub animation: usize,
    pub speed: f32,
    /// The `loop=` start position (`anim-scripts.md` rule 5, Q138 e).
    pub start: f32,
    /// True = repeats; false = plays once.
    pub repeat: bool,
    /// `loop=` 6th field: can be cut short.
    pub cut_short: bool,
    /// Its `transitionN` lines whose movements are all loaded.
    pub transitions: Vec<kq8_core::connor::Transition>,
    /// Its `cueN` lines (M3 3h-4).
    pub cues: Vec<(f32, String)>,
}

pub struct ConnorAssets {
    pub movements: Vec<ConnorMovement>,
    pub animations: Vec<Animation>,
    /// `MASK/Connor.sae`.
    pub keys: Vec<kq8_data::action_map::Binding>,
    /// `MASK/Camera.sae`.
    pub camera_keys: Vec<kq8_data::action_map::Binding>,
    /// His collision box, the `Connor` entry of `GAME/patch/BOUNDS.KQ`
    /// (connor-physics.md "Collision shape"); `None` if it can't be read.
    pub collision_box: Option<([f32; 3], [f32; 3])>,
    /// His mouth (M4 4a-6, `talking.md` rule 18): the face texture
    /// `baseLip=` and the looks of `lip0`..`lip7` of his `lips=` list
    /// (`None` where missing); `None` without them.
    pub lips: Option<(String, Vec<Option<Look>>)>,
    /// What the potions change on him (M5 5g-5, `potions.md` rules 25,
    /// 30).
    pub potion_looks: PotionLooks,
    /// The weapons whose sets were not loaded, and what loading one while
    /// playing needs (M6 6c-2).
    pub late: Option<LateSets>,
}

/// M6 6c-2: what the viewer needs to load a weapon's movement set while
/// playing (a weapon given that no file of this world names): the game
/// folder, the world, Connor's palette and face texture, and for each such
/// weapon its item type (lower case, `invitem_…`) and list file.
pub struct LateSets {
    pub game: GameDir,
    pub world: String,
    pub palette: [Rgb; 256],
    pub lip_base: Option<String>,
    pub sets: Vec<(String, String)>,
    /// FP-3: all unique first-person `.anm` filenames from `Connor.kq`,
    /// lazy-loaded on demand when entering FP or switching weapons in FP.
    pub fp_sets: Vec<String>,
}

/// A movement list file (`conSword.anm`): from the world's archives, else
/// `GAME/Kq` (M5 5c fix; M6 6c-2).
pub fn read_set(game: &GameDir, world: &World, file: &str) -> Vec<kq8_data::kq_text::Section> {
    let bytes = match world.load(file) {
        Some(Ok((_, b))) => Some(b),
        _ => game.find(&format!("GAME/Kq/{file}")).and_then(|p| std::fs::read(p).ok()),
    };
    bytes.map(|b| kq8_data::kq_text::parse(&b)).unwrap_or_default()
}

/// The `I_` version of a texture this world has (`potions.md` rule 29):
/// for a set loaded while playing (M6 6c-2).
pub fn ghost_texture(world: &World, texture: &str, palette: &[Rgb; 256]) -> Option<Look> {
    load_ghost_texture(world, texture, palette)
}

/// Connor's skin and face lists and the pictures the potions need (M5
/// 5g-5): his `skinList` and `lipsList`, his body skin's texture (the
/// skin list's entry for no bits, `curSkin=0`), the Strength entry's
/// texture, and every face set of the face list (`<name>0`..`<name>7`).
#[derive(Default)]
pub struct PotionLooks {
    pub skins: kq8_data::characters::SkinList,
    pub faces: kq8_data::characters::SkinList,
    pub body_skin: Option<String>,
    pub iron: Option<(String, Look)>,
    /// H-1: the skin list's other pictures (the worn armour's, lower
    /// case), those this world has.
    pub armour: Vec<(String, Look)>,
    /// FP-3: `skinList_firstperson` (`ConnerFpSkinList`, `armcon*.bmp`).
    pub fp_skins: kq8_data::characters::SkinList,
    pub fp_body_skin: Option<String>,
    pub fp_iron: Option<(String, Look)>,
    pub fp_armour: Vec<(String, Look)>,
    pub face_sets: Vec<(String, Vec<Option<Look>>)>,
    /// M5 5g-6: his textures' `I_` versions in this world (his texture's
    /// name, lower case; the `I_` picture with entry 0 see-through).
    pub ghosts: Vec<(String, Look)>,
}

/// The parsed model an animation was cut from and its loop's first
/// sequence ("Animation memory" step 1): the frames' meshes live only on
/// the graphics card, and shadows build a shown frame's points from this.
#[derive(Clone)]
pub struct FrameShape {
    pub shape: std::sync::Arc<Shape>,
    pub first: usize,
}

/// Every frame of one animation loop, for drawing it in turn (M2 step 2b).
pub struct Animation {
    /// Where its frames came from (step 1).
    pub source: Option<FrameShape>,
    /// One look and shading per material index used by any frame.
    pub looks: Vec<(i32, Look, Shading)>,
    /// Its frames (drawn from `source` on the graphics card, Animation
    /// memory step 4; their triangles are no longer built here).
    pub frame_count: usize,
    /// Loop length in seconds.
    pub duration: f32,
    /// The frames' whole-body steps added up (model space).
    pub step_sum: [f32; 3],
    /// Each frame's own step (model space), frame 0 first.
    pub frame_steps: Vec<[f32; 3]>,
    /// The loop starts at the file's first frame (`objects.md` "Loops"
    /// rule 6a: its wrap adds the last frame's step).
    pub first_in_file: bool,
    /// How its frames are made of parts (the parts count, 2026-10-22).
    pub part_stats: kq8_data::shape::PartStats,
    /// Each frame's whole step, turn included (doors turn by these;
    /// doors.md rule 24).
    pub frame_transforms: Vec<kq8_data::shape::Transform>,
    /// Each frame's lights (object-lighting.md rule 26b, M1 7c-1), model
    /// space.
    pub frame_lights: Vec<Vec<kq8_data::shape::ModelLight>>,
    /// The ball stored in its `.kqs` file (radius, centre in its own
    /// space; `characters.md` rule 37 (2), Q135).
    pub ball: (f32, [f32; 3]),
    /// Each frame's named model parts and their own places
    /// (`ranged-weapons.md` rule 24; M5 5f-2).
    pub frame_parts: Vec<kq8_data::shape::FrameParts>,
}

/// One movement set's own versions of Connor's movements (M2; the
/// weapons' sets: M5 5c fix, 5d fix 9): each of [`CONNOR_MOVEMENTS`] the
/// list `set_list` (in `sections`) has, its animation read once (shared by
/// shape and sequence through `index_of`), named `<file>/<name>` for a
/// weapon's list (`file`), plain for his own. Used at start-up and, for a
/// weapon given while playing, by the viewer (M6 6c).
#[allow(clippy::too_many_arguments)]
pub fn connor_set(
    game: &GameDir,
    world: &World,
    palette: &[Rgb; 256],
    log: &mut Log,
    sections: &[kq8_data::kq_text::Section],
    set_list: &str,
    file: Option<&str>,
    movements: &mut Vec<ConnorMovement>,
    animations: &mut Vec<Animation>,
    index_of: &mut BTreeMap<String, usize>,
) -> Result<(), String> {
    use kq8_data::kq_text;
    let mut missing = Vec::new();
    for word in CONNOR_MOVEMENTS {
        let mut with_ask = sections.to_vec();
        with_ask.extend(kq_text::parse(format!("[ConnorAsks]\nanimLoops={set_list}\ncurrAnimName={word}\n").as_bytes()));
        let c = kq8_data::objects::current_loop(&with_ask, with_ask.last().unwrap())?.ok_or("no animation list")?;
        if c.fell_back {
            if file.is_none() {
                return Err(format!("Conner.anm has no movement called {word}"));
            }
            missing.push(word);
            continue;
        }
        let name = match file {
            Some(f) => kq8_core::connor::intern(&kq8_core::connor::special_movement_name(f, word)),
            None => word,
        };
        let key = format!("{}|{}", c.shape.to_ascii_lowercase(), c.sequence.to_ascii_lowercase());
        let animation = match index_of.get(&key) {
            Some(&i) => i,
            None => {
                log.quiet = true;
                let a = load_animation(game, world, &c.shape, &c.sequence, palette, log);
                log.quiet = false;
                animations.push(a?);
                index_of.insert(key, animations.len() - 1);
                animations.len() - 1
            }
        };
        let a = &animations[animation];
        let speed_now = if a.duration > 0.0 {
            (a.step_sum[0].powi(2) + a.step_sum[1].powi(2)).sqrt() / a.duration * c.speed
        } else {
            0.0
        };
        log.summary(format!(
            "connor: movement {name} = movement {} loop={} {} speed {} repeat {}: {} frames, {:.4} s, steps ({:.1}, {:.1}, {:.1}) -> {speed_now:.1} units/s",
            c.movement, c.shape, c.sequence, c.speed, c.repeat, a.frame_count, a.duration, a.step_sum[0], a.step_sum[1], a.step_sum[2]
        ));
        // Transitions: only those whose movements are loaded
        // (connor-movement.md "Starting and stopping").
        let known = |n: &str| CONNOR_MOVEMENTS.into_iter().find(|k| k.eq_ignore_ascii_case(n));
        let mut transitions = Vec::new();
        for t in &c.transitions {
            let line = format!("{} {} {} {}", t.from, t.to, t.to_phase, t.via);
            match (known(&t.to), known(&t.via)) {
                (Some(to), Some(via)) => {
                    log.summary(format!("connor: {name}: transition {line}"));
                    transitions.push(kq8_core::connor::Transition { from: t.from, to, to_phase: t.to_phase, via });
                }
                _ => log.summary(format!("connor: {name}: transition {line} skipped (movement not loaded)")),
            }
        }
        for p in &c.transition_problems {
            log.summary(format!("connor: {name}: {p}"));
        }
        if !c.cues.is_empty() {
            let cues: Vec<String> = c.cues.iter().map(|(ph, a)| format!("{ph} {a}")).collect();
            log.detail(format!("connor: {name}: cues {}", cues.join(", ")));
        }
        for p in &c.cue_problems {
            log.summary(format!("connor: {name}: {p}"));
        }
        if !c.repeat || !c.transitions.is_empty() {
            let steps: Vec<String> =
                a.frame_steps.iter().map(|p| format!("({:.2}, {:.2}, {:.2})", p[0], p[1], p[2])).collect();
            log.detail(format!("connor: {name}: can be cut short {}; frame steps {}", c.unknown != 0, steps.join(" ")));
        }
        movements.push(ConnorMovement {
            name,
            animation,
            speed: c.speed,
            start: c.start,
            repeat: c.repeat,
            cut_short: c.unknown != 0,
            transitions,
            cues: c.cues.clone(),
        });
    }
    if let Some(f) = file {
        log.summary(format!("connor: weapon set {f}: its own versions of his movements loaded; not in it (his own play): {missing:?}"));
    }
    Ok(())
}

/// FP-3: loads a Connor `.anm` set including all `CONNOR_MOVEMENTS` (via
/// [`connor_set`]), plus `Movement0` and combat/weapon/special extras
/// (`attack`, `attack2`, `attackb`, `away`, `away2`, `out`, `draw`,
/// `undraw`, `wait`, `catch`, `throw`) so first-person combat, weapon swaps,
/// and the fallback to movement index 0 (`first-person.md` 5.4) work.
/// Returns the name of `Movement0` in `set_list`, if any.
#[allow(clippy::too_many_arguments)]
pub fn connor_anm_set(
    game: &GameDir,
    world: &World,
    palette: &[Rgb; 256],
    log: &mut Log,
    sections: &[kq8_data::kq_text::Section],
    set_list: &str,
    file: &str,
    movements: &mut Vec<ConnorMovement>,
    animations: &mut Vec<Animation>,
    index_of: &mut BTreeMap<String, usize>,
) -> Result<Option<String>, String> {
    use kq8_data::kq_text;
    connor_set(game, world, palette, log, sections, set_list, Some(file), movements, animations, index_of)?;
    let first_movement = sections
        .iter()
        .find(|s| s.name.eq_ignore_ascii_case(set_list))
        .and_then(|s| s.get("Movement0"))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let mut extras: Vec<String> = ["attack", "attack2", "attackb", "away", "away2", "out", "draw", "undraw", "wait", "catch", "throw"]
        .into_iter()
        .map(str::to_string)
        .collect();
    if let Some(m0) = &first_movement {
        if !extras.iter().any(|e| e.eq_ignore_ascii_case(m0)) {
            extras.insert(0, m0.clone());
        }
    }
    let mut loaded_extras = Vec::new();
    for word in extras {
        let wanted = kq8_core::connor::special_movement_name(file, &word);
        if movements.iter().any(|m| m.name.eq_ignore_ascii_case(&wanted)) {
            continue;
        }
        let mut with_ask = sections.to_vec();
        with_ask.extend(kq_text::parse(format!("[ConnorAsks]\nanimLoops={set_list}\ncurrAnimName={word}\n").as_bytes()));
        let c = match kq8_data::objects::current_loop(&with_ask, with_ask.last().unwrap()) {
            Ok(Some(c)) if !c.fell_back => c,
            _ => continue,
        };
        let spelled = with_ask
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(set_list))
            .and_then(|s| s.get(&format!("Movement{}", c.movement)))
            .unwrap_or(&word)
            .to_string();
        let name = kq8_core::connor::intern(&kq8_core::connor::special_movement_name(file, &spelled));
        if movements.iter().any(|m| m.name.eq_ignore_ascii_case(name)) {
            continue;
        }
        let key = format!("{}|{}", c.shape.to_ascii_lowercase(), c.sequence.to_ascii_lowercase());
        let animation = match index_of.get(&key) {
            Some(&i) => i,
            None => {
                log.quiet = true;
                let a = load_animation(game, world, &c.shape, &c.sequence, palette, log);
                log.quiet = false;
                match a {
                    Ok(a) => {
                        animations.push(a);
                        index_of.insert(key, animations.len() - 1);
                        animations.len() - 1
                    }
                    Err(e) => {
                        log.summary(format!("connor: fp set {file}: extra {name} ({} {}): {e}", c.shape, c.sequence));
                        continue;
                    }
                }
            }
        };
        let a = &animations[animation];
        log.detail(format!(
            "connor: fp set {file}: extra {name}: movement {} loop={} {} speed {} repeat {}: {} frames, {:.4} s",
            c.movement, c.shape, c.sequence, c.speed, c.repeat, a.frame_count, a.duration
        ));
        loaded_extras.push(name);
        movements.push(ConnorMovement {
            name,
            animation,
            speed: c.speed,
            start: c.start,
            repeat: c.repeat,
            cut_short: c.unknown != 0,
            transitions: Vec::new(),
            cues: c.cues.clone(),
        });
    }
    if !loaded_extras.is_empty() {
        log.summary(format!("connor: fp set {file}: loaded {} extra movement(s): {loaded_extras:?}; Movement0={first_movement:?}", loaded_extras.len()));
    }
    Ok(first_movement)
}

/// Loads all frames of loop `loop_name` of `model`. Frame transforms are
/// whole-body steps, not drawn (models-and-textures.md Q1 b); they are
/// added up into `step_sum` (connor-movement.md "Forward speed comes from
/// the animation").
pub fn load_animation(
    game: &GameDir,
    world: &World,
    model: &str,
    loop_name: &str,
    palette: &[Rgb; 256],
    log: &mut Log,
) -> Result<Animation, String> {
    load_animation_skinned(game, world, model, loop_name, palette, None, log)
}

/// [`load_animation`] with a character's skin swap (`characters.md` rule
/// 4): wherever the model uses texture `skin.0`, `skin.1` is drawn instead
/// (names compared ignoring capitals, as for the mouth textures, rule 25).
pub fn load_animation_skinned(
    game: &GameDir,
    world: &World,
    model: &str,
    loop_name: &str,
    palette: &[Rgb; 256],
    skin: Option<&(String, String)>,
    log: &mut Log,
) -> Result<Animation, String> {
    let _t = crate::timeline::Timer::new(crate::timeline::Counter::Animation);
    crate::timeline::seen(crate::timeline::Counter::Parse, model);
    let (label, shape, _) = model_shape(game, world, model)?;
    let named = shape
        .loops
        .iter()
        .find(|l| usize::try_from(l.name).ok().and_then(|n| shape.names.get(n)).is_some_and(|n| n.eq_ignore_ascii_case(loop_name)));
    // A name not in the model: the first loop plays (objects.md Q13 b).
    let l = match named {
        Some(l) => l,
        None => {
            let first = shape.loops.first().ok_or(format!("{label}: no loops"))?;
            let name = usize::try_from(first.name).ok().and_then(|n| shape.names.get(n)).map_or("?", |n| n.as_str());
            log.summary(format!("{label}: no loop called '{loop_name}'; using the first loop '{name}' (objects.md Q13 b)"));
            first
        }
    };
    let (first, count) = (l.first_sequence.max(0) as usize, l.sequence_count.max(0) as usize);
    let mut step_sum = [0.0f32; 3];
    let mut frame_steps = Vec::with_capacity(count);
    let mut frame_transforms = Vec::with_capacity(count);
    let mut frame_lights = Vec::with_capacity(count);
    let mut frame_parts = Vec::with_capacity(count);
    let mut turning = 0;
    for seq in first..first + count {
        let s = shape.sequences.get(seq).ok_or(format!("{label}: loop '{loop_name}' runs past the sequences"))?;
        if s.transform.rotates() {
            turning += 1;
        }
        for (sum, v) in step_sum.iter_mut().zip(s.transform.p) {
            *sum += v;
        }
        frame_steps.push(s.transform.p);
        frame_transforms.push(s.transform);
        frame_lights.push(shape.sequence_lights(seq));
        frame_parts.push(shape.part_transforms(seq));
    }
    let frame_count = count;
    let list = shape.materials.as_ref().map(|m| m.materials.as_slice()).unwrap_or(&[]);
    // The materials any frame's faces use (step 4g: from the meshes, not
    // from built triangles).
    let used: std::collections::BTreeSet<i32> = (first..first + count)
        .filter_map(|seq| shape.sequences.get(seq))
        .filter_map(|s| usize::try_from(s.mesh_subsequence).ok().and_then(|i| shape.subsequences.get(i)))
        .flat_map(|sub| shape.nodes.iter().skip(sub.first_node.max(0) as usize).take(sub.node_count.max(0) as usize))
        .filter_map(|node| usize::try_from(node.mesh).ok().and_then(|m| shape.meshes.get(m)))
        .flat_map(|mesh| mesh.faces.iter().map(|f| f.material))
        .collect();
    let looks = used
        .into_iter()
        .map(|index| {
            let material = usize::try_from(index).ok().and_then(|i| list.get(i));
            let look = match material {
                None => Look::Missing(format!("material index {index} not in list of {}", list.len())),
                Some(m) => match m.kind() {
                    MaterialKind::Texture => match skin.filter(|(from, _)| from.eq_ignore_ascii_case(&m.texture)) {
                        Some((from, to)) => {
                            log.summary(format!("{model}: skin swap: texture {from} drawn as {to} (characters.md rule 4)"));
                            load_texture(world, game, to, palette, log)
                        }
                        None => load_texture(world, game, &m.texture, palette, log),
                    },
                    MaterialKind::Rgb => Look::Color(m.rgb),
                    k => Look::Missing(format!("material kind {k:?}")),
                },
            };
            (index, look, material_shading(material))
        })
        .collect();
    let lit = frame_lights.iter().filter(|l| !l.is_empty()).count();
    log.detail(format!(
        "animation {label} loop '{loop_name}': {count} frames, {:.4} s, steps add up to ({:.1}, {:.1}, {:.1}){}{}",
        l.duration,
        step_sum[0],
        step_sum[1],
        step_sum[2],
        if turning > 0 { format!("; {turning} frame steps also turn (not applied)") } else { String::new() },
        if lit > 0 { format!("; carries lights in {lit} frame(s) (rule 26b)") } else { String::new() }
    ));
    let part_stats = kq8_data::shape::part_stats(&shape, first, count);
    let (duration, ball) = (l.duration, (shape.radius, shape.center));
    let source = Some(FrameShape { shape: shape.clone(), first });
    Ok(Animation { source, looks, frame_count, duration, step_sum, frame_steps, first_in_file: first == 0, frame_transforms, frame_lights, ball, frame_parts, part_stats })
}

/// The world's haze (object-lighting.md rules 18, 19): `hazeDistance` and
/// `visibleDistance` from `TERRAIN.KQ` (no terrain or missing: 20,000 and
/// 25,500, the note's defaults) and `resetHazeColor` from `world.cs`
/// (missing: black, STAND-IN), snapped to the nearest colour of the
/// palette `world.cs` loads (`KQWorld::loadingPalette`, else
/// `<world>.ppl`; rule 23); the background is that palette's entry
/// `newSky n` (rule 31; missing: black, STAND-IN).
pub fn load_haze(game: &GameDir, world: &World, settings: Option<&kq8_data::TerrainSettings>, log: &mut Log) -> kq8_data::haze::Haze {
    use kq8_data::haze::{new_sky, palette_haze_colour, reset_haze_color, Haze, NO_TERRAIN_HAZE_DISTANCE, NO_TERRAIN_VISIBLE_DISTANCE};
    let start = settings.and_then(|s| s.haze_distance).unwrap_or(NO_TERRAIN_HAZE_DISTANCE);
    let visible = settings.and_then(|s| s.visible_distance).unwrap_or(NO_TERRAIN_VISIBLE_DISTANCE);
    let script = match world.load("world.cs") {
        Some(Ok((label, bytes))) => {
            log.detail(format!("haze colour and background from {label}"));
            Some(bytes)
        }
        _ => {
            log.summary(format!("haze: no world.cs in {}; haze colour and background black", world.name));
            None
        }
    };
    let palette_name = world_palette_name(world, "loadingPalette").unwrap_or_else(|| format!("{}.ppl", world.name));
    let palette = match load_palette(world, Some(&palette_name), game, log) {
        Ok(p) => Some(p),
        Err(e) => {
            log.summary(format!("haze: palette {palette_name}: {e}; haze colour and background black"));
            None
        }
    };
    let screen = |c: [u8; 3]| c.map(|v| v as f32 / 255.0);
    let mut colour = [0.0; 3];
    match (script.as_deref().and_then(reset_haze_color), &palette) {
        (Some(want), Some(p)) => {
            let i = palette_haze_colour(p, want);
            colour = screen(p[i]);
            log.summary(format!(
                "haze colour: resetHazeColor {} {} {} -> {palette_name} entry {i} = ({}, {}, {}) (nearest of entries 10-244)",
                want[0], want[1], want[2], p[i][0], p[i][1], p[i][2]
            ));
        }
        (None, _) => log.summary("haze colour: no resetHazeColor line; black"),
        _ => {}
    }
    let mut background = [0.0; 3];
    match (script.as_deref().and_then(new_sky), &palette) {
        (Some(n), Some(p)) => {
            background = screen(p[n]);
            log.summary(format!("background: newSky {n} -> {palette_name} entry {n} = ({}, {}, {})", p[n][0], p[n][1], p[n][2]));
        }
        (None, _) => log.summary("background: no newSky line; black"),
        _ => {}
    }
    let mut haze = Haze::new(start, visible, colour);
    haze.background = background;
    log.summary(format!(
        "haze: hazeDistance {start:.0}, visibleDistance {visible:.0} -> haze full at {:.0}{}",
        haze.end,
        if settings.is_none() { " (no terrain: the note's defaults)" } else { "" }
    ));
    haze
}

/// The lights for models on hardware (object-lighting.md rule 1): the
/// files the world's `swtohwlt.cs` loads with `loadKQ`, from
/// `data/<World>/KQ/<path>` or, failing that, the world's archives. No
/// script or no file: logged, and that part stays dark (no light).
pub fn load_object_lights(game: &GameDir, world: &World, log: &mut Log) -> kq8_data::lights::Lights {
    use kq8_data::{kq_text, lights};
    let mut out = lights::Lights::default();
    let script = match world.load("swtohwlt.cs") {
        Some(Ok((label, bytes))) => {
            let files = lights::load_kq_lines(&bytes);
            log.summary(format!("object light: {label} loads {files:?}"));
            files
        }
        Some(Err(e)) => {
            log.summary(format!("object light: swtohwlt.cs: {e}; no lights"));
            return out;
        }
        None => {
            log.summary(format!("object light: no swtohwlt.cs in {}; no lights", world.name));
            return out;
        }
    };
    for path in script {
        let rel = format!("data/{}/KQ/{path}", world.name);
        let found = match game.find(&rel).filter(|p| p.is_file()) {
            Some(p) => std::fs::read(&p).map(|b| (rel, b)).map_err(|e| e.to_string()),
            None => {
                let base = path.rsplit(['/', '\\']).next().unwrap_or(&path);
                world.load(base).unwrap_or_else(|| Err(format!("{path} not found")))
            }
        };
        match found {
            Ok((label, bytes)) => {
                out.add_sections(&path, &kq_text::parse(&bytes));
                log.detail(format!("  object light file {path}: {label}"));
            }
            Err(e) => log.summary(format!("  object light file {path}: {e}")),
        }
    }
    for p in &out.problems {
        log.summary(format!("  object light problem: {p}"));
    }
    out
}

/// A model name is looked up in the world's archives, then in
/// `GAME/Common`; a path to a loose file also works.
/// A model file found (`find_model`) and parsed, once per world read.
fn model_shape(game: &GameDir, world: &World, model: &str) -> Result<(String, std::sync::Arc<Shape>, usize), String> {
    let key = model.to_ascii_lowercase();
    if let Some(found) = world.shapes.lock().unwrap().get(&key) {
        return Ok(found.clone());
    }
    let (label, bytes) = find_model(game, world, model)?;
    let parsing = Instant::now();
    let shape = std::sync::Arc::new(Shape::parse(&bytes).map_err(|e| format!("{label}: {e}"))?);
    crate::timeline::add(crate::timeline::Counter::Parse, parsing);
    let found = (label, shape, bytes.len());
    world.shapes.lock().unwrap().insert(key, found.clone());
    Ok(found)
}

fn find_model(game: &GameDir, world: &World, model: &str) -> Result<(String, Vec<u8>), String> {
    if let Some(found) = world.load(model) {
        return found;
    }
    for rel in [format!("GAME/Common/{model}"), model.to_string()] {
        if let Some(path) = game.find(&rel).filter(|p| p.is_file()) {
            let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            return Ok((rel, bytes));
        }
    }
    if Path::new(model).is_file() {
        let bytes = std::fs::read(model).map_err(|e| format!("{model}: {e}"))?;
        return Ok((model.to_string(), bytes));
    }
    Err(format!("model '{model}' not found in world {} or GAME/Common", world.name))
}

/// Default: `<world>.ppl` from the world's archives (measured best for
/// Daventry; see docs/behaviour/QUESTIONS.md Q3).
fn load_palette(world: &World, spec: Option<&str>, game: &GameDir, log: &mut Log) -> Result<[Rgb; 256], String> {
    let key = spec.map(str::to_ascii_lowercase);
    if let Some(p) = world.palettes.lock().unwrap().get(&key) {
        return Ok(*p);
    }
    let palette = read_palette(world, spec, game, log)?;
    world.palettes.lock().unwrap().insert(key, palette);
    Ok(palette)
}

/// `load_palette` without the cache.
fn read_palette(world: &World, spec: Option<&str>, game: &GameDir, log: &mut Log) -> Result<[Rgb; 256], String> {
    let (label, bytes) = match spec {
        Some(s) => match world.load(s) {
            Some(r) => r?,
            None => {
                let path = game.find(s).ok_or(format!("palette '{s}' not found"))?;
                (s.to_string(), std::fs::read(&path).map_err(|e| e.to_string())?)
            }
        },
        None => {
            let name = format!("{}.ppl", world.name);
            world.load(&name).ok_or(format!("default palette {name} not found; pass --palette"))??
        }
    };
    let pal = Palette::parse(&bytes).map_err(|e| format!("{label}: {e}"))?;
    log.summary(format!("palette: {label} ({:?}, {} entries)", pal.format, pal.entry_count));
    // As stored, entry 0 black (models-and-textures.md Q3, Q22).
    Ok(pal.shown_colors())
}

/// Textures are looked up in the current world first, then in every other
/// world (models in GAME/Common have no textures next to them; Q4).
fn load_texture(world: &World, game: &GameDir, name: &str, palette: &[Rgb; 256], log: &mut Log) -> Look {
    let _t = crate::timeline::Timer::new(crate::timeline::Counter::Texture);
    crate::timeline::seen(crate::timeline::Counter::Texture, name);
    // Read each texture once per palette.
    let key = (name.to_ascii_lowercase(), palette_key(palette));
    if let Some(look) = world.textures.lock().unwrap().get(&key) {
        return look.clone();
    }
    let look = read_texture(world, game, name, palette, log);
    world.textures.lock().unwrap().insert(key, look.clone());
    look
}

/// A number that tells palettes apart (for the texture cache).
fn palette_key(palette: &[Rgb; 256]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    palette.hash(&mut h);
    h.finish()
}

/// `load_texture` without the cache.
fn read_texture(world: &World, game: &GameDir, name: &str, palette: &[Rgb; 256], log: &mut Log) -> Look {
    let mut found = world.load(name);
    if found.is_none() {
        for other in WORLDS.iter().filter(|w| **w != world.name) {
            let opening = Instant::now();
            let opened = World::open(game, other);
            crate::timeline::add(crate::timeline::Counter::OtherWorlds, opening);
            if let Ok(w) = opened {
                found = w.load(name);
                if found.is_some() {
                    log.summary(format!("  texture {name}: not in {}, using {other}'s copy", world.name));
                    break;
                }
            }
        }
    }
    let (label, bytes) = match found {
        None => return Look::Missing(format!("texture '{name}' not found")),
        Some(Err(e)) => return Look::Missing(format!("texture '{name}': {e}")),
        Some(Ok(x)) => x,
    };
    let bmp = match Bitmap::parse(&bytes) {
        Ok(b) => b,
        Err(e) => return Look::Missing(format!("{label}: {e}")),
    };
    let rgba = to_rgba(&bmp, palette);
    let histogram = bmp.index_histogram();
    // Pixels using the 20 entries a 256-colour screen would swap (0-9,
    // 246-255; Q3), and entry 0 alone (drawn black, Q22).
    let edge = histogram.map(|h| h[..10].iter().chain(&h[246..]).sum::<u32>());
    let index0 = histogram.map_or(0, |h| h[0]);
    // For images with their own colour table: how many of the colours the
    // image actually uses differ from the world palette (0 = no difference),
    // both as drawn (entry 0 black, Q22).
    let own_vs_world = match (&bmp.embedded_palette, histogram) {
        (Some(own), Some(h)) => {
            let used = (0..256).filter(|&i| h[i] > 0);
            let drawn = |i: usize| if i == 0 { Some([0, 0, 0]) } else { own.get(i).copied() };
            let differ = used.filter(|&i| drawn(i) != Some(palette[i])).count();
            format!(" own_palette=yes used_colours_differing_from_world_palette={differ}")
        }
        _ => " own_palette=no".into(),
    };
    log.summary(format!(
        "  texture {label}: {:?} {}x{} {}-bit mipmaps={} flags=0x{:X} pixels_using_entries_0-9_246-255={} pixels_using_entry_0={index0}{own_vs_world}",
        bmp.format,
        bmp.width,
        bmp.height,
        bmp.bit_count,
        bmp.mip_count,
        bmp.flags,
        edge.map_or("-".into(), |n| n.to_string())
    ));
    Look::Texture { name: label, width: bmp.width, height: bmp.height, rgba }
}

/// `potions.md` rule 29 (M5 5g-6): an `I_` texture from this world only,
/// its entry-0 pixels see-through (alpha 0: the holes of its mesh).
fn load_ghost_texture(world: &World, name: &str, palette: &[Rgb; 256]) -> Option<Look> {
    let (label, bytes) = world.load(name)?.ok()?;
    let bmp = Bitmap::parse(&bytes).ok()?;
    let mut rgba = to_rgba(&bmp, palette);
    if bmp.bit_count == 8 {
        for (px, &i) in rgba.chunks_mut(4).zip(&bmp.pixels) {
            if i == 0 {
                px[3] = 0;
            }
        }
    }
    Some(Look::Texture { name: label, width: bmp.width, height: bmp.height, rgba })
}

/// Level 0 as RGBA, top row first. 8-bit images use the given palette,
/// also when they carry their own (Q42).
fn to_rgba(bmp: &Bitmap, palette: &[Rgb; 256]) -> Vec<u8> {
    match bmp.bit_count {
        // models-and-textures.md "System colours" (Q42, traced): a
        // texture's own colour table is thrown away; every 8-bit texture is
        // drawn through the world palette in use.
        8 => bmp.pixels.iter().flat_map(|&i| {
            let c = palette[i as usize];
            [c[0], c[1], c[2], 255]
        }).collect(),
        _ => bmp.pixels.as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
    }
}

/// The ground of a world, ready to draw: triangles grouped by texture.
pub struct Ground {
    pub terrain: kq8_data::Terrain,
    pub groups: Vec<GroundGroup>,
    /// The material image (`terrm.dib`): one material per square.
    pub materials: kq8_data::terrain::Grid,
    /// Orientation code per material (direction table).
    pub orientation: Vec<u32>,
    /// Texture name per material, if it is a texture.
    pub textures: Vec<Option<String>>,
    /// `KQWorld::terrainPalette`.
    pub palette: [Rgb; 256],
    /// Squares a ground animator draws instead (M3 step 3b-3).
    pub animated: std::collections::BTreeSet<(usize, usize)>,
    /// The light or shadow map drawn on the ground (M1 step 4c,
    /// terrain-lighting.md); full brightness if none.
    pub light: kq8_data::lightmap::LightMap,
    /// `useDynamicLighting` from `Options.cs` (terrain-lighting.md rule 2;
    /// the game's start value 0 if missing): point lights paint the ground
    /// (object-lighting.md rule 26, M1 7e).
    pub dynamic: bool,
    /// The other map of the pair (light map when `dynamic`, else the
    /// shadow map), for F9 (M1 7j); full brightness if none.
    pub other_light: kq8_data::lightmap::LightMap,
}

/// The ground animators of a world (M3 step 3b-3, emitters.md "Ground
/// animators"), ready to run and draw.
pub struct GroundAnimAssets {
    pub animators: Vec<kq8_core::ground_anim::GroundAnimator>,
    /// The material image as loaded; the animators change their copy.
    pub materials: kq8_data::terrain::Grid,
    /// Triangles of each animated square for each material it can show.
    pub triangles: BTreeMap<((usize, usize), u8), Vec<kq8_data::terrain::GroundTriangle>>,
    /// The look of each of those materials (`None`: not a texture, the
    /// square is not drawn while it shows it).
    pub looks: BTreeMap<u8, Option<Look>>,
    /// Animated squares where the floor grid differs from the surface
    /// (see-through in the U key's "both" view).
    pub floor_differs: std::collections::BTreeSet<(usize, usize)>,
}

pub struct GroundGroup {
    pub label: String,
    pub triangles: Vec<kq8_data::terrain::GroundTriangle>,
    pub look: Look,
}

/// Reads `data/<World>/KQ/Terrain/TERRAIN.KQ` and everything it names
/// (rules: docs/behaviour/terrain.md).
pub fn load_ground(game: &GameDir, world: &World, log: &mut Log) -> Result<Ground, String> {
    use kq8_data::terrain::{parse_directions, Grid};
    use kq8_data::{kq_text, MaterialList, Terrain, TerrainSettings};

    let rel = format!("data/{}/KQ/Terrain/TERRAIN.KQ", world.name);
    let path = game.find(&rel).ok_or(format!("{rel} not found"))?;
    let text = std::fs::read(&path).map_err(|e| format!("{rel}: {e}"))?;
    let sections = kq_text::parse(&text);
    let section = sections
        .iter()
        .find(|s| s.get("classType").is_some_and(|c| c.eq_ignore_ascii_case("KQTerrain")))
        .ok_or(format!("{rel}: no section with classType=KQTerrain"))?;
    let settings = TerrainSettings::from_section(section)?;
    log.summary(format!(
        "terrain: {rel} groundScale={} (square {} units) heightBMPScale={}",
        settings.ground_scale,
        settings.square_size(),
        settings.height_scale
    ));

    // Images, list and direction table: next to TERRAIN.KQ first, then the
    // world's archives (where the images and the list are found).
    let fetch = |name: &str| -> Result<(String, Vec<u8>), String> {
        let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
        let loose = format!("data/{}/KQ/Terrain/{base}", world.name);
        if let Some(p) = game.find(&loose).filter(|p| p.is_file()) {
            return std::fs::read(&p).map(|b| (loose, b)).map_err(|e| e.to_string());
        }
        world.load(base).ok_or(format!("'{name}' not found for {}", world.name))?
    };
    let grid = |name: &str| -> Result<Grid, String> {
        let (at, bytes) = fetch(name)?;
        let b = Bitmap::parse(&bytes).map_err(|e| format!("{at}: {e}"))?;
        Grid::from_bitmap(&b).map_err(|e| format!("{at}: {e}"))
    };
    let mut terrain = Terrain::new(settings.clone(), grid(&settings.height_image)?)?;
    // The floor grid, the ground under water (water.md "Two ground grids").
    match &settings.floor_image {
        Some(name) => match grid(name).and_then(|floor| terrain.clone().with_floor(floor)) {
            Ok(t) => {
                terrain = t;
                let floor = terrain.floor.as_ref().unwrap();
                let pairs = terrain.heights.values().iter().zip(floor.values());
                let (mut higher, mut lower) = (0, 0);
                for (s, f) in pairs {
                    higher += usize::from(f > s);
                    lower += usize::from(f < s);
                }
                log.summary(format!(
                    "  floor grid: {name}; corners where the floor is lower than the surface {lower}, higher {higher}"
                ));
            }
            Err(e) => log.summary(format!("  floor grid: {name} NOT loaded ({e}); floor = surface")),
        },
        None => log.summary("  floor grid: none (no floorBMPName); floor = surface"),
    }
    let materials = grid(&settings.material_image)?;
    // Ground flags per material (water.md "Ground flags from envInfo.kq").
    let env_name = settings
        .all
        .iter()
        .find(|(k, v)| k.eq_ignore_ascii_case("envinfoName") && !v.is_empty())
        .map_or("envInfo.kq".to_string(), |(_, v)| v.clone());
    match fetch(&env_name) {
        Ok((at, bytes)) => {
            let flags = kq8_data::envinfo::parse(&bytes);
            match terrain.clone().with_ground_flags(&materials, &flags) {
                Ok(t) => {
                    terrain = t;
                    let count = |mask: u32| terrain.square_flags.iter().filter(|f| *f & mask != 0).count();
                    use kq8_data::envinfo::{FAST_POISON, LIQUID, POISON, SWAMP, WATER};
                    // Liquid squares with the surface above the floor somewhere.
                    let (nx, _) = terrain.squares();
                    let size = settings.square_size();
                    let deep = terrain
                        .square_flags
                        .iter()
                        .enumerate()
                        .filter(|(_, f)| *f & LIQUID != 0)
                        .filter(|(k, _)| {
                            let (x, y) = (((k % nx) as f32 + 0.5) * size, ((k / nx) as f32 + 0.5) * size);
                            let (s, f) = (terrain.height_at(x, y), terrain.floor_at(x, y));
                            s.zip(f).is_some_and(|(s, f)| s.height > f.height)
                        })
                        .count();
                    log.summary(format!(
                        "  ground flags: {at}: {} materials; liquid squares {} (water {}, poison {}, fastpoison/lava {}, swamp {}), {deep} with the surface above the floor at their centre",
                        flags.len(),
                        count(LIQUID),
                        count(WATER),
                        count(POISON),
                        count(FAST_POISON),
                        count(SWAMP)
                    ));
                }
                Err(e) => log.summary(format!("  ground flags: {at}: NOT used ({e}); no water anywhere")),
            }
        }
        Err(e) => log.summary(format!("  ground flags: {env_name} NOT found ({e}); no water anywhere")),
    }
    let (list_at, list_bytes) = fetch(&settings.material_list)?;
    let list = MaterialList::parse(&list_bytes).map_err(|e| format!("{list_at}: {e}"))?;
    let mut orientation = vec![0u32; list.materials.len()];
    match &settings.material_direction {
        Some(name) => {
            let (at, bytes) = fetch(name)?;
            let records = parse_directions(&bytes).map_err(|e| format!("{at}: {e}"))?;
            for r in &records {
                if let Some(slot) = orientation.get_mut(r.index as usize) {
                    *slot = r.direction;
                }
            }
            log.summary(format!("  direction table {at}: {} records", records.len()));
        }
        None => log.summary("  no direction table: every texture drawn as stored (code 0)"),
    }

    let palette_name = world_palette_name(world, "terrainPalette").unwrap_or_else(|| {
        let fallback = format!("{}.ppl", world.name);
        log.summary(format!("  world.cs names no KQWorld::terrainPalette; using {fallback}"));
        fallback
    });
    let palette = load_palette(world, Some(&palette_name), game, log)?;

    let triangles = terrain.ground_triangles(&materials, &orientation)?;
    let textures = list
        .materials
        .iter()
        .map(|m| (m.kind() == MaterialKind::Texture && !m.texture.is_empty()).then(|| m.texture.clone()))
        .collect();
    let mut by_texture: BTreeMap<String, (String, Vec<kq8_data::terrain::GroundTriangle>)> = BTreeMap::new();
    let mut skipped: BTreeMap<String, usize> = BTreeMap::new();
    for t in triangles {
        let m = list.materials.get(t.material as usize);
        match m {
            Some(m) if m.kind() == MaterialKind::Texture && !m.texture.is_empty() => {
                by_texture
                    .entry(m.texture.to_ascii_lowercase())
                    .or_insert_with(|| (m.texture.clone(), Vec::new()))
                    .1
                    .push(t);
            }
            other => {
                let why = other.map_or("material not in list".into(), |m| format!("kind {:?} flags 0x{:X}", m.kind(), m.flags));
                *skipped.entry(why).or_default() += 1;
            }
        }
    }
    let drawn: usize = by_texture.values().map(|(_, v)| v.len()).sum();
    log.summary(format!(
        "  ground: {} triangles drawn ({} squares) using {} textures; skipped triangles: {:?}",
        drawn,
        drawn / 2,
        by_texture.len(),
        skipped
    ));
    let mut groups = Vec::new();
    for (_, (name, tris)) in by_texture {
        let look = load_texture(world, game, &name, &palette, log);
        if let Look::Missing(why) = &look {
            log.summary(format!("  MISSING {why} ({} triangles drawn magenta)", tris.len()));
        }
        groups.push(GroundGroup { label: name, triangles: tris, look });
    }
    let dynamic = use_dynamic_lighting(game);
    let why = match options_dynamic_lighting(game) {
        Some(on) if DYNAMIC_OVERRIDE.get().is_some() => format!("--dynamic {}", if on { "on" } else { "off" }),
        Some(on) => format!("Options.cs useDynamicLighting {}", u8::from(on)),
        None => "no useDynamicLighting in Options.cs, the game's start value 0".into(),
    };
    let light = load_light_map(world, &settings, &fetch, dynamic, &why, log);
    // The other one, for F9 (M1 7j).
    let other_light = load_light_map(world, &settings, &fetch, !dynamic, "kept for F9", log);
    Ok(Ground { terrain, groups, materials, orientation, textures, palette, animated: Default::default(), light, dynamic, other_light })
}

/// The viewer's `--dynamic on|off` (M1 7d), which stands in for
/// `Options.cs` (the game's files are never written).
static DYNAMIC_OVERRIDE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

/// Sets `--dynamic`; call before loading.
pub fn override_dynamic_lighting(on: bool) {
    let _ = DYNAMIC_OVERRIDE.set(on);
}

/// `useDynamicLighting` as `Options.cs` sets it, if it does (or as
/// `--dynamic` says).
fn options_dynamic_lighting(game: &GameDir) -> Option<bool> {
    if let Some(on) = DYNAMIC_OVERRIDE.get() {
        return Some(*on);
    }
    crate::menu_view::read_user_or_game(game, "Options.cs").and_then(|b| kq8_data::lightmap::use_dynamic_lighting(&b))
}

/// `useDynamicLighting` in effect: `Options.cs`, else the game's start
/// value 0 (terrain-lighting.md rule 2).
pub fn use_dynamic_lighting(game: &GameDir) -> bool {
    options_dynamic_lighting(game).unwrap_or(false)
}

/// A file found by name: (where, bytes).
type Fetched = Result<(String, Vec<u8>), String>;

/// A ground light map (terrain-lighting.md rules 1-6): the hardware pair
/// (we draw like the Glide/Direct3D renderers), the shadow map for
/// `dynamic` (`useDynamicLighting 1`), else the light map; `why` says why
/// (for the log). No name, or a file that can't be used: full brightness
/// (rule 4).
fn load_light_map(
    world: &World,
    settings: &kq8_data::TerrainSettings,
    fetch: &dyn Fn(&str) -> Fetched,
    dynamic: bool,
    why: &str,
    log: &mut Log,
) -> kq8_data::lightmap::LightMap {
    use kq8_data::lightmap::{self, Kind, LightMap};
    let kind = Kind::for_dynamic_lighting(dynamic);
    let full = LightMap::full(settings);
    let Some(name) = lightmap::file_name(settings, true, kind) else {
        log.summary(format!(
            "  ground light: {kind:?} map ({why}); {} has no file name: full brightness (side {}, spacing {})",
            world.name, full.side, full.spacing
        ));
        return full;
    };
    let map = fetch(name).and_then(|(at, bytes)| match LightMap::parse(&bytes, settings) {
        Ok(m) => Ok((at, m)),
        Err(e) => Err(format!("{at}: {e}")),
    });
    match map {
        Ok((at, map)) => {
            let red = map.histograms()[1];
            let hist: Vec<String> = red.iter().enumerate().filter(|(_, n)| **n > 0).map(|(v, n)| format!("{v} x{n}")).collect();
            log.summary(format!(
                "  ground light: {kind:?} map {name} ({why}): {at}, count {} = {} x {}, spacing {} units; red {}",
                map.values().len(),
                map.side,
                map.side,
                map.spacing,
                hist.join(", ")
            ));
            map
        }
        Err(e) => {
            log.summary(format!("  ground light: {kind:?} map {name} NOT used ({e}); full brightness"));
            full
        }
    }
}

/// Chooses each ground animator's squares (in load order, from the
/// materials as loaded), starts them at game time 0, and loads what drawing
/// their squares needs (M3 step 3b-3). Marks the squares in
/// `ground.animated`, so the normal ground mesh leaves their surface out.
pub fn prepare_ground_animation(
    game: &GameDir,
    world: &World,
    ground: &mut Ground,
    animators: Vec<(String, kq8_data::effects::AnimatorSettings)>,
    log: &mut Log,
) -> GroundAnimAssets {
    use kq8_core::ground_anim::{choose_squares, GroundAnimator};
    let mut running = Vec::new();
    for (name, settings) in animators {
        let (squares, mut notes) = choose_squares(&settings, &ground.materials);
        let (a, more) = GroundAnimator::new(&name, &settings, squares, 0.0);
        notes.extend(more);
        notes.extend(settings.problems.iter().cloned());
        // Which materials its squares had, for the log.
        let mut had: BTreeMap<u8, usize> = BTreeMap::new();
        for &(i, j) in &a.squares {
            *had.entry(ground.materials.get(i, j).unwrap()).or_default() += 1;
        }
        let how = match &settings.grid_blocks {
            Some(b) => format!("{} listed squares", b.len()),
            None => format!("materials {:?} minus {} excluded squares", settings.orig_textures, settings.exclude.len()),
        };
        log.summary(format!(
            "ground animator [{name}]: {} squares ({how}; their materials {had:?}); cycle {:?} every {} s, repeat {}, {}{}",
            a.squares.len(),
            a.cycle,
            a.delay,
            a.repeat,
            if a.running { "started" } else { "NOT started" },
            if notes.is_empty() { String::new() } else { format!("; notes: {}", notes.join("; ")) }
        ));
        running.push((a, settings.exclude.clone()));
    }
    // Excluded squares: does any animator draw them anyway? (emitters.md
    // "Edge cases": (45, 57) at Daventry's stream never animates.)
    let mut excluded_by: BTreeMap<(i64, i64), Vec<&str>> = BTreeMap::new();
    for (a, exclude) in &running {
        for &sq in exclude {
            excluded_by.entry(sq).or_default().push(a.name.as_str());
        }
    }
    for ((i, j), names) in &excluded_by {
        let by: Vec<&str> = running
            .iter()
            .filter(|(b, _)| b.squares.iter().any(|&(x, y)| (x as i64, y as i64) == (*i, *j)))
            .map(|(b, _)| b.name.as_str())
            .collect();
        log.summary(format!("  excluded square ({i}, {j}) (by {} animators): animated by {by:?}", names.len()));
    }
    let animators: Vec<GroundAnimator> = running.into_iter().map(|(a, _)| a).collect();
    // Every material each animated square can show: its own, and the
    // cycles of the animators that change it.
    let mut triangles = BTreeMap::new();
    let mut needed = std::collections::BTreeSet::new();
    let mut floor_differs = std::collections::BTreeSet::new();
    // Squares whose own turn differs from a cycle material's (where the Q50
    // stand-in changes the picture), per animator.
    let mut kept_turn: Vec<String> = Vec::new();
    let terrain = &ground.terrain;
    for a in &animators {
        for &(i, j) in &a.squares {
            ground.animated.insert((i, j));
            let own = ground.materials.get(i, j).unwrap();
            // The square keeps its own material's orientation whatever it
            // shows: the user's check of our viewer against the data (shore
            // and corner squares are one texture in up to four turns, the
            // animation frames are stored unturned). Stand-in until Q50;
            // emitters.md rules 2 and 6 read as "the new material's turn".
            let code = ground.orientation.get(own as usize).copied().unwrap_or(0);
            if a.cycle.iter().chain(&a.cycle2).any(|&m| ground.orientation.get(m as usize).copied().unwrap_or(0) != code) {
                kept_turn.push(a.name.clone());
            }
            // The second cycle too (`terAnimSwitch`, D-8a).
            for m in std::iter::once(own).chain(a.cycle.iter().copied()).chain(a.cycle2.iter().copied()) {
                needed.insert(m);
                // Cut into the light map's cells, like the rest of the ground (M1 step 4c).
                let cells = 1usize << terrain.settings.light_scale;
                triangles.entry(((i, j), m)).or_insert_with(|| terrain.square_cells(kq8_data::terrain::Level::Surface, i, j, m, code, cells));
            }
            let corners = [(i, j), (i + 1, j), (i, j + 1), (i + 1, j + 1)];
            if corners.iter().any(|&(x, y)| terrain.point_height_on(kq8_data::terrain::Level::Floor, x, y) != terrain.point_height(x, y)) {
                floor_differs.insert((i, j));
            }
        }
    }
    let mut per: BTreeMap<String, usize> = BTreeMap::new();
    for name in kept_turn {
        *per.entry(name).or_default() += 1;
    }
    log.summary(format!(
        "ground animation: squares keeping their own turn where a cycle material has another (Q50 stand-in): {} {per:?}",
        per.values().sum::<usize>()
    ));
    let mut looks = BTreeMap::new();
    for m in needed {
        let look = match ground.textures.get(m as usize).cloned().flatten() {
            Some(name) => {
                log.quiet = true;
                let look = load_texture(world, game, &name, &ground.palette, log);
                log.quiet = false;
                if let Look::Missing(why) = &look {
                    log.summary(format!("  ground animation: material {m}: MISSING {why} (drawn magenta)"));
                }
                Some(look)
            }
            None => {
                log.summary(format!("  ground animation: material {m} is not a texture; squares showing it are not drawn"));
                None
            }
        };
        looks.insert(m, look);
    }
    log.summary(format!(
        "ground animation: {} animators ({} running), {} animated squares ({} over a different floor), {} materials",
        animators.len(),
        animators.iter().filter(|a| a.running).count(),
        ground.animated.len(),
        floor_differs.len(),
        looks.len()
    ));
    GroundAnimAssets { animators, materials: ground.materials.clone(), triangles, looks, floor_differs }
}

/// `set KQWorld::<setting> <name>` in the world's `world.cs`, e.g.
/// `terrainPalette` or `objectPalette` (models-and-textures.md, Q3). The
/// first such line is used; Daventry's 8-bit and high-colour branches name
/// the same file.
fn world_palette_name(world: &World, setting: &str) -> Option<String> {
    let (_, bytes) = world.load("world.cs")?.ok()?;
    let text: String = bytes.iter().map(|&b| b as char).collect();
    let key = format!("KQWorld::{setting}");
    text.lines().find_map(|l| {
        let mut w = l.split_whitespace();
        (w.next()?.eq_ignore_ascii_case("set") && w.next()?.eq_ignore_ascii_case(&key))
            .then(|| w.next().map(str::to_string))
            .flatten()
    })
}

/// `allowShadows 0|1` from the world's `world.cs` (`characters.md` rule 36),
/// scanning its `Init` section (taking the last explicit line).
fn world_allow_shadows(world: &World) -> Option<bool> {
    let (_, bytes) = world.load("world.cs")?.ok()?;
    let text: String = bytes.iter().map(|&b| b as char).collect();
    let mut found = None;
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("");
        for stmt in line.split(';') {
            let mut w = stmt.split_whitespace();
            if w.next().is_some_and(|c| c.eq_ignore_ascii_case("allowShadows")) {
                if let Some(v) = w.next().and_then(|v| v.parse::<f64>().ok()) {
                    found = Some(v != 0.0);
                }
            }
        }
    }
    found
}

/// Reads the screen/GUI palette named by `world.cs` (`KQWorld::objectPalette`,
/// etc.; `interface.md` rules 1c–1f, Q118) from the world's `.vol` archives
/// (`resource.vol`, then `8gui.vol`) first, falling back to `GAME/Resource`
/// and `GAME/8Gui`.
pub fn load_screen_palette(game: &GameDir, world: &World) -> (Option<(String, Vec<u8>)>, String) {
    const SETTINGS: [&str; 5] = ["objectPalette", "loadingPalette", "interiorPalette", "terrainPalette", "connorPalette"];
    let mut names: Vec<(&str, String)> = Vec::new();
    for s in SETTINGS {
        if let Some(n) = world_palette_name(world, s).filter(|n| !names.iter().any(|(_, m)| m.eq_ignore_ascii_case(n))) {
            names.push((s, n));
        }
    }
    let note = if names.is_empty() {
        "world.cs names no KQWorld:: palette".to_string()
    } else {
        names.iter().map(|(s, n)| format!("KQWorld::{s} {n}")).collect::<Vec<_>>().join(", ")
    };
    let found = names.iter().find_map(|(_, n)| {
        if let Some(Ok(pair)) = world.load_from("resource", n) {
            return Some(pair);
        }
        if let Some(Ok(pair)) = world.load_from("8gui", n) {
            return Some(pair);
        }
        for rel in [format!("GAME/Resource/{n}"), format!("GAME/8Gui/{n}")] {
            if let Some(path) = game.find(&rel) {
                if let Ok(bytes) = std::fs::read(&path) {
                    return Some((rel, bytes));
                }
            }
        }
        None
    });
    (found, note)
}

/// Daventry's (or any world's) placed objects: each different model once,
/// plus where each copy goes.
/// A world's map file (M6 6d-2, `magic-map.md` rule 3): where it was
/// read, its keys, and the terrain's `hazeDistance` (rule 13).
pub struct MapFile {
    pub label: String,
    pub keys: kq8_data::magic_map::MapKeys,
    pub haze: Option<f64>,
}

pub struct Objects {
    /// The world's animations packed for the graphics card (step 4),
    /// made after reading (`world_build::pack_world`).
    pub pack: Option<crate::anim_gpu::WorldPack>,
    /// The world's shadow mask (`setShadowMask` in `Options.cs`, else the
    /// built-in 1; `characters.md` rule 36).
    pub shadow_world_mask: u32,
    /// `allowShadows 0|1` from `world.cs` (default `true` if absent; `characters.md` rule 36).
    pub allow_shadows: bool,
    /// `Some(allow)` if `world.cs` explicitly ran `allowShadows`, else `None`.
    pub allow_shadows_explicit: Option<bool>,
    /// (shape name as first written, model in model space).
    pub shapes: Vec<(String, Model)>,
    /// A placement, the index of its model in `shapes`, and whether it is
    /// an unused object (in a `.kq` file no start-up script loads; drawn
    /// only with the H key, viewer only).
    pub placed: Vec<(kq8_data::objects::Placement, usize, bool)>,
    /// Loaded objects that have a position but nothing we can draw: shown
    /// as markers on request (viewer only, not a game rule).
    pub markers: Vec<Marker>,
    /// Connor, if the world script loads him: placement, animations, keys.
    pub connor: Option<(kq8_data::objects::Placement, ConnorAssets)>,
    /// Where the world script puts the camera object `KQCamera`, if anywhere.
    pub camera_start: Option<[f32; 3]>,
    /// Every building the start-up scripts load (hidden ones too: hiding
    /// only changes the drawing), as colliders (M2 step 2d-3).
    pub buildings: Vec<kq8_core::collide::BuildingCollider>,
    /// Each building's collision type (default 0x28), same order.
    pub building_types: Vec<u32>,
    /// Each building as a click target (M3 step 3g-2), same order.
    pub building_clicks: Vec<kq8_core::world::ActiveBuilding>,
    /// Placed objects other than buildings and doors whose collision type
    /// blocks the camera's view (bit 0x8 or 0x1000), by their box (2f-2).
    pub view_boxes: Vec<kq8_core::collide::BoxCollider>,
    /// Every other placed object that collides with Connor (box from
    /// `BOUNDS.KQ`, type and mask rule; hidden ones too), M2 step 2d-5.
    /// Doors are not in it (their boxes move; `door_view.rs`).
    pub objects: Vec<kq8_core::collide::BoxCollider>,
    /// The doors the start-up scripts load (M3 step 3a), and the chests
    /// (3e-4: same movements and drawing; `DoorAssets::chest` is set).
    pub doors: Vec<DoorAssets>,
    /// The doors' animations, each different one once.
    pub door_animations: Vec<Animation>,
    /// Objects other than doors with the clickable bit 0x20 and a box.
    pub clickables: Vec<kq8_core::world::Clickable>,
    /// Every loaded object's name (for scripts: "unknown object").
    pub known: Vec<String>,
    /// The variables the start-up scripts left.
    pub vars: kq8_data::world_script::Vars,
    /// Every `.cs` of the world: (file name, bytes).
    pub scripts: Vec<(String, Vec<u8>)>,
    /// Connor's `attackDist` from `GAME/Kq/Connor.kq` (doors.md rule 11).
    pub attack_dist: Option<f32>,
    /// Connor's `stats=` and `level=` from `GAME/Kq/Connor.kq` (3i-6).
    pub connor_stats: Option<(String, Option<String>)>,
    /// Connor's `.kq` `immunities=` mask (`water.md` rule 5, default `0`).
    pub connor_immunities: u16,
    /// What `Connor.kq` gives the fight (M5 5c-4, `fighting.md` rules 24,
    /// 39–41).
    pub connor_fight: Option<kq8_core::fight::ConnorFight>,
    /// Connor's start inventory from `Connor.kq` (M4 4c-2,
    /// `inventory.md` rule 4): per item its section name, type,
    /// quantity and `userId`, in list order; and the problems met.
    pub connor_inventory: (Vec<ConnorItem>, Vec<String>),
    /// What the start-up scripts give Connor (`conStart.cs`: items,
    /// `setLevel`, a stats event), in script order, done when play starts
    /// (DESIGN "Connor's levels checked", L-1).
    pub connor_start: Vec<kq8_core::connor_start::StartLine>,
    /// Every placed object's `stats=` line (3i-6): name, the line.
    pub object_stats: Vec<(String, String)>,
    /// The placed `KQMonster`s (M4 4a-2, `talking.md` rule 6): name,
    /// place after `move`, script.
    pub monsters: Vec<kq8_core::world::Monster>,
    /// Characters prepared for a script's loadKQ: they can speak once
    /// loaded (2026-10-22).
    pub dormant_monsters: Vec<kq8_core::world::Monster>,
    /// The message files and voice lookup, and `Options.cs`'s `set`
    /// lines (M4 4a-2), filled in by `main.rs`.
    pub talk: Option<(kq8_core::talk::Talk, Vec<(String, String)>)>,
    /// `GAME/patch/BOUNDS.KQ`, for the draw-distance balls (M1 7a);
    /// `None` if it could not be read.
    pub game_bounds: Option<kq8_data::bounds::BoundingBoxes>,
    /// The emitters the start-up scripts load (M3 step 3b-1).
    pub emitters: Vec<EmitterAssets>,
    /// The particle catchers (M3 step 3b-2): name and settings.
    pub catchers: Vec<(String, kq8_data::effects::CatcherSettings)>,
    /// The traps (M3 step 3d-2), where the start-up scripts left them.
    pub traps: Vec<kq8_core::trap::TrapSettings>,
    /// The conversation info objects (`KQConvInfo`, M4 4e-3).
    pub conv_infos: Vec<kq8_data::conv_info::ConvInfo>,
    /// `KQAudibleObject`s the start-up scripts load (M3 step 3h-3,
    /// sound.md rules 43-44).
    pub audibles: Vec<kq8_core::sound::Audible>,
    /// Objects prepared for a script's `loadKQ` while playing (M3 3k-4):
    /// lower-case file name, object name.
    pub dormant: Vec<(String, String, Option<String>)>,
    /// Startup-loaded objects (e.g. Swamp's `weedsnd.kq` / `WeedGarbledSound`)
    /// that scripts also reload with `loadKQ` after `deleteObject`.
    pub reloadable_live: Vec<(String, String, Option<String>)>,
    /// The traps among them (lower-case names): built, switched off until
    /// their `loadKQ`.
    pub dormant_traps: Vec<String>,
    /// Solid colliders for dormant objects waiting for `loadKQ` (`objects.md`
    /// "Where a world's objects come from" rule 6), activated in `apply_loads`.
    pub dormant_colliders: Vec<kq8_core::collide::BoxCollider>,
    /// Objects with `conCollisionAction` not 0 (`connor-collision.md`
    /// rule 7, D-10a), lower-case names.
    pub con_collision: Vec<String>,
    /// K-1: prototypes for the scripts' `KQMonster::add`: prototype name
    /// (`<name>@add`), file (lower case), script.
    pub added: Vec<(String, String, Option<String>)>,
    /// The files a script may load while playing as new copies (M5 5d-3):
    /// read and built at the start like an unused object, hidden.
    pub templates: Vec<TemplateAssets>,
    /// `KQTrap` templates loaded by scripts at runtime (`temple4`'s `firetrap.kq`).
    pub trap_templates: Vec<(String, kq8_core::trap::TrapSettings)>,
    /// The world's music object (`KQMusic`, `music.kq`; M3 step 3h-5,
    /// sound.md rule 57), if a start-up script loads one.
    pub music: Option<kq8_core::music::Music>,
    /// Each building's `footsoundType` by lower-case name, `None` if it
    /// has none (M3 3h-4, sound.md rule 39).
    pub footsounds: BTreeMap<String, Option<i64>>,
    /// `KQPointLight` objects the start-up scripts load (object-lighting.md
    /// rules 24, 25; M1 7c-1): name and light.
    pub point_lights: Vec<(String, kq8_data::lights::PointLight)>,
    /// The ground animators in load order (M3 step 3b-3).
    pub animators: Vec<(String, kq8_data::effects::AnimatorSettings)>,
    /// Placed objects whose current movement plays (M3 step 3c).
    pub animated: Vec<AnimatedAssets>,
    /// `KQMonster::changeAnmFile` sets preloaded from scripts (T4-7, pending `Q214`).
    pub alt_anms: BTreeMap<String, Vec<(String, kq8_data::objects::CurrentLoop, usize)>>,
    /// Their animations, each (model, loop) once.
    pub object_animations: Vec<Animation>,
    /// The item types and the item objects the start-up scripts made (M3
    /// step 3e-3; items.md rule 9).
    pub items: kq8_core::item::Items,
    /// Each item type that can appear in this world (`IDName`) -> its
    /// model in `shapes`.
    pub item_shapes: BTreeMap<String, usize>,
    /// Corpse shapes of the fighters (`fighting.md` rule 32; M5 5c-7), and
    /// their bolts' (rule 36; 5c-9): lower-case shape name -> model slot.
    pub corpse_shapes: BTreeMap<String, usize>,
    /// The projectile files the fighters shoot (M5 5c-9), by lower-case name.
    pub projectiles: BTreeMap<String, kq8_data::characters::ProjectileKeys>,
    /// The objects whose `groupsAlways` has bit 2048 (M5 5g-7).
    pub reveal_objects: Vec<String>,
    /// The pictures the world's `KQObject::changeBmp` lines swap in, by
    /// lower-case name (`characters.md` rule 4a; batch 2 D-6).
    pub swap_looks: Vec<(String, Look)>,
    /// The world's placed portals' keys (M6 6e-6).
    pub portals: Vec<kq8_data::magic_map::PortalKeys>,
    /// The `KQPortal` files in `GAME/Kq` (the teleporters'), by file name
    /// (M6 6e-6c).
    pub portal_files: Vec<(String, kq8_data::magic_map::PortalKeys)>,
    /// The shield's orbits (`orbit1.kq`–`orbit3.kq`, M5 5g-4) and their
    /// model slots.
    pub orbit: Vec<(kq8_data::characters::OrbitKeys, Option<usize>)>,
    /// Lines about items at load, for `items.log`.
    pub item_lines: Vec<String>,
    /// The world's magic map (M6 6d-2): the last `<x>map.kq` a start-up
    /// script loads (`magic-map.md` rule 3).
    pub map: Option<MapFile>,
    /// Lines about characters at load, for `characters.log` (M4 4d-2).
    pub character_lines: Vec<String>,
    /// The ground, for z -1 / -2 of items made while playing.
    pub ground: Option<kq8_data::Terrain>,
    /// `KQWorld::MaxMonsters` from `world.cs` (`character-movement.md`
    /// rule 20; M5 5a-4).
    pub max_monsters: Option<usize>,
    /// U-7 (`water.md` "Liquid damage" rule 2): the terrain damage timers
    /// `world.cs` sets in its `Init` (name, value).
    pub damage_timers: Vec<(String, String)>,
    /// U-10 (`objects.md` "River controls"): Dead City's river-dipping boxes.
    pub river_controls: Vec<kq8_core::world::RiverControl>,
    /// `KQHazer` proximity haze zones (`object-lighting.md` rules 23a–23e).
    pub hazers: Vec<kq8_core::hazer::Hazer>,
    /// `KQSwampTile` gas-trap/stump tiles (`tile-puzzle.md` rules 36–40).
    pub swamp_tiles: Vec<kq8_core::swamp_tile::SwampTile>,
    /// Objects with `projectileFile` that fire on `KQCueEvent 500` (`ranged-weapons.md` rules 34–37).
    pub object_launchers: Vec<kq8_core::fight::ObjectLauncher>,
    /// Explicit `ouchSound=` from placed `.kq` files (`sound.md` rule 41, Q201).
    pub object_ouch_sounds: BTreeMap<String, String>,
    /// `alias` definitions from `newWorld.cs` passed to runtime scripts (`script-commands.md` rule 9).
    pub aliases: Vec<(String, String)>,
    /// `Options.cs` `notStartingHelp <0|1|2>` (`interface.md` rule 57).
    pub not_starting_help: Option<u8>,
    /// Restored per-interior `useAlternateLightmap` flags on return to a kept world (`object-lighting.md` rule 12).
    pub arrival_alt_lightmaps: BTreeMap<String, bool>,
    /// Restored `Place::World` items replacing start-up world items (`WorldInventory.kq`, `savefile.md` rule 16).
    pub restored_world_items: Option<Vec<kq8_core::item::ItemObject>>,
    /// Restored corpses from a kept world or saved game (`fighting.md` rule 32).
    pub restored_corpses: Vec<kq8_core::fight::Corpse>,
    /// Objects already gone when loading a kept world or saved game (`arrival.gone` ∪ `gone_skipped`).
    pub restored_gone: std::collections::BTreeSet<String>,
    /// Lower-case names of objects whose state came from `arrival.states` / kept doors/chests.
    pub restored_kept_names: Vec<String>,
    /// Restored `(lower_name, hidden)` overrides from `arrival.states`.
    pub restored_plain_hidden: Vec<(String, bool)>,
    /// Restored `(lower_name, movement, phase)` for characters saved mid-death.
    pub restored_dying: Vec<(String, String, f32)>,
    /// Restored `(lower_name, anm_file)` for characters saved after `KQMonster::changeAnmFile`.
    pub restored_anm_files: Vec<(String, String)>,
    /// Restored runtime `KQObject::collisionType` overrides on characters and static clickables.
    pub restored_collision_overrides: BTreeMap<String, u32>,
    /// Restored runtime `KQMonster::setHome` overrides.
    pub restored_custom_homes: BTreeMap<String, [f32; 3]>,
    /// Restored moved placements of pushed non-animated boxes.
    pub restored_pushed_places: BTreeMap<String, kq8_core::collide::Placement>,
    /// Restored runtime `KQObject::setAccepts` overrides.
    pub restored_accepts_overrides: BTreeMap<String, kq8_core::item::Accepts>,
    /// Restored HP for live non-`KQDragonHead` characters and `world.stats` objects.
    pub restored_health: BTreeMap<String, i64>,
    /// Restored runtime `KQObject::changeBmp` texture swaps.
    pub restored_bmp_swaps: BTreeMap<String, Vec<(String, String)>>,
    /// Restored runtime `KQObject::dither` overrides (including `0`).
    pub restored_dither_overrides: BTreeMap<String, u8>,
    /// Restored runtime `makeTranslucent` overrides on live `AnimObject`s and Connor.
    pub restored_translucency: BTreeMap<String, f32>,
    /// Restored runtime `setUseGravity` / `setMonUseGravity` overrides on characters.
    pub restored_gravity_overrides: BTreeMap<String, bool>,
    /// Restored runtime `setCanTurn` (`no_turn`) overrides on characters.
    pub restored_no_turn_overrides: BTreeMap<String, bool>,
    /// Lower-case names of characters whose `AlarmMsg`…`AlarmEnd` line was already spoken.
    pub restored_alarm_spoken: std::collections::BTreeSet<String>,
    /// Lower-case names of characters with `mustFlee` set (`fighting.md` rules 22.5, 37).
    pub restored_must_flee: std::collections::BTreeSet<String>,
    /// `(file, object_name)` pairs re-loaded from `arrival.came_in`.
    pub restored_came_in: Vec<(String, String)>,
    /// Preloaded `KQEmitter` templates for runtime spawning (`KQDragonHead::fireFile`, Batch 6; script `loadKQ`, T4-5).
    pub runtime_emitters: Vec<(String, EmitterAssets)>,
    /// `(file_key, emitter_name)` pairs kept for `door_view` -> `WorldState::emitter_templates` (T4-5).
    pub emitter_templates: Vec<(String, String)>,
    /// World stem (`Daventry`, `DeadCity`, ...).
    pub world_name: String,
}

/// A placed object whose movement plays (M3 step 3c; objects.md "Animated
/// objects at load"). It stays in `Objects::placed` (collision, logs) but
/// is drawn by `anim_view.rs`, not as a still model.
pub struct AnimatedAssets {
    /// Index into `Objects::placed`.
    pub placed: usize,
    /// Every movement in list order (M3 step 3i-4): name, `loop=` line
    /// and cues, index into `Objects::object_animations`.
    pub movements: Vec<(String, kq8_data::objects::CurrentLoop, usize)>,
    /// The movement shown at load (`currAnimName`, else movement 0).
    pub current: usize,
    /// `currAnimName` and `nextAnimName` as written (`anim-scripts.md`
    /// rule 3).
    pub anim_names: (Option<String>, Option<String>),
    /// `animPos` (`objects.md` "Animated objects at load" rule 4).
    pub anim_pos: Option<f32>,
    /// `flags` bit 8: random start and speed.
    pub random: bool,
    /// `script=`, if any.
    pub script: Option<String>,
    /// `classType=KQAnimOnce` (`anim-scripts.md` rule 11; M5 5d-1).
    pub once: bool,
    /// `classType=KQBoulder` (`pushing.md` rules 12a–12d): pauses after 0.5 s and rolls on push.
    pub boulder: bool,
    /// `classType=KQLavaTile` (`tile-puzzle.md` rule 42): rising/sinking lava tiles.
    pub lava_tile: bool,
    /// `classType=KQPushTile` (`pushing.md` 13a–13e, Batch 7): initial `tilepos`.
    pub push_tile: Option<i32>,
    /// File `hidden=` flag (`KQLucreto` initial visibility guard).
    pub initially_hidden: bool,
    /// A character's own values (M4 4d-2), `None` for other objects.
    pub character: Option<CharacterAssets>,
    /// A character's mouth textures `lip0`…`lip7` (M4 4d-5, rule 25),
    /// coloured with the object palette; `None` where one is missing.
    pub lip_looks: Vec<Option<Look>>,
}

/// A file a script may load while playing as new copies (M5 5d-3; plan
/// 5d): built at the start (hidden, at its own place), with what core
/// needs for a copy.
pub struct TemplateAssets {
    /// Lower-case file name, as `loadKQ` names it.
    pub file: String,
    /// Index into `Objects::placed` (its model slot is there).
    pub placed: usize,
    pub name: String,
    pub script: Option<String>,
    /// Its `BOUNDS.KQ` box (by shape, then name), its collision type and
    /// mask.
    pub bounds: Option<([f32; 3], [f32; 3])>,
    pub collider_type: u32,
    pub collider_mask: u32,
    pub accepts_inventory: Option<String>,
    pub accept_all_items: bool,
    pub too_far_away_action: i64,
    pub do_not_point_at: bool,
    pub gravity: Option<kq8_core::world::StillGravity>,
    /// Animated (in `Objects::animated`): 5d-4.
    pub animated: bool,
}

/// An emitter (`classType=KQEmitter`) as loaded (docs/behaviour/emitters.md).
#[derive(Clone)]
pub struct EmitterAssets {
    pub name: String,
    /// The position as the file or the `loadKQ` line gives it, and after
    /// the usual placement rules (and any `move`).
    pub written: [f32; 3],
    pub position: [f32; 3],
    pub settings: kq8_data::effects::EmitterSettings,
    /// `translucency` (256 = solid), read like any object's.
    pub translucency: f32,
    /// `b_hazeSolid` and `hazeMultiplier`, read like any object's
    /// (object-lighting.md rule 30).
    pub haze: (bool, f32),
    /// `tooFar` and groupsAlways / groupsActive3D / groupsActive3DFar,
    /// for the draw distance (rules 36, 37).
    pub too_far: f32,
    pub groups: [u32; 3],
    /// The particle model: index into `Objects::shapes`.
    pub shape: Option<usize>,
    /// Floor and surface heights under the emitter, for the log.
    pub ground: [Option<f32>; 2],
}

/// A door (`classType=KQDoor`) as loaded (docs/behaviour/doors.md).
pub struct DoorAssets {
    /// Its place after the ground rules.
    pub placement: kq8_data::objects::Placement,
    /// Every movement in list order: name, `loop=` line and cues, index
    /// into `Objects::door_animations`.
    pub movements: Vec<(String, kq8_data::objects::CurrentLoop, usize)>,
    /// The movement shown when loaded (`currAnimName`).
    pub current: usize,
    /// `currAnimName` and `nextAnimName` as written (`anim-scripts.md`
    /// rule 3).
    pub anim_names: (Option<String>, Option<String>),
    /// `animPos` (`objects.md` "Animated objects at load" rule 4).
    pub anim_pos: Option<f32>,
    /// Shape of that movement (for the box lookup).
    pub shape: String,
    pub script: Option<String>,
    pub collider_type: u32,
    pub collider_mask: u32,
    pub accepts_inventory: Option<String>,
    pub accept_all_items: bool,
    pub too_far_away_action: i64,
    pub do_not_point_at: bool,
    /// Its `BOUNDS.KQ` box (own space), found in `finish`.
    pub bounds: Option<([f32; 3], [f32; 3])>,
    /// A `KQChest`'s own keys (M3 step 3e-4); `None` for a door.
    pub chest: Option<kq8_core::chest::ChestSettings>,
    /// Restored `KQDoor::state` from a kept/saved world (`savefile.md` rule 25).
    pub initial_door_state: Option<kq8_core::door::DoorState>,
    /// Restored `KQChest` state & remembered item from a kept/saved world (`savefile.md` rule 26).
    pub initial_chest_state: Option<(kq8_core::chest::ChestState, Option<String>)>,
    /// Restored `KQChest` hidden flag (`savefile.md` rule 26).
    pub initial_chest_hidden: Option<bool>,
    /// True when this door/chest/animated object came from a kept or saved snapshot.
    pub from_kept: bool,
    /// A scripted animated object (3e-5), not a door.
    pub object: bool,
}

/// What `place_door` places.
#[derive(Clone, Copy, PartialEq)]
enum Mover {
    Door,
    Chest,
    /// A clickable `KQAnimObject` with a script whose movement is still
    /// when loaded (3e-5).
    Object,
}

/// A building's collision type when its `.kq` gives none (camera.md
/// "Obstacles").
pub const BUILDING_TYPE: u32 = 0x28;

/// Collision type bits that block the camera's view line (camera.md
/// "Obstacles").
pub const VIEW_BLOCKING: u32 = 0x8 | 0x1000;

/// What collision needs to know about a placed object (M2 step 2d-5,
/// connor-physics.md "Collision shape").
struct CollisionInfo {
    /// The shape name as the object gives it (an animated object: the
    /// shape of the movement it has when it is loaded).
    shape: String,
    collider_type: u32,
    collider_mask: u32,
    /// `script=` and the click keys (`doors.md` rules 12-16), for a
    /// clickable one (3f).
    script: Option<String>,
    accepts_inventory: Option<String>,
    accept_all_items: bool,
    too_far_away_action: i64,
    do_not_point_at: bool,
    /// `footsoundType=` (buildings, `sound.md` rule 39; M3 3h-4).
    footsound_type: Option<i64>,
    /// `collisionShape=1`: a ball stack (M3 3j).
    ball_stack: bool,
    /// A character (M4 4d-2): the name its box is looked up by first
    /// (characters.md rule 9); `Some(None)` = by its name only.
    character_box: Option<Option<String>>,
    /// `useGravity=1` on a non-character object (e.g. Dead City's `sclfthr.kq`).
    gravity: Option<kq8_core::world::StillGravity>,
}

/// `colliderType` / `colliderMask` from an object's section: a whole
/// number (decimal, or hex with `0x`) at the start of the value; anything
/// after it (`97`, two tabs, `#World, Click, Attack` in Barren and IceWorld) is a
/// comment (our reading). `default` if missing. A value that can't be read
/// gives the default and a problem text.
fn collider_value(s: &kq8_data::kq_text::Section, key: &str, default: u32) -> (u32, Option<String>) {
    let Some(full) = s.get(key) else { return (default, None) };
    let v = full.split(|c: char| c.is_whitespace() || c == '#').next().unwrap_or("");
    let parsed = match v.strip_prefix("0x").or_else(|| v.strip_prefix("0X")) {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => v.parse::<i64>().ok().map(|n| n as u32),
    };
    match parsed {
        Some(n) => (n, None),
        None => (default, Some(format!("{key}={full} is not a whole number; default {default:#x} used"))),
    }
}

/// What an H-key marker represents, used for color coding in the viewer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkerKind {
    DamageTrap,
    RopeTrap,
    PortalTrap,
    WalkRunTrap,
    MusicTrap,
    GenericTrap,
    HazeZone,
    ClickBox,
    OtherBox,
    Point,
}

impl MarkerKind {
    pub fn label(self) -> &'static str {
        match self {
            MarkerKind::DamageTrap => "damage trap",
            MarkerKind::RopeTrap => "rope trap",
            MarkerKind::PortalTrap => "portal trap",
            MarkerKind::WalkRunTrap => "walk/run trap",
            MarkerKind::MusicTrap => "music trap",
            MarkerKind::GenericTrap => "generic trap",
            MarkerKind::HazeZone => "haze zone",
            MarkerKind::ClickBox => "click box",
            MarkerKind::OtherBox => "other box",
            MarkerKind::Point => "point",
        }
    }
}

/// Classifies a trap's behavior from its `.cs` script text (ignoring `#`
/// comments). `KQSpiriTrap` is always classified as [`MarkerKind::DamageTrap`].
pub fn classify_trap_script(script_name: Option<&str>, script_text: Option<&str>, is_spirit: bool) -> MarkerKind {
    if is_spirit {
        return MarkerKind::DamageTrap;
    }
    let words: Vec<String> = script_text
        .unwrap_or("")
        .lines()
        .flat_map(|line| line.split('#').next().unwrap_or("").split_whitespace())
        .map(|w| w.trim_matches(['"', '\''].as_slice()).to_ascii_lowercase())
        .filter(|w| !w.is_empty())
        .collect();

    let is_damage = words.iter().any(|w| {
        matches!(
            w.as_str(),
            "kqattackevent" | "killconnor" | "kqconner::reducehealth" | "kqconner::setreldamage" | "lightonfire" | "kqobject::lightonfire"
        ) || w.split(',').any(|part| part.trim() == "killconnor")
    });
    if is_damage {
        return MarkerKind::DamageTrap;
    }

    if words.iter().any(|w| w == "kqconner::setrope") {
        return MarkerKind::RopeTrap;
    }

    let is_portal = words.windows(3).any(|w| (w[0] == "kqmonster::setstate" || w[0] == "setstate") && w[1] == "connor" && w[2] == "portal")
        || words.windows(4).any(|w| {
            (w[0] == "kqmonster::setstate" || w[0] == "setstate")
                && w[1] == "connor"
                && w[2] == "special"
                && w[3].split(',').any(|p| matches!(p.trim(), "portal" | "portalx"))
        });
    if is_portal {
        return MarkerKind::PortalTrap;
    }

    let base_name = script_name
        .and_then(|n| n.rsplit(['/', '\\']).next())
        .map(str::to_ascii_lowercase);
    if matches!(base_name.as_deref(), Some("walk_la.cs" | "run_la.cs")) || words.iter().any(|w| w == "kqconner::setrun") {
        return MarkerKind::WalkRunTrap;
    }

    if words.iter().any(|w| matches!(w.as_str(), "kqmusic::push" | "kqmusic::pop")) {
        return MarkerKind::MusicTrap;
    }

    MarkerKind::GenericTrap
}

pub struct Marker {
    pub name: String,
    pub class: String,
    pub script: Option<String>,
    pub kind: MarkerKind,
    /// After the same ground rules as drawn objects.
    pub position: [f32; 3],
    /// Placement angles (`dirX/Y/Z`); only applied when `rotated` is true.
    pub angles: [f32; 3],
    /// Traps are never turned (`traps.md` rule 1); other boxed objects follow placement angles.
    pub rotated: bool,
    /// Own-space `BBMinX/Y/Z`..`BBMaxX/Y/Z` when present on this hidden object.
    pub bounds: Option<([f32; 3], [f32; 3])>,
    /// `KQHazer` `(radius, inner_radius)` for wireframe rings on `H`.
    pub hazer_radii: Option<(f32, f32)>,
    /// True: a character in an `.anm` file (drawn by the game, not by us
    /// yet). False: no model at all (traps, sounds, paths...).
    pub anm: bool,
}

/// Reads `BBMinX/Y/Z`..`BBMaxX/Y/Z` if any of those keys appear on `s`.
fn section_bounds(s: &kq8_data::kq_text::Section) -> Option<([f32; 3], [f32; 3])> {
    let keys = ["BBMinX", "BBMinY", "BBMinZ", "BBMaxX", "BBMaxY", "BBMaxZ"];
    if !keys.iter().any(|k| s.get(k).is_some()) {
        return None;
    }
    let num = |k: &str| s.get(k).and_then(|v| v.trim().parse::<f32>().ok()).unwrap_or(0.0);
    Some(([num("BBMinX"), num("BBMinY"), num("BBMinZ")], [num("BBMaxX"), num("BBMaxY"), num("BBMaxZ")]))
}

/// Reads the objects the world's start-up scripts load, in script order,
/// and loads the models they name (rules: docs/behaviour/objects.md).
/// `terrain` gives the ground rules and, for the log, how far each placed
/// model's lowest point is from the ground under it.
/// A world Connor arrives in through a world change (M6 6e-3,
/// `world-change.md` rules 18, 21).
#[derive(Debug, Clone)]
pub struct Arrival {
    /// The game-wide `NoName<n>` counter carried over (rule 18): the new
    /// world's start names nothing below it.
    pub no_name_from: usize,
    /// The arriving portal's own list and movement (`exitAnmFile`,
    /// `exitAnim`; M6 6e-7), loaded for the Special state.
    pub exit_movement: Option<(String, String)>,
    /// A kept world (M6 6e-8): its variables (rule 13, set after the
    /// world's own start values) and the objects that left it (rule 12,
    /// not loaded again), lower case.
    pub kept_vars: Vec<(String, String)>,
    pub gone: std::collections::BTreeSet<String>,
    /// Files a script's `loadKQ` brought in on an earlier visit (rule 12),
    /// lower case, in order: loaded again after the start script (rule
    /// 14.5), as objects in the world from the start.
    pub came_in: Vec<String>,
    /// Kept animated and scripted objects' state by lower-case name (DESIGN
    /// K-2, rules 12, 15): put into their `.kq` values when they load.
    pub states: BTreeMap<String, kq8_core::world::KeptState>,
    /// The kept maps by map index (rule 16): this world's own, when it was
    /// visited before, replaces its shipped file.
    pub kept_maps: BTreeMap<usize, (String, kq8_data::magic_map::MapKeys, String)>,
    /// River controls whose `rustedOne` switch is already set (U-10, rule 6f).
    pub rusted_rivers: Vec<String>,
    /// Restored per-interior `useAlternateLightmap` flags (`object-lighting.md` rule 12).
    pub alt_lightmaps: BTreeMap<String, bool>,
    /// Restored door states by lower-case name (`KQDoor`, `savefile.md` rule 25).
    pub doors: BTreeMap<String, kq8_core::world::KeptDoorState>,
    /// Restored chest states by lower-case name (`KQChest`, `savefile.md` rule 26).
    pub chests: BTreeMap<String, kq8_core::world::KeptChestState>,
    /// Restored loose/dropped world items (`WorldInventory.kq`, `savefile.md` rule 16).
    pub world_items: Option<Vec<kq8_core::item::ItemObject>>,
    /// Restored `KQMusic` tune stack, bottom first (`Music.kq`, `savefile.md` rule 12).
    pub music_stack: Option<Vec<String>>,
    /// If `Some`, only non-permanent persistent objects listed here (lower case) are placed (`newWorld.cs`, `savefile.md` rules 39-40).
    pub present_objects: Option<std::collections::BTreeSet<String>>,
    /// Additional item `IDName`s carried by Connor or in saved `world_items` to preload models for.
    pub extra_item_kinds: Vec<String>,
    /// Restored corpses from a kept world or saved game (`fighting.md` rule 32).
    pub corpses: Vec<kq8_core::fight::Corpse>,
    /// Restored runtime `KQObject::collisionType` overrides on characters and static clickables.
    pub collision_overrides: BTreeMap<String, u32>,
    /// Restored runtime `KQMonster::setHome` overrides.
    pub custom_homes: BTreeMap<String, [f32; 3]>,
    /// Restored runtime `KQObject::setHidden` overrides on placed objects (incl. plain static).
    pub plain_hidden: BTreeMap<String, bool>,
    /// Restored moved placements of pushed non-animated boxes.
    pub pushed_places: BTreeMap<String, kq8_core::collide::Placement>,
    /// Restored runtime `KQObject::setAccepts` overrides.
    pub accepts_overrides: BTreeMap<String, kq8_core::item::Accepts>,
    /// Restored HP for live non-`KQDragonHead` characters and `world.stats` objects.
    pub saved_health: BTreeMap<String, i64>,
    /// Restored runtime `KQObject::changeBmp` texture swaps.
    pub bmp_swaps: BTreeMap<String, Vec<(String, String)>>,
    /// Restored runtime `KQObject::dither` overrides (including `0`).
    pub dither_overrides: BTreeMap<String, u8>,
    /// Restored runtime `makeTranslucent` overrides on live `AnimObject`s and Connor.
    pub translucency_overrides: BTreeMap<String, f32>,
    /// Restored runtime `setUseGravity` / `setMonUseGravity` overrides on characters.
    pub gravity_overrides: BTreeMap<String, bool>,
    /// Restored runtime `setCanTurn` (`no_turn`) overrides on characters.
    pub no_turn_overrides: BTreeMap<String, bool>,
    /// Lower-case names of characters whose `AlarmMsg`…`AlarmEnd` line was already spoken.
    pub alarm_spoken: std::collections::BTreeSet<String>,
    /// Lower-case names of characters with `mustFlee` set (`fighting.md` rules 22.5, 37).
    pub must_flee: std::collections::BTreeSet<String>,
}

/// `arrival`: `Some` for a world change: `conStart.cs` is not run (rule
/// 21: only a developer start sets `$Testing`; Connor brings his own
/// things), and the `NoName` counter goes on from the carried one.
/// `progress`: the scripts' `setLoadProgress` percent, for the loading
/// screen (M6 6e-4a, `world-change.md` rule 24).
pub fn load_objects(game: &GameDir, world: &World, terrain: &kq8_data::Terrain, log: &mut Log, arrival: Option<Arrival>, progress: Option<std::sync::Arc<std::sync::atomic::AtomicU32>>) -> Objects {
    use kq8_data::world_script::{LoadKq, LoadName};
    // Where the time goes (the user's question, 2026-10-23).
    crate::timeline::reset();
    let mut phases: Vec<(&str, u128)> = Vec::new();
    let mut since = Instant::now();
    let mut phase = |what: &'static str, since: &mut Instant| {
        phases.push((what, since.elapsed().as_millis()));
        *since = Instant::now();
    };

    let palette_name = world_palette_name(world, "objectPalette").unwrap_or_else(|| {
        let fallback = format!("{}.ppl", world.name);
        log.summary(format!("objects: world.cs names no KQWorld::objectPalette; using {fallback}"));
        fallback
    });
    log.summary(format!("objects: palette {palette_name} (KQWorld::objectPalette)"));
    let allow_shadows_explicit = world_allow_shadows(world);
    let allow_shadows = allow_shadows_explicit.unwrap_or(true);
    log.summary(format!(
        "shadows: allowShadows {} ({})",
        u8::from(allow_shadows),
        if allow_shadows_explicit.is_some() { "world.cs" } else { "not in world.cs: default 1" }
    ));
    let patch_names = world.patch_override_names();
    if !patch_names.is_empty() {
        log.summary(format!("patch: {} override(s) in {}/patch: {:?}", patch_names.len(), world.name, patch_names));
    }
    let all_scripts: Vec<(String, String)> = world
        .entries_ending(".cs")
        .into_iter()
        .filter_map(|(n, _, b)| b.ok().map(|b| (n, b.iter().map(|&c| (c as char).to_ascii_lowercase()).collect())))
        .collect();
    // Files a script loads while playing with `loadKQ <file>` (M3 3k-4).
    let mut load_targets: std::collections::BTreeSet<String> = all_scripts
        .iter()
        .flat_map(|(_, t)| t.lines())
        .filter_map(|l| {
            let mut w = l.split('#').next().unwrap_or("").split_whitespace();
            (w.next() == Some("loadkq")).then(|| w.next()).flatten().map(|f| f.rsplit(['/', '\\']).next().unwrap_or(f).to_string())
        })
        .collect();
    // Engine-loaded KQDragonHead corpse box (fighting.md 7c, Batch 6).
    load_targets.insert(kq8_core::dragon::DRAGON_CORPSE_BOX.to_string());
    let mut items = item_types(game, log);
    // M6 6e-7: the movements of portals' own lists: this world's portals'
    // enterAnmFile / enterAnim (leaving), the arriving portal's exitAnmFile
    // / exitAnim (world-change.md rules 4, 5.2, 20.3).
    let mut portal_movements: Vec<(String, String)> = Vec::new();
    for (name, _, bytes) in world.entries_ending(".kq") {
        let Ok(bytes) = bytes else { continue };
        // Only files that say they are portals are parsed.
        if !bytes.windows(8).any(|w| w.eq_ignore_ascii_case(b"KQPortal")) {
            continue;
        }
        if let Some(k) = kq8_data::kq_text::parse(&bytes).iter().find_map(kq8_data::magic_map::PortalKeys::from_section) {
            if let (Some(file), Some(anim)) = (k.enter_anm_file.clone(), k.enter_anim.clone()) {
                log.detail(format!("portal file {name}: enter movement {anim} from {file}"));
                portal_movements.push((file, anim));
            }
        }
    }
    if let Some((file, anim)) = arrival.as_ref().and_then(|a| a.exit_movement.clone()) {
        portal_movements.push((file, anim));
    }
    if let Some(a) = &arrival {
        items.start_no_names_at(a.no_name_from);
        log.summary(format!("world change: NoName counter from {} (world-change.md rule 18); conStart.cs not run (rule 21)", a.no_name_from));
    }
    let mut extra_item_kinds = arrival.as_ref().map(|a| a.extra_item_kinds.clone()).unwrap_or_default();
    if let Some(items) = arrival.as_ref().and_then(|a| a.world_items.as_ref()) {
        extra_item_kinds.extend(items.iter().map(|i| i.kind.clone()));
    }
    let mut placer = Placer {
        gone: arrival.as_ref().map(|a| a.gone.clone()).unwrap_or_default(),
        gone_skipped: Vec::new(),
        kept_states: arrival.as_ref().map(|a| a.states.clone()).unwrap_or_default(),
        kept_doors: arrival.as_ref().map(|a| a.doors.clone()).unwrap_or_default(),
        kept_chests: arrival.as_ref().map(|a| a.chests.clone()).unwrap_or_default(),
        present_objects: arrival.as_ref().and_then(|a| a.present_objects.clone()),
        extra_item_kinds,
        kept_applied: Vec::new(),
        restored_plain_hidden: Vec::new(),
        restored_dying: Vec::new(),
        restored_anm_files: Vec::new(),
        arrival_collision_overrides: arrival.as_ref().map(|a| a.collision_overrides.clone()).unwrap_or_default(),
        arrival_plain_hidden: arrival.as_ref().map(|a| a.plain_hidden.clone()).unwrap_or_default(),
        arrival_pushed_places: arrival.as_ref().map(|a| a.pushed_places.clone()).unwrap_or_default(),
        arrival_alt_lightmaps: arrival.as_ref().map(|a| a.alt_lightmaps.clone()).unwrap_or_default(),
        portal_movements,
        rusted_rivers: arrival.as_ref().map(|a| a.rusted_rivers.clone()).unwrap_or_default(),
        skip_con_start: arrival.is_some(),
        progress,
        map: None,
        load_targets,
        dormant: Vec::new(),
        reloadable_live: Vec::new(),
        dormant_traps: Vec::new(),
        trap_templates: Vec::new(),
        con_collision: Vec::new(),
        template_files: Vec::new(),
        used_no_place: Vec::new(),
        game,
        world,
        terrain,
        log,
        palette_name,
        all_scripts,
        interior_palette: None,
        shapes: Vec::new(),
        index_of: BTreeMap::new(),
        placed: Vec::new(),
        collision: Vec::new(),
        markers: Vec::new(),
        connor: None,
        attack_dist: None,
        connor_stats: None,
        connor_immunities: 0,
        connor_fight: None,
        connor_inventory: (Vec::new(), Vec::new()),
        connor_start: Vec::new(),
        object_stats: Vec::new(),
        monsters: Vec::new(),
        dormant_monsters: Vec::new(),
        doors: Vec::new(),
        door_animations: Vec::new(),
        door_animation_index: BTreeMap::new(),
        emitters: Vec::new(),
        runtime_emitters: Vec::new(),
        emitter_templates: Vec::new(),
        catchers: Vec::new(),
        traps: Vec::new(),
        river_controls: Vec::new(),
        hazers: Vec::new(),
        swamp_tiles: Vec::new(),
        has_lava_tiles: false,
        object_launchers: Vec::new(),
        object_ouch_sounds: BTreeMap::new(),
        conv_infos: Vec::new(),
        audibles: Vec::new(),
        music: None,
        point_lights: Vec::new(),
        animators: Vec::new(),
        animated: Vec::new(),
        object_animations: Vec::new(),
        object_animation_index: BTreeMap::new(),
        object_palette: None,
        located: BTreeMap::new(),
        skipped: BTreeMap::new(),
        unused_skipped: BTreeMap::new(),
        by_class: BTreeMap::new(),
        flag_values: BTreeMap::new(),
        hidden_values: BTreeMap::new(),
        missing_loc_counts: BTreeMap::new(),
        kq_variables: BTreeMap::new(),
        move_notes: BTreeMap::new(),
        sections: 0,
        raised: 0,
        fell_back: 0,
        on_ground_marker: 0,
        ignored_numbers: 0,
        unused_placed: 0,
        several_positions: 0,
        items,
        corpse_shapes: BTreeMap::new(),
        orbit: Vec::new(),
        reveal_objects: Vec::new(),
        portals: Vec::new(),
        portal_files: Vec::new(),
        drop_kinds: Vec::new(),
        projectiles: BTreeMap::new(),
        combat_apply: false,
        item_lines: Vec::new(),
        monster_types: None,
        pending_line: None,
        adding: false,
        added: Vec::new(),
        list_files: Default::default(),
        character_lines: Vec::new(),
        shadow_world_mask: None,
        allow_shadows,
    };

    // M6 6e-6c: the portal files in GAME/Kq, for a script's loadKQ.
    if let Some(dir) = game.find("GAME/Kq") {
        let mut paths: Vec<_> = std::fs::read_dir(dir).map(|d| d.filter_map(|e| e.ok()).map(|e| e.path()).collect()).unwrap_or_default();
        paths.sort();
        for path in paths {
            let Some(name) = path.file_name().and_then(|n| n.to_str()).filter(|n| n.to_ascii_lowercase().ends_with(".kq")).map(str::to_string) else { continue };
            let Ok(bytes) = std::fs::read(&path) else { continue };
            if let Some(k) = kq8_data::kq_text::parse(&bytes).iter().find_map(kq8_data::magic_map::PortalKeys::from_section) {
                placer.portal_files.push((name, k));
            }
        }
    }
    // Only what the world's start-up scripts load is in the world
    // (objects.md "Where a world's objects come from", Q16), placed while
    // the scripts run so `getLoc` and `move` see them (Q20).
    phase("scripts scanned, portal files read", &mut since);
    let mut script = kq8_data::world_script::run("newWorld.cs", &mut placer);
    // M6 6e-8 (world-change.md rules 12, 14.5): a kept world's objects
    // that scripts loaded while playing (Daventry's `waterfa2.kq`) are
    // loaded again after the start script, so they are in the world from
    // the start and get their `Init` with the others (rule 15).
    let mut restored_came_in: Vec<(String, String)> = Vec::new();
    for entry in arrival.as_ref().map(|a| a.came_in.as_slice()).unwrap_or_default() {
        let parts: Vec<&str> = entry.split_whitespace().collect();
        let Some(first) = parts.first() else { continue };
        let file = (*first).to_string();
        let name = match parts.get(1).copied() {
            Some(n) if !n.eq_ignore_ascii_case("same") => LoadName::Rename(n.to_string()),
            _ => LoadName::Keep,
        };
        let num = |k: usize| parts.get(k).and_then(|s| s.parse::<f32>().ok());
        let position = match (num(2), num(3), num(4)) {
            (Some(x), Some(y), Some(z)) => Some([x, y, z]),
            _ => None,
        };
        let angles = match (num(5), num(6), num(7)) {
            (Some(rx), Some(ry), Some(rz)) => Some([rx, ry, rz]),
            _ => None,
        };
        let load = LoadKq {
            file: file.clone(),
            name,
            position,
            angles,
            ignored_numbers: 0,
            from: "kept world (world-change.md rule 14.5)".into(),
            line: 0,
            inside_if: false,
        };
        let placed_before = placer.placed.len();
        let located_before: std::collections::BTreeSet<String> = placer.located.keys().cloned().collect();
        placer.log.summary(format!("world change: kept world: loadKQ {entry} again (loaded while playing on an earlier visit; rules 12, 14.5)"));
        placer.place(&load, None, false, &script.vars);
        let obj_name = placer
            .placed
            .get(placed_before)
            .map(|(p, _, _)| p.name.clone())
            .or_else(|| placer.located.keys().find(|k| !located_before.contains(*k)).cloned())
            .unwrap_or_else(|| file.trim_end_matches(".kq").to_string());
        restored_came_in.push((entry.clone(), obj_name));
        script.loads.push(load);
    }
    // K-1 (characters.md rule 3): prototypes of the creatures the scripts'
    // KQMonster::add lines make while playing.
    placer.prepare_script_adds(&script.vars);
    phase("start-up scripts run (objects placed and loaded)", &mut since);
    let log = &mut *placer.log;
    log.summary(format!(
        "world scripts: ran {:?}; missing scripts {:?}; {} loadKQ lines ({} inside if-blocks); unreadable lines {}; other commands (not run): {:?}",
        script.scripts,
        script.missing_scripts,
        script.loads.len(),
        script.loads.iter().filter(|l| l.inside_if).count(),
        script.bad_lines.len(),
        script.other_commands
    ));
    log.summary(format!(
        "  variables: {} set lines, {} at the end; unknown variables used: {:?}; getLoc lines {} (object not found: {}); move lines {}",
        script.sets,
        script.vars.len(),
        script.unknown_vars,
        script.getlocs,
        script.getloc_not_found.len(),
        script.moves
    ));
    for b in &script.bad_lines {
        log.summary(format!("  unreadable: {b}"));
    }
    for g in &script.getloc_not_found {
        log.summary(format!("  getLoc of an object not loaded (variable left as it was): {g}"));
    }

    // Unused objects: `.kq` files that no start-up script loads. Not in
    // the game's world at the start; drawn only with the H key so they can
    // be looked at (viewer only, not a game rule). Same rules as loaded
    // objects otherwise, with the file's own position and angles.
    let loaded_files: std::collections::BTreeSet<String> = script
        .loads
        .iter()
        .map(|l| l.file.rsplit(['/', '\\']).next().unwrap_or(&l.file).to_ascii_lowercase())
        .collect();
    playing_templates(&mut placer, &script.loads);
    placer.prepare_load_anims();
    for (name, label, bytes) in world.entries_ending(".kq") {
        if loaded_files.contains(&name.to_ascii_lowercase()) || placer.list_files.contains(&name.to_ascii_lowercase()) {
            continue;
        }
        let Ok(bytes) = bytes else { continue };
        let load = LoadKq {
            file: name.clone(),
            name: LoadName::Keep,
            position: None,
            angles: None,
            ignored_numbers: 0,
            from: "(no start-up script)".into(),
            line: 0,
            inside_if: false,
        };
        placer.place(&load, Some((label, bytes)), true, &script.vars);
    }
    // The world's scripts, for running them while the game plays (M3).
    phase("unused objects placed and loaded", &mut since);
    let mut scripts: Vec<(String, Vec<u8>)> = world.entries_ending(".cs").into_iter().filter_map(|(n, _, b)| b.ok().map(|b| (n, b))).collect();
    // Then the game-wide ones (`walk_la.cs`, ... in `GAME/Kq`, traps.md
    // "Data used"): searched after the world's folders, so a world's own
    // script of the same name wins (models-and-textures.md "Which one
    // wins"; `GAME/patch` before `GAME/Kq`: the note's likely reading).
    let mut shared = 0;
    for folder in ["GAME/patch", "GAME/Kq"] {
        let Some(dir) = game.find(folder) else { continue };
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        let mut files: Vec<_> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
        files.sort();
        for path in files {
            let Some(name) = path.file_name().and_then(|n| n.to_str()).map(str::to_string) else { continue };
            if !name.to_ascii_lowercase().ends_with(".cs") || scripts.iter().any(|(n, _)| n.eq_ignore_ascii_case(&name)) {
                continue;
            }
            if let Ok(bytes) = std::fs::read(&path) {
                scripts.push((name, bytes));
                shared += 1;
            }
        }
    }
    placer.log.summary(format!("scripts for play: {} from the world, {shared} game-wide (GAME/patch, GAME/Kq)", scripts.len() - shared));
    classify_markers(&mut placer.markers, &scripts);
    // anim-scripts.md rule 34 (Q157): the shapes `loadObject` makes while
    // playing, ready as the corpses' are (drawn by `item_view`).
    let mut object_shapes = std::collections::BTreeSet::new();
    for (name, bytes) in &scripts {
        for line in String::from_utf8_lossy(bytes).lines() {
            let mut w = line.split('#').next().unwrap_or("").split_whitespace();
            if w.next().is_some_and(|c| c.eq_ignore_ascii_case("loadObject")) {
                if let Some(file) = w.nth(1).filter(|f| f.to_ascii_lowercase().ends_with(".kqs") || f.to_ascii_lowercase().ends_with(".dts")) {
                    if object_shapes.insert(file.to_ascii_lowercase()) {
                        placer.load_corpse_shape(file, &format!("loadObject in {name}"));
                    }
                }
            }
        }
    }
    if !object_shapes.is_empty() {
        placer.log.summary(format!("loadObject shapes made ready (anim-scripts.md rule 34): {object_shapes:?}"));
    }
    if let Some(a) = &arrival {
        for c in &a.corpses {
            placer.load_corpse_shape(&c.shape, &c.name);
        }
    }
    let (item_shapes, item_lines) = placer.item_models(&script);
    let items = std::mem::take(&mut placer.items);
    let gone_skipped = std::mem::take(&mut placer.gone_skipped);
    let kept_applied = std::mem::take(&mut placer.kept_applied);
    if let Some(a) = arrival.as_ref().filter(|a| !a.kept_vars.is_empty() || !a.gone.is_empty() || !a.states.is_empty()) {
        placer.log.summary(format!(
            "world change: kept world: {} variables set over the start values (rules 13-14); {} objects that left it not loaded again: {:?} (rule 12); {} of {} kept object states put back: {:?} (K-2)",
            a.kept_vars.len(),
            gone_skipped.len(),
            gone_skipped,
            kept_applied.len(),
            a.states.len(),
            kept_applied
        ));
    }
    phase("scripts for play read, item models", &mut since);
    placer.log.summary(format!(
        "objects read, by phase: {}; inside them: {}",
        phases.iter().map(|(w, ms)| format!("{w} {ms} ms")).collect::<Vec<_>>().join(", "),
        crate::timeline::counters_line()
    ));
    placer.log.detail(format!("archive entries unpacked more than once (most first): {:?}", crate::timeline::most_repeated(crate::timeline::Counter::Unpack, 25)));
    let restored_plain_hidden = std::mem::take(&mut placer.restored_plain_hidden);
    let restored_dying = std::mem::take(&mut placer.restored_dying);
    let restored_anm_files = std::mem::take(&mut placer.restored_anm_files);
    let mut objects = placer.finish();
    objects.scripts = scripts;
    objects.vars = script.vars;
    objects.aliases = script.aliases;
    // M6 6e-8 (world-change.md rules 13, 14): a kept world's variables over
    // its own start values, before its objects' Init.
    let mut restored_gone: std::collections::BTreeSet<String> = gone_skipped.into_iter().map(|s| s.to_ascii_lowercase()).collect();
    let (
        arrival_music_stack,
        restored_world_items,
        restored_corpses,
        restored_collision_overrides,
        restored_custom_homes,
        restored_pushed_places,
        restored_accepts_overrides,
        restored_health,
        restored_bmp_swaps,
        restored_dither_overrides,
        restored_translucency,
        restored_gravity_overrides,
        restored_no_turn_overrides,
        restored_alarm_spoken,
        restored_must_flee,
    ) = match arrival {
        Some(a) => {
            for (n, v) in &a.kept_vars {
                objects.vars.set(n, v.clone());
            }
            for g in &a.gone {
                restored_gone.insert(g.to_ascii_lowercase());
            }
            (
                a.music_stack,
                a.world_items,
                a.corpses,
                a.collision_overrides,
                a.custom_homes,
                a.pushed_places,
                a.accepts_overrides,
                a.saved_health,
                a.bmp_swaps,
                a.dither_overrides,
                a.translucency_overrides,
                a.gravity_overrides,
                a.no_turn_overrides,
                a.alarm_spoken,
                a.must_flee,
            )
        }
        None => (
            None,
            None,
            Vec::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            std::collections::BTreeSet::new(),
            std::collections::BTreeSet::new(),
        ),
    };
    if let Some(stack) = arrival_music_stack {
        if let Some(m) = &mut objects.music {
            *m = kq8_core::music::Music::new(&m.object, &stack);
        }
    }
    objects.world_name = world.name.clone();
    objects.restored_world_items = restored_world_items;
    objects.restored_corpses = restored_corpses;
    objects.restored_gone = restored_gone;
    objects.restored_kept_names = kept_applied.into_iter().map(|s| s.to_ascii_lowercase()).collect();
    objects.restored_plain_hidden = restored_plain_hidden;
    objects.restored_dying = restored_dying;
    objects.restored_anm_files = restored_anm_files;
    objects.restored_collision_overrides = restored_collision_overrides;
    objects.restored_custom_homes = restored_custom_homes;
    objects.restored_pushed_places = restored_pushed_places;
    objects.restored_accepts_overrides = restored_accepts_overrides;
    objects.restored_health = restored_health;
    objects.restored_bmp_swaps = restored_bmp_swaps;
    objects.restored_dither_overrides = restored_dither_overrides;
    objects.restored_translucency = restored_translucency;
    objects.restored_gravity_overrides = restored_gravity_overrides;
    objects.restored_no_turn_overrides = restored_no_turn_overrides;
    objects.restored_alarm_spoken = restored_alarm_spoken;
    objects.restored_must_flee = restored_must_flee;
    objects.restored_came_in = restored_came_in;
    objects.items = items;
    objects.item_shapes = item_shapes;
    objects.item_lines = item_lines;
    objects.ground = Some(terrain.clone());
    objects.max_monsters = world_palette_name(world, "MaxMonsters").and_then(|v| v.parse().ok());
    objects.damage_timers = ["PoisonTime", "FastPoisonTime", "SwampTime"].iter().filter_map(|t| world_palette_name(world, t).map(|v| (format!("KQWorld::{t}"), v))).collect();
    objects.allow_shadows = allow_shadows;
    objects.allow_shadows_explicit = allow_shadows_explicit;
    objects
}

/// The item type list (`GAME/Kq/Invinfo.itl`, items.md rule 1) and each
/// type's click box: its shape in `GAME/patch/BOUNDS.KQ`, lower-cased as
/// for objects (M3 step 3e-3).
fn item_types(game: &GameDir, log: &mut Log) -> kq8_core::item::Items {
    let types = match game.find("GAME/Kq/Invinfo.itl").map(std::fs::read) {
        Some(Ok(bytes)) => {
            let (t, problems) = kq8_data::items::ItemTypes::parse(&bytes);
            for p in &problems {
                log.summary(format!("items: Invinfo.itl: {p}"));
            }
            t
        }
        _ => {
            log.summary("items: GAME/Kq/Invinfo.itl could not be read: no item types");
            Default::default()
        }
    };
    let table = match game.find("GAME/patch/BOUNDS.KQ").map(std::fs::read) {
        Some(Ok(bytes)) => kq8_data::bounds::BoundingBoxes::parse(&bytes).0,
        _ => Default::default(),
    };
    let boxes: Vec<(String, [f32; 3], [f32; 3])> = types
        .types
        .iter()
        .filter_map(|t| {
            let shape = t.shape.to_ascii_lowercase();
            table.lookup(&shape).map(|e| (shape, e.min, e.max))
        })
        .collect();
    log.summary(format!("items: {} item types, {} with a click box", types.types.len(), boxes.len()));
    kq8_core::item::Items::new(types, boxes)
}

/// Where a remembered object is drawn, so a `move` can change it.
#[derive(Clone, Copy)]
enum Drawn {
    Model(usize),
    Marker(usize),
    /// A door, chest or scripted object: its index in `doors`.
    Door(usize),
    Nothing,
}

/// A loaded object by name: its current place (after the ground rules)
/// and what was drawn for it.
struct Located {
    position: [f32; 3],
    angles: [f32; 3],
    drawn: Drawn,
}

/// Places objects one by one as the scripts load them, and keeps the
/// numbers for the log.
struct Placer<'a> {
    /// Objects that left this world on an earlier visit (M6 6e-8), lower
    /// case, and those skipped.
    gone: std::collections::BTreeSet<String>,
    gone_skipped: Vec<String>,
    /// A kept world's object states (K-2), and the names they were put on.
    kept_states: BTreeMap<String, kq8_core::world::KeptState>,
    kept_doors: BTreeMap<String, kq8_core::world::KeptDoorState>,
    kept_chests: BTreeMap<String, kq8_core::world::KeptChestState>,
    present_objects: Option<std::collections::BTreeSet<String>>,
    extra_item_kinds: Vec<String>,
    kept_applied: Vec<String>,
    restored_plain_hidden: Vec<(String, bool)>,
    restored_dying: Vec<(String, String, f32)>,
    restored_anm_files: Vec<(String, String)>,
    arrival_collision_overrides: BTreeMap<String, u32>,
    arrival_plain_hidden: BTreeMap<String, bool>,
    arrival_pushed_places: BTreeMap<String, kq8_core::collide::Placement>,
    arrival_alt_lightmaps: BTreeMap<String, bool>,
    /// Portals' own lists' movements for the Special state (M6 6e-7).
    portal_movements: Vec<(String, String)>,
    /// A world change (M6 6e-3): `conStart.cs` is not run.
    skip_con_start: bool,
    /// The loading meter's percent (M6 6e-4a).
    progress: Option<std::sync::Arc<std::sync::atomic::AtomicU32>>,
    game: &'a GameDir,
    world: &'a World,
    terrain: &'a kq8_data::Terrain,
    /// The world's map file (M6 6d-2).
    map: Option<MapFile>,
    log: &'a mut Log,
    palette_name: String,
    /// Every script of the world (lower case), to tell which name a file.
    all_scripts: Vec<(String, String)>,
    /// Buildings use KQWorld::interiorPalette (buildings.md); loaded on first use.
    interior_palette: Option<Result<[Rgb; 256], String>>,
    shapes: Vec<(String, Model)>,
    index_of: BTreeMap<String, Option<usize>>,
    placed: Vec<(kq8_data::objects::Placement, usize, bool)>,
    /// One for each entry of `placed`.
    collision: Vec<CollisionInfo>,
    markers: Vec<Marker>,
    connor: Option<(kq8_data::objects::Placement, ConnorAssets)>,
    attack_dist: Option<f32>,
    connor_stats: Option<(String, Option<String>)>,
    connor_immunities: u16,
    connor_fight: Option<kq8_core::fight::ConnorFight>,
    connor_inventory: (Vec<ConnorItem>, Vec<String>),
    connor_start: Vec<kq8_core::connor_start::StartLine>,
    object_stats: Vec<(String, String)>,
    monsters: Vec<kq8_core::world::Monster>,
    /// Characters prepared for a script's loadKQ (2026-10-22).
    dormant_monsters: Vec<kq8_core::world::Monster>,
    doors: Vec<DoorAssets>,
    door_animations: Vec<Animation>,
    door_animation_index: BTreeMap<String, usize>,
    emitters: Vec<EmitterAssets>,
    runtime_emitters: Vec<(String, EmitterAssets)>,
    emitter_templates: Vec<(String, String)>,
    catchers: Vec<(String, kq8_data::effects::CatcherSettings)>,
    traps: Vec<kq8_core::trap::TrapSettings>,
    river_controls: Vec<kq8_core::world::RiverControl>,
    hazers: Vec<kq8_core::hazer::Hazer>,
    swamp_tiles: Vec<kq8_core::swamp_tile::SwampTile>,
    has_lava_tiles: bool,
    object_launchers: Vec<kq8_core::fight::ObjectLauncher>,
    object_ouch_sounds: BTreeMap<String, String>,
    rusted_rivers: Vec<String>,
    conv_infos: Vec<kq8_data::conv_info::ConvInfo>,
    audibles: Vec<kq8_core::sound::Audible>,
    /// Files named by `loadKQ <file>` in the world's scripts, lower case
    /// (M3 3k-4).
    load_targets: std::collections::BTreeSet<String>,
    dormant: Vec<(String, String, Option<String>)>,
    reloadable_live: Vec<(String, String, Option<String>)>,
    dormant_traps: Vec<String>,
    trap_templates: Vec<(String, kq8_core::trap::TrapSettings)>,
    con_collision: Vec<String>,
    /// (file, index into `placed`) of each template (M5 5d-3).
    template_files: Vec<(String, usize)>,
    /// (file, index into `placed`): the first start-up placement of each
    /// file with no place of its own (F-6, `playing_templates`).
    used_no_place: Vec<(String, usize)>,
    music: Option<kq8_core::music::Music>,
    point_lights: Vec<(String, kq8_data::lights::PointLight)>,
    animators: Vec<(String, kq8_data::effects::AnimatorSettings)>,
    animated: Vec<AnimatedAssets>,
    object_animations: Vec<Animation>,
    object_animation_index: BTreeMap<String, Option<usize>>,
    object_palette: Option<Result<[Rgb; 256], String>>,
    /// Loaded objects by lower-case name (the last one loaded wins).
    located: BTreeMap<String, Located>,
    skipped: BTreeMap<String, usize>,
    unused_skipped: BTreeMap<String, usize>,
    by_class: BTreeMap<String, usize>,
    flag_values: BTreeMap<String, usize>,
    hidden_values: BTreeMap<String, usize>,
    missing_loc_counts: BTreeMap<String, usize>,
    /// `.kq` values that were `$variables`: replaced / unknown.
    kq_variables: BTreeMap<String, usize>,
    /// What happened to `move` lines.
    move_notes: BTreeMap<String, usize>,
    sections: usize,
    raised: usize,
    fell_back: usize,
    on_ground_marker: usize,
    ignored_numbers: usize,
    unused_placed: usize,
    several_positions: usize,
    /// Item types and the item objects made so far (3e-3).
    items: kq8_core::item::Items,
    /// Corpse shapes loaded (M5 5c-7).
    corpse_shapes: BTreeMap<String, usize>,
    /// The objects Clarity reveals (M5 5g-7).
    reveal_objects: Vec<String>,
    /// The world's portals (M6 6e-6).
    portals: Vec<kq8_data::magic_map::PortalKeys>,
    /// The portal files in GAME/Kq (M6 6e-6c).
    portal_files: Vec<(String, kq8_data::magic_map::PortalKeys)>,
    /// The shield's orbits (M5 5g-4).
    orbit: Vec<(kq8_data::characters::OrbitKeys, Option<usize>)>,
    /// The item types the fighters drop (M5 5c-8).
    drop_kinds: Vec<String>,
    /// The projectile files read (M5 5c-9).
    projectiles: BTreeMap<String, kq8_data::characters::ProjectileKeys>,
    /// `applyCombatLevel` is on (M5 5c-10, `fighting.md` rule 3).
    combat_apply: bool,
    /// Lines about items, for `items.log`.
    item_lines: Vec<String>,
    /// `GAME/Kq/Monstats.mtl`, read when a monster list is first loaded
    /// (characters.md rule 4).
    monster_types: Option<kq8_data::characters::MonsterTypes>,
    /// The monster-list line whose type file `place` is placing now.
    pending_line: Option<PendingLine>,
    /// K-1: placing a prototype for a script's `KQMonster::add` (hidden),
    /// and those prepared: prototype name, file (lower case), script.
    adding: bool,
    added: Vec<(String, String, Option<String>)>,
    /// Type files placed through the monster list (lower case): not
    /// shown again as unused objects.
    list_files: std::collections::BTreeSet<String>,
    /// Lines for `characters.log` written while loading.
    character_lines: Vec<String>,
    /// The world's shadow mask (`setShadowMask` in `Options.cs`, else
    /// 1), read when first needed (characters.md rule 36).
    shadow_world_mask: Option<u32>,
    /// World `allowShadows` state read from `world.cs`.
    allow_shadows: bool,
}

/// A monster-list line being placed (characters.md rule 4): the line, and
/// the values its `@` fields take from the type.
struct PendingLine {
    line: kq8_data::characters::MonsterLine,
    type_name: String,
    wander: kq8_data::characters::Wander,
    birth_delay: f32,
    from: String,
    /// Its type (for the `@` fields of the movement rules, M5 5a-1).
    kind: kq8_data::characters::MonsterType,
}

/// A character's `.anm` file, read: the list, and the bytes to attach.
struct LoadedAnm {
    list: kq8_data::characters::AnimList,
    bytes: Vec<u8>,
}

/// What the viewer and core need to know about a character (M4 4d-2,
/// characters.md), beyond what every animated object has.
#[derive(Debug, Clone)]
pub struct CharacterAssets {
    pub keys: kq8_data::characters::CharacterKeys,
    /// The name its box is looked up by first (rule 9): the monster
    /// list's type, else `monsterType`.
    pub box_type: Option<String>,
    /// Where it came from: its own file, or a monster-list line.
    pub from: String,
    /// May wander once active (M5): the list's movement field, else
    /// `wanders`.
    pub wanders: bool,
    /// Seconds before Wait (rule 12): the list's value, else the key's.
    pub birth_delay: f32,
    /// The list has `Birth` (and no `PreBirth`): not drawn, not solid
    /// until born (rule 16).
    pub unborn: bool,
    /// Its mouth textures (rule 25), if it has `lips=`.
    pub lips: Option<kq8_data::characters::Lips>,
    /// The skin swap (rule 4): the list's, else the keys'.
    pub skin: Option<(String, String)>,
    /// It casts a shadow (rule 36), as tested at load.
    pub casts_shadow: bool,
    /// What its movement rules use (`character-movement.md`; M5 5a-1).
    pub ai: kq8_data::characters::AiSettings,
    /// What it brings to the fight (`fighting.md` rule 2; M5 5c-1): only
    /// for a monster-list line.
    pub fight: Option<kq8_data::characters::FightSettings>,
    /// Loaded while `applyCombatLevel` was on (rule 3; M5 5c-10).
    pub combat_scaled: bool,
}

impl kq8_data::world_script::Host for Placer<'_> {
    fn load_progress(&mut self, percent: Option<f32>) {
        use std::sync::atomic::Ordering;
        if let Some(p) = &self.progress {
            // No number: one step on (rule 24).
            let now = p.load(Ordering::Relaxed);
            let next = percent.map_or(now + 1, |v| v.clamp(0.0, 100.0) as u32).min(100);
            p.store(next, Ordering::Relaxed);
        }
    }

    fn apply_combat_level(&mut self, on: bool, at: &str) {
        self.combat_apply = on;
        self.log.summary(format!("fight: {at}: applyCombatLevel {}: characters loaded from here on get the combat level (fighting.md rule 3)", u8::from(on)));
    }

    fn connor_line(&mut self, words: &[String], at: &str) -> bool {
        // `sendEvent <delay> <target> ...`: only those to Connor are kept.
        let for_connor = !words[0].eq_ignore_ascii_case("sendEvent") || words.get(2).is_some_and(|t| t.eq_ignore_ascii_case("Connor"));
        if for_connor {
            self.connor_start.push(kq8_core::connor_start::StartLine::Command { words: words.to_vec(), at: at.to_string() });
        }
        for_connor
    }

    fn read(&self, name: &str) -> Option<Vec<u8>> {
        let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
        if self.skip_con_start && base.eq_ignore_ascii_case("conStart.cs") {
            return None;
        }
        self.world.load(base).and_then(Result::ok).map(|(_, b)| b)
    }

    fn load(&mut self, load: &kq8_data::world_script::LoadKq, vars: &kq8_data::world_script::Vars) {
        self.place(load, None, false, vars);
    }

    fn locate(&self, name: &str) -> Option<([f32; 3], [f32; 3])> {
        self.located.get(&name.to_ascii_lowercase()).map(|l| (l.position, l.angles))
    }

    fn set_hidden(&mut self, name: &str, hidden: bool, at: &str) {
        // An item object (`KQObject::setHidden $NewInvItem 1`, Daventry's
        // `BirthdaySuit`): not drawn, can't be clicked.
        if let Some(i) = self.items.index(name) {
            self.items.objects[i].hidden = hidden;
            self.item_lines.push(format!("{at}: setHidden {name} {}", u8::from(hidden)));
            return;
        }
        self.hide(name, hidden, at);
    }

    /// `KQMonster::setMonUseGravity <name> 0|1` (`characters.md` rule 22;
    /// Dead City's `newWorld.cs` lines 68–70 for `BowGuys1`–`BowGuys3`).
    fn set_mon_use_gravity(&mut self, who: &str, on: bool, at: &str) {
        let mut found = false;
        for a in self.animated.iter_mut() {
            if self.placed[a.placed].0.name.eq_ignore_ascii_case(who) {
                if let Some(c) = a.character.as_mut() {
                    c.keys.gravity = on;
                    found = true;
                }
            }
        }
        let line = if found {
            format!("{at}: KQMonster::setMonUseGravity {who} {}: gravity {}", u8::from(on), if on { "on" } else { "off" })
        } else {
            format!("{at}: KQMonster::setMonUseGravity {who} {}: no character by that name", u8::from(on))
        };
        self.character_lines.push(line.clone());
        self.log.detail(line);
    }

    /// Items made and changed by the start-up scripts (items.md rule 9;
    /// `objects.md` Q17 rule 2 for z -1 / -2).
    fn item_command(&mut self, words: &[String], at: &str) -> Option<String> {
        use kq8_data::terrain::Level;
        use kq8_core::item::{read_make, Place};
        let command = words[0].to_ascii_lowercase();
        if command == "kqmonster::inventory" || command == "give" {
            let m = match read_make(words) {
                Ok(m) => m,
                Err(e) => {
                    self.item_lines.push(format!("{at}: {e}; nothing made"));
                    return None;
                }
            };
            let place = match m.position.filter(|_| m.in_world()) {
                Some(mut p) => {
                    if p[2] == -1.0 || p[2] == -2.0 {
                        let level = if p[2] == -1.0 { Level::Floor } else { Level::Surface };
                        match self.terrain.ground_at(level, p[0], p[1]) {
                            Some(g) => p[2] = g.height,
                            None => self.item_lines.push(format!("{at}: z {} outside the ground; kept", p[2])),
                        }
                    }
                    Place::World { position: p, angles: m.angles }
                }
                None => Place::Carried(m.who.clone()),
            };
            return match self.items.make(&m.kind, m.quantity, place) {
                Ok(o) => {
                    let name = o.name.clone();
                    if o.carried_by("Connor") {
                        self.connor_start.push(kq8_core::connor_start::StartLine::Item { name: name.clone(), at: at.to_string() });
                    }
                    self.item_lines.push(format!("{at}: made {}; NewInvItem = {name}", self.items.describe(&name)));
                    Some(name)
                }
                Err(e) => {
                    self.item_lines.push(format!("{at}: ERROR {}: {e}; nothing made", words.join(" ")));
                    None
                }
            };
        }
        // `KQObject::setScript` / `setDontLook <name> <value>`.
        let (Some(name), Some(value)) = (words.get(1), words.get(2)) else {
            self.item_lines.push(format!("{at}: usage: '{}'", words.join(" ")));
            return None;
        };
        let Some(i) = self.items.index(name) else {
            if command == "kqobject::setscript" {
                return self.set_character_script(name, value, words, at);
            }
            self.item_lines.push(format!("{at}: {}: not an item; not run at load", words.join(" ")));
            return None;
        };
        let o = &mut self.items.objects[i];
        if command == "kqobject::setscript" {
            o.script = (!value.eq_ignore_ascii_case("none")).then(|| value.clone());
        } else {
            o.do_not_point_at = value.parse::<f64>() != Ok(0.0);
        }
        self.item_lines.push(format!("{at}: {}", words.join(" ")));
        None
    }

    /// `move <who> <flags> x y z [rx ry rz]` (objects.md Q20 d).
    fn move_object(&mut self, m: &kq8_data::world_script::Move) {
        let at = format!("{} line {}", m.from, m.line);
        let note = |placer: &mut Self, what: &str, detail: String| {
            *placer.move_notes.entry(what.to_string()).or_default() += 1;
            placer.log.detail(format!("move {} ({at}): {what}{detail}", m.who));
        };
        let Some(l) = self.located.get(&m.who.to_ascii_lowercase()) else {
            note(self, "object not loaded, not moved", String::new());
            return;
        };
        if m.flags > 3 {
            note(self, "unknown flags, not moved", format!(" (flags {})", m.flags));
            return;
        }
        let (relative_position, relative_turn) = (m.flags & 1 != 0, m.flags & 2 != 0);
        let (old_position, old_angles, drawn) = (l.position, l.angles, l.drawn);
        let position = if relative_position {
            if old_angles != [0.0; 3] {
                // Along the world axes, not the object's own (objects.md Q21).
                note(self, "relative move of a turned object (along the world axes, Q21)", String::new());
            }
            [old_position[0] + m.position[0], old_position[1] + m.position[1], old_position[2] + m.position[2]]
        } else {
            if m.position[2] == -1.0 || m.position[2] == -2.0 {
                // Whether `move` puts -1/-2 on the ground is not traced (Q17 correction).
                note(self, "absolute z of -1/-2 kept as written (not traced)", String::new());
            }
            m.position
        };
        let angles = if !relative_turn {
            m.turn
        } else if m.turn == [0.0; 3] {
            old_angles
        } else if old_angles[..2] == [0.0; 2] && m.turn[..2] == [0.0; 2] {
            // Two turns about the same (vertical) axis add up, whatever the
            // order: the only case applied.
            note(self, "relative turn about Z added", format!(" {:?}", m.turn));
            [0.0, 0.0, old_angles[2] + m.turn[2]]
        } else {
            // How turns add up is not traced.
            note(self, "relative turn not applied (not traced)", format!(" {:?}", m.turn));
            old_angles
        };
        note(
            self,
            "moved",
            format!(
                ": flags {} from ({:.0}, {:.0}, {:.0}) to ({:.0}, {:.0}, {:.0}), angles {:?}",
                m.flags, old_position[0], old_position[1], old_position[2], position[0], position[1], position[2], angles
            ),
        );
        if let Some(l) = self.located.get_mut(&m.who.to_ascii_lowercase()) {
            l.position = position;
            l.angles = angles;
        }
        match drawn {
            Drawn::Model(i) => {
                self.placed[i].0.position = position;
                self.placed[i].0.angles = angles;
            }
            Drawn::Marker(i) => {
                self.markers[i].position = position;
                if self.markers[i].rotated {
                    self.markers[i].angles = angles;
                }
            }
            Drawn::Door(i) => {
                self.doors[i].placement.position = position;
                self.doors[i].placement.angles = angles;
            }
            Drawn::Nothing => {}
        }
    }
}

/// F-6: after the start-up run, a file the start-up scripts loaded with
/// no place of its own, and that a script run while playing loads too,
/// gets its first placement as a template (M5 5d-3), so the copy can be
/// made (`azrieltp.cs`'s torches and flames, placed at the start by
/// `permwrld.cs`). Files only the start-up scripts load are left alone.
fn playing_templates(placer: &mut Placer, start_up: &[kq8_data::world_script::LoadKq]) {
    let start_up_scripts: std::collections::BTreeSet<String> = start_up.iter().map(|l| l.from.to_ascii_lowercase()).collect();
    let playing: std::collections::BTreeSet<String> = placer
        .all_scripts
        .iter()
        .filter(|(n, _)| !start_up_scripts.contains(&n.to_ascii_lowercase()))
        .flat_map(|(_, t)| t.lines())
        .filter_map(|l| {
            let mut w = l.split('#').next().unwrap_or("").split_whitespace();
            (w.next() == Some("loadkq")).then(|| w.next()).flatten().map(|f| f.rsplit(['/', '\\']).next().unwrap_or(f).to_string())
        })
        .collect();
    for (file, k) in std::mem::take(&mut placer.used_no_place) {
        if !playing.contains(&file) || placer.template_files.iter().any(|(f, _)| *f == file) {
            continue;
        }
        let name = placer.placed[k].0.name.clone();
        placer.template_files.push((file.clone(), k));
        placer.log.summary(format!("template {file}[{name}]: loaded at the start and loaded again while playing: its first placement kept as the template (F-6)"));
    }
}

/// One item of Connor's start inventory (M4 4c-2).
#[derive(Debug, Clone)]
pub struct ConnorItem {
    /// Its section name, which becomes the item object's name.
    pub name: String,
    pub kind: String,
    pub quantity: i64,
    pub user_id: i64,
}

/// `inventory=<section>` of Connor's section, that section's `numItems`
/// and `ItemName<k>`, each naming a `KQInventoryItem` section with
/// `itemType`, `quantity` and `userId` (`inventory.md` rule 4; read from
/// the data).
fn connor_inventory(file: &[kq8_data::kq_text::Section], connor: &kq8_data::kq_text::Section) -> (Vec<ConnorItem>, Vec<String>) {
    let mut problems = Vec::new();
    let find = |name: &str| file.iter().find(|s| s.name.eq_ignore_ascii_case(name));
    let Some(list) = connor.get("inventory").map(str::trim) else { return (Vec::new(), vec!["no inventory= key".into()]) };
    let Some(list) = find(list) else { return (Vec::new(), vec![format!("no section [{list}]")]) };
    let n = list.number("numItems").and_then(Result::ok).unwrap_or(0.0) as usize;
    let mut items = Vec::new();
    for k in 0..n {
        let Some(name) = list.get(&format!("ItemName{k}")).map(str::trim) else {
            problems.push(format!("[{}] has no ItemName{k}", list.name));
            continue;
        };
        let Some(s) = find(name) else {
            problems.push(format!("no section [{name}]"));
            continue;
        };
        let Some(kind) = s.get("itemType").map(str::trim) else {
            problems.push(format!("[{name}] has no itemType"));
            continue;
        };
        let num = |key: &str, default: i64| s.number(key).and_then(Result::ok).map_or(default, |v| v as i64);
        items.push(ConnorItem { name: name.to_string(), kind: kind.to_string(), quantity: num("quantity", 1), user_id: num("userId", -1) });
    }
    (items, problems)
}

impl Placer<'_> {
    /// Preloads `.kqs`, `.dts` and `.anm` targets named by `loadAnim` across
    /// world and `GAME/Kq` scripts as animated templates so `Request::Spawn`
    /// draws them dynamically (`script-commands.md` rule 11).
    fn prepare_load_anims(&mut self) {
        let mut targets: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        let scan_text = |text: &str, out: &mut std::collections::BTreeSet<String>| {
            for raw in text.lines() {
                let clean = raw.split('#').next().unwrap_or("");
                for stmt in clean.split(';') {
                    let mut w = stmt.split_whitespace();
                    let Some(cmd) = w.next() else { continue };
                    if !cmd.eq_ignore_ascii_case("loadanim") {
                        continue;
                    }
                    let Some(_name) = w.next() else { continue };
                    let Some(file) = w.next() else { continue };
                    let file = file.trim_matches(|c| c == '"' || c == '\'');
                    if file.starts_with('$') {
                        continue;
                    }
                    let base = file.rsplit(['/', '\\']).next().unwrap_or(file).to_ascii_lowercase();
                    if base.ends_with(".kqs") || base.ends_with(".dts") || base.ends_with(".anm") {
                        out.insert(base);
                    }
                }
            }
        };
        for (_, text) in &self.all_scripts {
            scan_text(text, &mut targets);
        }
        if let Some(dir) = self.game.find("GAME/Kq") {
            let paths: Vec<_> = std::fs::read_dir(dir).map(|d| d.filter_map(|e| e.ok()).map(|e| e.path()).collect()).unwrap_or_default();
            for p in paths {
                if p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("cs")) {
                    if let Ok(bytes) = std::fs::read(&p) {
                        let text: String = bytes.iter().map(|&b| b as char).collect();
                        scan_text(&text, &mut targets);
                    }
                }
            }
        }
        if !self.swamp_tiles.is_empty() {
            targets.insert(kq8_core::swamp_tile::GAS_FILE.into());
        }
        if self.animated.iter().any(|a| a.character.as_ref().is_some_and(|c| c.keys.class == kq8_data::characters::Class::DragonHead)) {
            targets.insert(kq8_core::dragon::DRAGON_CUT_LEFT.into());
            targets.insert(kq8_core::dragon::DRAGON_CUT_RIGHT.into());
        }
        let mut loaded = Vec::new();
        for key in targets {
            if self.template_files.iter().any(|(f, _)| *f == key) {
                continue;
            }
            let (movements, shape_name): (Vec<(String, kq8_data::objects::CurrentLoop, usize)>, String) = if key.ends_with(".anm") {
                let Ok(list) = self.read_anm(&key) else { continue };
                let file = kq8_data::kq_text::parse(&list.bytes);
                let head = kq8_data::kq_text::Section { name: "loadAnim".into(), entries: vec![("animLoops".into(), list.list.name.clone())] };
                let Ok(Some(listed)) = kq8_data::objects::movement_loops(&file, &head) else { continue };
                let mut movements = Vec::new();
                for (mname, l) in listed {
                    if let Some(idx) = self.movement_animation("loadAnim", &mname, &l, None) {
                        movements.push((mname, l, idx));
                    }
                }
                let Some(shape_name) = movements.first().map(|(_, l, _)| l.shape.clone()) else { continue };
                (movements, shape_name)
            } else {
                if find_model(self.game, self.world, &key).is_err() {
                    continue;
                }
                let stem = key.strip_suffix(".kqs").or_else(|| key.strip_suffix(".dts")).unwrap_or(&key);
                let cl = kq8_data::objects::CurrentLoop {
                    movement: 0,
                    fell_back: false,
                    shape: key.clone(),
                    sequence: stem.to_string(),
                    start: 0.0,
                    speed: 1.0,
                    repeat: false,
                    unknown: 0,
                    transitions: Vec::new(),
                    transition_problems: Vec::new(),
                    cues: Vec::new(),
                    cue_problems: Vec::new(),
                };
                let Some(anim_idx) = self.movement_animation("loadAnim", kq8_core::named_anim::STOP_NAME, &cl, None) else { continue };
                (vec![(kq8_core::named_anim::STOP_NAME.to_string(), cl, anim_idx)], key.clone())
            };
            let model_key = shape_name.to_ascii_lowercase();
            let slot = match self.index_of.get(&model_key) {
                Some(&slot) => slot,
                None => {
                    let s = self.load_shape(&shape_name, None, None, None, false);
                    self.index_of.insert(model_key, s);
                    s
                }
            };
            let Some(shape_idx) = slot else { continue };
            let placed_idx = self.placed.len();
            let mut p = kq8_data::objects::Placement::from_section(&kq8_data::kq_text::Section { name: format!("__loadanim_{key}"), ..Default::default() });
            p.class = Some("KQAnimOnce".into());
            p.shape = Some(shape_name.clone());
            p.hidden = true;
            self.placed.push((p, shape_idx, true));
            self.collision.push(CollisionInfo {
                shape: shape_name,
                collider_type: kq8_core::collide::DEFAULT_TYPE,
                collider_mask: 0,
                script: None,
                accepts_inventory: None,
                accept_all_items: false,
                too_far_away_action: 0,
                do_not_point_at: false,
                footsound_type: None,
                ball_stack: false,
                character_box: None,
                gravity: None,
            });
            self.animated.push(AnimatedAssets {
                placed: placed_idx,
                movements,
                current: 0,
                anim_names: (None, None),
                anim_pos: None,
                random: false,
                script: None,
                once: true,
                boulder: false,
                lava_tile: false,
                push_tile: None,
                initially_hidden: false,
                lip_looks: Vec::new(),
                character: None,
            });
            self.template_files.push((key.clone(), placed_idx));
            loaded.push(key);
        }
        if !loaded.is_empty() {
            self.log.summary(format!("loadAnim templates: {} preloaded: {loaded:?}", loaded.len()));
        }
    }

    /// `KQObject::setScript <name> <file>` in a start-up script
    /// (Daventry's `newWorld.cs`: "sprigan by knights tomb is in
    /// monsters.kq but needs a special cs file"; Swamp's `newWorld.cs`:
    /// `tile02..tile54` `fiensafe.cs`): any character, animated object,
    /// placed object collider/clickable, door, or trap placed so far
    /// under that name runs `<file>` from now on (`none` removes it).
    /// **From the data**, no behaviour note (Q154).
    fn set_character_script(&mut self, name: &str, value: &str, words: &[String], at: &str) -> Option<String> {
        let script = (!value.eq_ignore_ascii_case("none")).then(|| value.to_string());
        let mut found = false;
        let mut char_found = false;
        for m in self.monsters.iter_mut().filter(|m| m.name.eq_ignore_ascii_case(name)) {
            m.script = script.clone();
            found = true;
            char_found = true;
        }
        for a in self.animated.iter_mut().filter(|a| self.placed[a.placed].0.name.eq_ignore_ascii_case(name)) {
            a.script = script.clone();
            found = true;
            char_found = true;
        }
        for (i, (p, _, _)) in self.placed.iter().enumerate() {
            if p.name.eq_ignore_ascii_case(name) {
                if let Some(info) = self.collision.get_mut(i) {
                    info.script = script.clone();
                }
                found = true;
            }
        }
        for d in self.doors.iter_mut().filter(|d| d.placement.name.eq_ignore_ascii_case(name)) {
            d.script = script.clone();
            found = true;
        }
        for t in self.traps.iter_mut().filter(|t| t.name.eq_ignore_ascii_case(name)) {
            t.script = script.clone();
            found = true;
        }
        let line = if found { format!("{at}: {}: script now {script:?}", words.join(" ")) } else { format!("{at}: {}: no object by that name; not run at load", words.join(" ")) };
        self.item_lines.push(line.clone());
        if char_found {
            self.character_lines.push(line);
        }
        None
    }

    /// A shape drawn where the game puts it (a corpse, a bolt; `fighting.md`
    /// rules 32, 36), loaded once into `corpse_shapes`.
    fn load_corpse_shape(&mut self, shape: &str, who: &str) {
        let key = shape.to_ascii_lowercase();
        if self.corpse_shapes.contains_key(&key) {
            return;
        }
        let slot = match self.index_of.get(&key) {
            Some(slot) => *slot,
            None => {
                let slot = self.load_shape(shape, None, None, None, false);
                self.index_of.insert(key.clone(), slot);
                slot
            }
        };
        match slot {
            Some(i) => {
                self.corpse_shapes.insert(key, i);
            }
            None => self.character_lines.push(format!("[{who}]: shape {shape} could not be loaded")),
        }
    }

    /// A projectile file (`fighting.md` rule 36; `ranged-weapons.md` rules
    /// 26, 29), read once: its keys, and its shape's `BOUNDS.KQ` box.
    /// Returns its shape's name. `who`: for the log.
    fn load_projectile(&mut self, file: &str, who: &str) -> Option<String> {
        let key = file.to_ascii_lowercase();
        if !self.projectiles.contains_key(&key) {
            let keys = match self.world.load(file) {
                Some(Ok((_, b))) => kq8_data::kq_text::parse(&b).first().and_then(kq8_data::characters::ProjectileKeys::from_section),
                _ => None,
            };
            match keys {
                Some(mut k) => {
                    let table = self.game.find("GAME/patch/BOUNDS.KQ").and_then(|p| std::fs::read(p).ok()).map(|b| kq8_data::bounds::BoundingBoxes::parse(&b).0);
                    k.bounds = k.shape.as_ref().and_then(|s| table.as_ref()?.lookup(&s.to_ascii_lowercase())).map(|e| (e.min, e.max));
                    if let Some(w) = &k.weep {
                        if let Some(f) = &w.suck_file {
                            self.load_targets.insert(f.to_ascii_lowercase());
                        }
                        if let Some(f) = &w.suck_end {
                            self.load_targets.insert(f.to_ascii_lowercase());
                        }
                    }
                    if let Some(em) = &k.emitter {
                        self.load_runtime_emitter(em);
                    }
                    self.character_lines.push(format!(
                        "[{who}]: shoots {file}: shape {:?} (box {:?}), speed {}, range {}, mask 0x{:X}, weaponType {:?}, part {:?}, emitter {:?} (ranged-weapons.md rule 26){}{}",
                        k.shape,
                        k.bounds,
                        k.speed,
                        k.max_distance,
                        k.collider_mask,
                        k.weapon_type,
                        k.mesh_name,
                        k.emitter,
                        if k.hammer { format!("; KQHammer: modifier {}, minDamage {}, maxDamage {} (azriel-hammer.md rule 6)", k.modifier, k.min_damage, k.max_damage) } else { String::new() },
                        k.weep.as_ref().map_or(String::new(), |w| format!("; KQWeepBolt: duration {}s, suck {:?}/{:?}, sound {:?}, anims {:?}/{:?}/{:?}, offsets {}/{}", w.duration, w.suck_file, w.suck_end, w.suck_sound, w.fire_anim, w.hurt_anim, w.done_anim, w.shoot_offset, w.hit_offset))
                    ));
                    self.projectiles.insert(key.clone(), k);
                }
                None => self.character_lines.push(format!("[{who}]: projectile file {file} not found or not a KQProjectile / KQHammer / KQWeepBolt")),
            }
        }
        self.projectiles.get(&key).filter(|k| k.weep.is_none()).and_then(|k| k.shape.clone())
    }

    /// Connor (M2 steps 2a, 2b; docs/DESIGN.md): the world script loads
    /// `connor.kq`, which is not in the world archives but in
    /// `GAME/Kq/Connor.kq` (connor-physics.md "Data used"). Placed by the
    /// script line with the usual ground rules. His movements come from
    /// `GAME/Kq/Conner.anm` (connor-movement.md), coloured with
    /// `KQWorld::connorPalette`; his keys from `MASK/Connor.sae`.
    fn place_connor(&mut self, load: &kq8_data::world_script::LoadKq) {
        use kq8_data::kq_text;
        let at = format!("{} line {}", load.from, load.line);
        let read = |rel: &str| -> Result<Vec<u8>, String> {
            let path = self.game.find(rel).ok_or(format!("{rel} not found in the game folder"))?;
            std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))
        };
        let result = (|| -> Result<(kq8_data::objects::Placement, ConnorAssets), String> {
            let file = kq_text::parse(&read("GAME/Kq/Connor.kq")?);
            let section = file.first().ok_or("GAME/Kq/Connor.kq has no section")?;
            let mut p = kq8_data::objects::Placement::from_load(section, load);
            self.attack_dist = section.number("attackDist").and_then(Result::ok).map(|v| v as f32);
            self.connor_stats = section.get("stats").map(|s| (s.to_string(), section.get("level").map(str::to_string)));
            self.connor_immunities = section.number("immunities").and_then(Result::ok).map_or(0, |v| (v.trunc() as i64) as u16);
            // fighting.md rules 24, 39-41 (M5 5c-4): his ouch sound, the big
            // swing's factors, the hand weapons' movement lists.
            let num = |k: &str, d: f32| section.number(k).and_then(Result::ok).map_or(d, |v| v as f32);
            let lists = |key: &str| -> Vec<(String, String)> {
                section
                    .get(key)
                    .and_then(|n| file.iter().find(|s| s.name.eq_ignore_ascii_case(n.trim())))
                    .map(|s| {
                        s.entries
                            .iter()
                            .filter(|(k, _)| k.to_ascii_lowercase().starts_with("animlist") && k.len() > "animlist".len())
                            .filter_map(|(_, v)| {
                                let mut w = v.split_whitespace();
                                Some((w.next()?.to_string(), w.next()?.to_string()))
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            };
            let short_lists = lists("ShortAnimList");
            // ranged-weapons.md rules 10, 17, 21 (M5 5f-4): the ranged
            // weapons' lists, the shoot offsets by item, the start values.
            let long_lists = lists("LongAnimList");
            // FP-3 (first-person.md 3.1, 5.4): first-person anim lists.
            let fp_list = lists("FpAnimList").into_iter().next().map(|(_, f)| f);
            let short_fp_lists = lists("ShortFpAnimList");
            let long_fp_lists = lists("LongFpAnimList");
            let mut fp_sets: Vec<String> = Vec::new();
            for f in fp_list.iter().chain(short_fp_lists.iter().map(|(_, f)| f)).chain(long_fp_lists.iter().map(|(_, f)| f)) {
                if !fp_sets.iter().any(|s| s.eq_ignore_ascii_case(f)) {
                    fp_sets.push(f.clone());
                }
            }
            let shoot_offsets: Vec<(String, [f32; 3])> = section
                .entries
                .iter()
                .filter(|(k, _)| k.to_ascii_lowercase().starts_with("shootoffsets"))
                .filter_map(|(_, v)| {
                    let w: Vec<&str> = v.split_whitespace().collect();
                    let n = |k: usize| w.get(k).and_then(|x| x.parse::<f32>().ok());
                    Some((w.first()?.to_string(), [n(1)?, n(2)?, n(3)?]))
                })
                .collect();
            let start_offset = [num("shootOffsetX", 0.0), num("shootOffsetY", 0.0), num("shootOffsetZ", 0.0)];
            let start_projectile = section.get("projectileFile").map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
            self.log.summary(format!(
                "connor: ranged (ranged-weapons.md rules 10, 17, 21): {} lists ({}); {} shoot offsets; start projectile {start_projectile:?}, offset {start_offset:?}",
                long_lists.len(),
                long_lists.iter().map(|(w, a)| format!("{w} {a}")).collect::<Vec<_>>().join(", "),
                shoot_offsets.len()
            ));
            self.log.summary(format!(
                "connor: first-person lists (FP-3): base={fp_list:?}, {} short, {} long ({} unique lazy .anm sets: {fp_sets:?})",
                short_fp_lists.len(),
                long_fp_lists.len(),
                fp_sets.len(),
            ));
            self.connor_fight = Some(kq8_core::fight::ConnorFight {
                ouch_sound: section.get("ouchSound").map_or(kq8_core::fight::DEFAULT_OUCH.to_string(), |s| s.trim().to_string()),
                min_damage_factor: num("minDamageFactor", 1.0),
                max_damage_factor: num("maxDamageFactor", 1.0),
                fp_list,
                short_lists,
                short_fp_lists,
                long_lists,
                long_fp_lists,
                shoot_offsets,
                start_projectile,
                start_offset,
            });
            self.connor_inventory = connor_inventory(&file, section);
            let (terrain, [x, y, _]) = (&self.terrain, p.position);
            p.position = p.grounded_position(|level| terrain.ground_at(level, x, y).map(|g| g.height));
            let (keys, problems) = kq8_data::action_map::parse(&read("Connor.sae")?);
            for pr in &problems {
                self.log.summary(format!("connor: Connor.sae: {pr}"));
            }
            let anm = kq_text::parse(&read("GAME/Kq/Conner.anm")?);
            let list = anm.first().map(|s| s.name.clone()).ok_or("Conner.anm has no section")?;
            let palette_name = world_palette_name(self.world, "connorPalette").unwrap_or_else(|| format!("{}.ppl", self.world.name));
            self.log.quiet = true;
            let palette = load_palette(self.world, Some(&palette_name), self.game, self.log);
            self.log.quiet = false;
            let palette = palette?;
            let (camera_keys, problems) = kq8_data::action_map::parse(&read("Camera.sae")?);
            for pr in &problems {
                self.log.summary(format!("connor: Camera.sae: {pr}"));
            }
            let collision_box = match self.game.find("GAME/patch/BOUNDS.KQ").map(std::fs::read) {
                Some(Ok(bytes)) => {
                    let (table, _) = kq8_data::bounds::BoundingBoxes::parse(&bytes);
                    let found: Vec<_> = table.find_all("Connor").collect();
                    if found.len() != 1 {
                        self.log.summary(format!("connor: BOUNDS.KQ has {} entries called Connor; using the first", found.len()));
                    }
                    found.first().map(|e| (e.min, e.max))
                }
                _ => None,
            };
            match collision_box {
                Some((min, max)) => self.log.summary(format!("connor: collision box from BOUNDS.KQ: {min:?} .. {max:?}")),
                None => self.log.summary("connor: no Connor entry read from GAME/patch/BOUNDS.KQ; the mover's built-in copy is used"),
            }
            // His mouth (M4 4a-6, talking.md rule 18): `baseLip`, and
            // `lip0`..`lip7` of the section `lips=` names.
            let lip_names = section.get("baseLip").zip(section.get("lips")).and_then(|(base, list)| {
                let s = file.iter().find(|s| s.name.eq_ignore_ascii_case(list.trim()))?;
                Some((base.trim().to_string(), (0..8).map(|n| s.get(&format!("lip{n}")).map(|v| v.trim().to_string())).collect::<Vec<_>>()))
            });
            let lips = lip_names.map(|(base, names)| {
                self.log.summary(format!("connor: mouth: baseLip {base}, lips {names:?} (talking.md rule 18)"));
                self.log.quiet = true;
                let looks = names.iter().map(|n| n.as_ref().map(|n| load_texture(self.world, self.game, n, &palette, self.log))).collect();
                self.log.quiet = false;
                (base, looks)
            });
            if lips.is_none() {
                self.log.summary("connor: Connor.kq gives no baseLip / lips: his mouth won't move");
            }
            // potions.md rules 25, 30 (M5 5g-5): his skin and face lists.
            let list_of = |key: &str| section.get(key).and_then(|n| file.iter().find(|s| s.name.eq_ignore_ascii_case(n.trim()))).and_then(kq8_data::characters::SkinList::from_section).unwrap_or_default();
            let mut potion_looks = PotionLooks { skins: list_of("skinList"), fp_skins: list_of("skinList_firstperson"), faces: list_of("lipsList"), ..Default::default() };
            self.log.quiet = true;
            potion_looks.body_skin = potion_looks.skins.exact(0).map(str::to_string);
            if let Some(iron) = potion_looks.skins.bit_of("INVITEM_Strength").and_then(|b| potion_looks.skins.exact(b)).map(str::to_string) {
                let look = load_texture(self.world, self.game, &iron, &palette, self.log);
                potion_looks.iron = Some((iron, look));
            }
            // H-1: every other entry's picture, for the armour he wears.
            let mut skins: Vec<String> = potion_looks.skins.entries.iter().map(|(n, _)| n.to_ascii_lowercase()).collect();
            skins.sort();
            skins.dedup();
            let known = |n: &String| potion_looks.body_skin.as_ref().is_some_and(|b| b.eq_ignore_ascii_case(n)) || potion_looks.iron.as_ref().is_some_and(|(i, _)| i.eq_ignore_ascii_case(n));
            for name in skins.into_iter().filter(|n| !known(n)) {
                if self.world.load(&name).is_some() {
                    let look = load_texture(self.world, self.game, &name, &palette, self.log);
                    if matches!(look, Look::Texture { .. }) {
                        potion_looks.armour.push((name, look));
                    }
                }
            }
            // FP-3: first-person arm skins (`ConnerFpSkinList`, `armcon*.bmp`).
            potion_looks.fp_body_skin = potion_looks.fp_skins.exact(0).map(str::to_string);
            if let Some(iron) = potion_looks.fp_skins.bit_of("INVITEM_Strength").and_then(|b| potion_looks.fp_skins.exact(b)).map(str::to_string) {
                if self.world.load(&iron).is_some() {
                    let look = load_texture(self.world, self.game, &iron, &palette, self.log);
                    if matches!(look, Look::Texture { .. }) {
                        potion_looks.fp_iron = Some((iron, look));
                    }
                }
            }
            let mut fp_skin_names: Vec<String> = potion_looks.fp_skins.entries.iter().map(|(n, _)| n.to_ascii_lowercase()).collect();
            fp_skin_names.sort();
            fp_skin_names.dedup();
            let fp_known = |n: &String| potion_looks.fp_body_skin.as_ref().is_some_and(|b| b.eq_ignore_ascii_case(n)) || potion_looks.fp_iron.as_ref().is_some_and(|(i, _)| i.eq_ignore_ascii_case(n));
            for name in fp_skin_names.into_iter().filter(|n| !fp_known(n)) {
                if self.world.load(&name).is_some() {
                    let look = load_texture(self.world, self.game, &name, &palette, self.log);
                    if matches!(look, Look::Texture { .. }) {
                        potion_looks.fp_armour.push((name, look));
                    }
                }
            }
            let mut names: Vec<String> = potion_looks.faces.entries.iter().map(|(n, _)| n.to_ascii_lowercase()).collect();
            names.sort();
            names.dedup();
            for name in names {
                // Only this world's pictures (some sets exist in no world).
                let set = (0..8)
                    .map(|n| format!("{name}{n}.bmp"))
                    .map(|f| self.world.load(&f).is_some().then(|| load_texture(self.world, self.game, &f, &palette, self.log)).filter(|l| matches!(l, Look::Texture { .. })))
                    .collect();
                potion_looks.face_sets.push((name, set));
            }
            self.log.quiet = false;
            self.log.summary(format!(
                "connor: skin list {} entries, body skin {:?}, Strength skin {:?}, {} armour skins in this world (H-1); fp skin list {} entries, fp body {:?}, fp Strength {:?}, {} fp armour skins in this world (FP-3); face list {} entries, face sets {:?} (pictures found: {:?}) (potions.md rules 25, 30)",
                potion_looks.skins.entries.len(),
                potion_looks.body_skin,
                potion_looks.iron.as_ref().map(|(n, l)| (n.clone(), matches!(l, Look::Texture { .. }))),
                potion_looks.armour.len(),
                potion_looks.fp_skins.entries.len(),
                potion_looks.fp_body_skin,
                potion_looks.fp_iron.as_ref().map(|(n, l)| (n.clone(), matches!(l, Look::Texture { .. }))),
                potion_looks.fp_armour.len(),
                potion_looks.faces.entries.len(),
                potion_looks.face_sets.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>(),
                potion_looks.face_sets.iter().map(|(_, s)| s.iter().filter(|l| l.is_some()).count()).collect::<Vec<_>>()
            ));
            let lip_base = lips.as_ref().map(|(b, _)| b.clone());
            let mut assets =
                ConnorAssets { movements: Vec::new(), animations: Vec::new(), keys, camera_keys, collision_box, lips, potion_looks, late: None };
            let mut index_of: BTreeMap<String, usize> = BTreeMap::new();
            // His own set (Conner.anm), then each hand weapon's (M5 5c fix:
            // **stand-in**, see `weapon_sets`), loaded as `<file>/<name>`.
            let mut sets = vec![(anm.clone(), list.to_string(), None)];
            let (weapons, late) = self.weapon_sets();
            sets.extend(weapons);
            self.log.summary(format!("connor: weapon sets not loaded now, loaded when the weapon is given (M6 6c-2): {:?}", late.iter().map(|(_, f)| f.clone()).collect::<Vec<_>>()));
            assets.late = Some(LateSets { game: self.game.clone(), world: self.world.name.clone(), palette, lip_base, sets: late, fp_sets });
            for (sections, set_list, file) in &sets {
                connor_set(self.game, self.world, &palette, self.log, sections, set_list, file.as_deref(), &mut assets.movements, &mut assets.animations, &mut index_of)?;
            }
            self.special_movements(&anm, &list, &palette, &mut assets, &mut index_of);
            // potions.md rule 29 (M5 5g-6): the `I_` versions of his
            // textures that this world has (the first two letters replaced).
            let mut names: Vec<String> = assets.animations.iter().flat_map(|a| a.looks.iter()).filter_map(|(_, l, _)| match l {
                Look::Texture { name, .. } => Some(name.rsplit(['/', '\\']).next().unwrap_or(name).to_ascii_lowercase()),
                _ => None,
            }).collect();
            names.sort();
            names.dedup();
            for name in names {
                let Some(ghost) = name.get(2..).map(|rest| format!("i_{rest}")) else { continue };
                if let Some(look) = load_ghost_texture(self.world, &ghost, &palette) {
                    assets.potion_looks.ghosts.push((name, look));
                }
            }
            self.log.summary(format!("connor: I_ textures for Invisible: {:?} (potions.md rule 29)", assets.potion_looks.ghosts.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>()));
            self.log.summary(format!("connor: palette {palette_name}; {} key bindings from Connor.sae", assets.keys.len()));
            Ok((p, assets))
        })();
        match result {
            Ok((p, assets)) => {
                self.log.summary(format!(
                    "connor: loaded by {at} at ({:.0}, {:.0}, {:.0}) angles ({:.2}, {:.2}, {:.2})",
                    p.position[0], p.position[1], p.position[2], p.angles[0], p.angles[1], p.angles[2]
                ));
                self.located.insert(
                    p.name.to_ascii_lowercase(),
                    Located { position: p.position, angles: p.angles, drawn: Drawn::Nothing },
                );
                self.connor = Some((p, assets));
            }
            Err(e) => self.log.summary(format!("connor: not loaded ({at}): {e}")),
        }
    }

    /// `KQObject::setHidden` from the scripts (objects.md Q18).
    fn hide(&mut self, name: &str, hidden: bool, at: &str) {
        let drawn = self.located.get(&name.to_ascii_lowercase()).map(|l| l.drawn);
        let what = match drawn {
            Some(Drawn::Model(i)) => {
                self.placed[i].0.hidden = hidden;
                "applied"
            }
            Some(_) => "object has no model (nothing to hide)",
            None => "object not loaded",
        };
        *self.hidden_values.entry(format!("setHidden {}: {what}", u8::from(hidden))).or_default() += 1;
        self.log.detail(format!("setHidden {name} {} ({at}): {what}", u8::from(hidden)));
    }

    /// M6 6d-2 (`magic-map.md` rule 3): a `loadKQ` of a map file, which is
    /// in `GAME/Kq`, not in the world's archives: it becomes the world's
    /// map (one at a time; a later one replaces it). `false` if the file is
    /// not there or not a `KQMap`.
    fn take_map(&mut self, load: &kq8_data::world_script::LoadKq, base: &str) -> bool {
        let rel = format!("GAME/Kq/{base}");
        let Some(bytes) = self.game.find(&rel).and_then(|p| std::fs::read(p).ok()) else { return false };
        let file = kq8_data::kq_text::parse(&bytes);
        match file.first().and_then(kq8_data::magic_map::MapKeys::from_section) {
            Some(Ok(keys)) => {
                let haze = self.terrain.settings.haze_distance.map(f64::from);
                self.log.summary(format!(
                    "map: {} line {}: {rel} [{}] is the world's map (magic-map.md rule 3): index {:?}, pictures {} / {}, fogRadius {:?}, hazeDistance {haze:?}{}",
                    load.from,
                    load.line,
                    keys.name,
                    keys.index(),
                    keys.blank_map,
                    keys.full_map,
                    keys.fog_radius,
                    if self.map.is_some() { "; replaces the one loaded before" } else { "" }
                ));
                self.map = Some(MapFile { label: rel, keys, haze });
                true
            }
            Some(Err(e)) => {
                self.log.summary(format!("map: {rel}: {e}; no map"));
                true
            }
            None => false,
        }
    }

    /// A kept object's, door's or chest's state put into its section and
    /// placement (DESIGN K-2, `savefile.md` rules 25-26): `currAnimName`,
    /// `nextAnimName`, `animPos`, `colliderType` replace the file's; its place
    /// and turn as kept, with no ground rule applied again.
    #[allow(clippy::too_many_arguments)]
    fn apply_kept_fields(
        &mut self,
        label: &str,
        s: &mut kq8_data::kq_text::Section,
        p: &mut kq8_data::objects::Placement,
        movement: &str,
        waiting: Option<&str>,
        phase: f32,
        placement: &kq8_core::collide::Placement,
        collision_type: Option<u32>,
    ) {
        let restored_tilepos = s
            .get("classType")
            .is_some_and(|c| c.trim().eq_ignore_ascii_case(kq8_core::push_tile::PUSH_TILE_CLASS))
            .then(|| {
                let dcol = ((placement.position[0] - p.position[0]) / kq8_core::push_tile::PUSH_TILE_STEP).round() as i32;
                let drow = ((p.position[1] - placement.position[1]) / kq8_core::push_tile::PUSH_TILE_STEP).round() as i32;
                let base_tilepos = s.number("tilepos").and_then(Result::ok).unwrap_or(0.0) as i32;
                (base_tilepos / 10 + drow) * 10 + (base_tilepos % 10 + dcol)
            });
        let mut set = |key: &str, value: String| {
            s.entries.retain(|(k, _)| !k.eq_ignore_ascii_case(key));
            s.entries.push((key.to_string(), value));
        };
        set("currAnimName", movement.to_string());
        set("nextAnimName", waiting.unwrap_or_default().to_string());
        set("animPos", phase.to_string());
        if let Some(t) = collision_type {
            set("colliderType", t.to_string());
        }
        if let Some(tp) = restored_tilepos {
            set("tilepos", tp.to_string());
        }
        restore_kept_placement(p, placement);
        self.log.summary(format!(
            "world change: kept world: {label}[{}] loads as left (rules 12, 15): currAnimName={} nextAnimName={} animPos={:.4} at ({:.0}, {:.0}, {:.0}) angles ({:.3}, {:.3}, {:.3}){}",
            p.name,
            movement,
            waiting.unwrap_or(""),
            phase,
            p.position[0],
            p.position[1],
            p.position[2],
            p.angles[0],
            p.angles[1],
            p.angles[2],
            collision_type.map_or(String::new(), |t| format!(" colliderType={t} ({t:#x})"))
        ));
        self.kept_applied.push(p.name.clone());
    }

    /// One object from a `loadKQ` line (or an unused `.kq` file).
    fn place(
        &mut self,
        load: &kq8_data::world_script::LoadKq,
        preloaded: Option<(String, Vec<u8>)>,
        unused: bool,
        vars: &kq8_data::world_script::Vars,
    ) {
        use kq8_data::kq_text;
        use kq8_data::objects::Placement;

        let base = load.file.rsplit(['/', '\\']).next().unwrap_or(&load.file);
        if !unused && base.eq_ignore_ascii_case("connor.kq") && self.world.load(base).is_none() {
            self.place_connor(load);
            return;
        }
        // A path like `light/Plight01.kq` may be a loose file in
        // `data/<World>/KQ/` (where the sun files are, object-lighting.md
        // rule 1).
        let loose = || {
            let rel = format!("data/{}/KQ/{}", self.world.name, load.file.replace('\\', "/"));
            let path = self.game.find(&rel).filter(|p| p.is_file())?;
            Some(std::fs::read(&path).map(|b| (rel, b)).map_err(|e| e.to_string()))
        };
        let (label, bytes) = match preloaded.map(Ok).or_else(|| self.world.load(base)).or_else(loose) {
            Some(Ok(x)) => x,
            _ => {
                if !unused && self.take_map(load, base) {
                    return;
                }
                self.log.detail(format!("skip {} line {}: {} not found", load.from, load.line, load.file));
                *self.skipped_map(unused).entry("loaded file not found".into()).or_default() += 1;
                return;
            }
        };
        let mut file = kq_text::parse(&bytes);
        // Values can be `$variables` too (objects.md Q20 b).
        for section in &mut file {
            for (k, v) in &mut section.entries {
                if !v.trim_start().starts_with('$') {
                    continue;
                }
                match vars.expand_value(v) {
                    Ok(text) => {
                        self.log.detail(format!("{label}[{}]: {k}={v} -> {text}", section.name));
                        *self.kq_variables.entry("replaced".into()).or_default() += usize::from(!unused);
                        *v = text;
                    }
                    Err(name) => {
                        self.log.detail(format!("{label}[{}]: {k}={v}: unknown variable {name}, kept as written", section.name));
                        *self.kq_variables.entry(format!("unknown {name}")).or_default() += usize::from(!unused);
                    }
                }
            }
        }
        // A world's monster list (characters.md rules 3, 4): each line
        // places its type's file.
        if !unused && file.first().and_then(|s| s.get("classType")).is_some_and(|c| c.trim().eq_ignore_ascii_case("KQMonsterManager")) {
            self.place_monster_list(&label, &file, load, vars);
            return;
        }
        // A character (M4 4d-2, rule 6): its movement list comes from
        // `animFile`; attached to the file as if the file carried it, so
        // the animated-object rules below apply unchanged.
        let character_keys = file.first().and_then(kq8_data::characters::CharacterKeys::from_section);
        let mut character_list = None;
        if let Some(keys) = &character_keys {
            let eff_lc = self
                .pending_line
                .as_ref()
                .map(|l| l.line.name.as_str())
                .unwrap_or_else(|| match &load.name {
                    kq8_data::world_script::LoadName::Rename(n) => n.as_str(),
                    _ => file[0].name.as_str(),
                })
                .to_ascii_lowercase();
            let restored_anm = (!unused)
                .then(|| self.kept_states.get(&eff_lc).and_then(|k| k.anim_file.clone()))
                .flatten();
            let anm_to_load = restored_anm.as_deref().or(keys.anim_file.as_deref());
            match anm_to_load.map(|a| (a, self.read_anm(a))) {
                Some((anm, Ok(list))) => {
                    if let Some(over) = restored_anm {
                        self.log.summary(format!(
                            "world change: kept world: {label}[{eff_lc}] uses restored animFile={over} (changeAnmFile)"
                        ));
                        self.restored_anm_files.push((eff_lc, over));
                    } else {
                        let _ = anm;
                    }
                    file[0].entries.insert(0, ("animLoops".to_string(), list.list.name.clone()));
                    file.extend(kq_text::parse(&list.bytes));
                    character_list = Some(list.list);
                }
                Some((a, Err(e))) => self.character_lines.push(format!("{label}[{}]: animFile {a}: {e}; not drawn (marker)", file[0].name)),
                None => self.character_lines.push(format!("{label}[{}]: no animFile; not drawn (marker)", file[0].name)),
            }
        }
        if file.iter().filter(|x| x.get("locX").is_some()).count() > 1 {
            self.several_positions += 1;
            self.log.detail(format!("note {label}: several sections have a position; the first section is the object"));
        }
        // The object is the file's first section; the other sections
        // (animation lists, movements) belong to it.
        if file.is_empty() {
            return;
        }
        let mut p = Placement::from_load(&file[0], load);
        // characters.md rule 6 (J-1): a character has no shape key; its
        // model comes from its movement list (Dead City's Sylph, Barren's
        // `witchdoc` name a `shapeName` too).
        if character_list.is_some() {
            if let Some(shape) = p.shape.take() {
                self.character_lines.push(format!("{label}[{}]: shapeName={shape} not used: a character's model comes from its animFile (characters.md rule 6)", p.name));
            }
        }
        // A monster-list line (rule 4): renamed, its position and heading
        // replace the file's; z −1 = on the ground (the floor grid, as a
        // `loadKQ` −1); any other z as written, then `keepOnGround`.
        let pending = self.pending_line.take();
        if let Some(l) = &pending {
            p.name = l.line.name.clone();
            p.position = l.line.position;
            p.angles[2] = l.line.heading;
            p.z_on_ground = (l.line.position[2] == -1.0).then_some(kq8_data::terrain::Level::Floor);
            p.missing_loc = [false; 3];
        }
        // M6 6e-8 (world-change.md rule 12): it left this world on an
        // earlier visit (deleted, taken, dead): not loaded again.
        let key_lc = p.name.to_ascii_lowercase();
        let skipped_by_gone = !unused && self.gone.contains(&key_lc);
        let skipped_by_present = !unused
            && self.present_objects.as_ref().is_some_and(|present| {
                let exempt = load.from.to_ascii_lowercase().contains("permwrld")
                    || key_lc == "terrain"
                    || key_lc == "kqcamera"
                    || p.class.as_deref().is_some_and(|c| c.eq_ignore_ascii_case("KQMap"));
                !exempt && !present.contains(&key_lc)
            });
        if skipped_by_gone || skipped_by_present {
            let file_key = base.to_ascii_lowercase();
            let is_reloadable_audible = p.class.as_deref().is_some_and(|c| c.eq_ignore_ascii_case("KQAudibleObject"))
                && self.load_targets.contains(&file_key);
            if is_reloadable_audible {
                let p_name = p.name.clone();
                let script = file[0].get("script").map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
                self.place_audible(&label, &file[0], p);
                if let Some(a) = self.audibles.last_mut() {
                    a.dormant = true;
                }
                if !self.reloadable_live.iter().any(|(f, _, _)| f == &file_key) {
                    self.reloadable_live.push((file_key, p_name.clone(), script));
                }
                self.gone_skipped.push(p_name);
            } else {
                self.gone_skipped.push(p.name.clone());
            }
            return;
        }
        // DESIGN K-2 (world-change.md rules 12, 15) & savefile.md rules 25-26:
        // a kept/saved object, door, or chest loads with the values it had.
        let mut restored_placement = false;
        if !unused {
            if let Some(k) = self.kept_doors.get(&key_lc).cloned() {
                self.apply_kept_fields(
                    &label,
                    &mut file[0],
                    &mut p,
                    &k.movement,
                    k.waiting.as_deref(),
                    k.phase,
                    &k.placement,
                    Some(k.collision_type),
                );
                restored_placement = true;
            } else if let Some(k) = self.kept_chests.get(&key_lc).cloned() {
                self.apply_kept_fields(
                    &label,
                    &mut file[0],
                    &mut p,
                    &k.movement,
                    k.waiting.as_deref(),
                    k.phase,
                    &k.placement,
                    Some(k.collision_type),
                );
                restored_placement = true;
            } else if let Some(k) = self.kept_states.get(&key_lc).cloned() {
                self.apply_kept_fields(
                    &label,
                    &mut file[0],
                    &mut p,
                    &k.movement,
                    k.waiting.as_deref(),
                    k.phase,
                    &k.placement,
                    k.collision_type,
                );
                restored_placement = true;
                if let Some(h) = k.hidden {
                    p.hidden = h;
                    self.restored_plain_hidden.push((key_lc.clone(), h));
                }
                if k.dying {
                    self.restored_dying.push((key_lc.clone(), k.movement.clone(), k.phase));
                }
            }
            if let Some(&h) = self.arrival_plain_hidden.get(&key_lc) {
                p.hidden = h;
                if !self.restored_plain_hidden.iter().any(|(n, _)| n == &key_lc) {
                    self.restored_plain_hidden.push((key_lc.clone(), h));
                }
            }
            if let Some(&t) = self.arrival_collision_overrides.get(&key_lc) {
                file[0].entries.retain(|(k, _)| !k.eq_ignore_ascii_case("colliderType"));
                file[0].entries.push(("colliderType".to_string(), t.to_string()));
            }
            if let Some(&pl) = self.arrival_pushed_places.get(&key_lc) {
                restore_kept_placement(&mut p, &pl);
                restored_placement = true;
            }
        }
        let s = &file[0];
        let mut character = character_keys.zip(character_list).map(|(keys, list)| {
            let lips = match kq8_data::characters::Lips::of(&file, &keys) {
                Some(Ok(l)) => Some(l),
                Some(Err(e)) => {
                    self.character_lines.push(format!("[{}]: lips: {e}; no mouth change", p.name));
                    None
                }
                None => None,
            };
            let unborn = keys.class != kq8_data::characters::Class::MandragorRoot && list.has("Birth") && !list.has("PreBirth");
            CharacterAssets {
                box_type: pending.as_ref().map(|l| l.type_name.clone()).or_else(|| keys.monster_type.clone()),
                from: pending.as_ref().map_or_else(|| format!("{label} ({} line {})", load.from, load.line), |l| l.from.clone()),
                wanders: pending.as_ref().map_or(keys.wanders, |l| l.wander.wanders()),
                birth_delay: pending.as_ref().map_or(keys.birth_delay, |l| l.birth_delay),
                unborn,
                lips,
                skin: pending.as_ref().and_then(|l| l.line.skin.clone()).or_else(|| keys.skin.clone()),
                ai: pending.as_ref().map_or_else(|| kq8_data::characters::AiSettings::from_keys(&keys), |l| kq8_data::characters::AiSettings::from_line(&keys, &l.line, &l.kind)),
                fight: pending.as_ref().map(|l| kq8_data::characters::FightSettings::from_line(&keys, &l.line, &l.kind, &self.items.types)),
                combat_scaled: self.combat_apply,
                keys,
                casts_shadow: false,
            }
        });
        // fighting.md rule 32 (M5 5c-7): its corpse shapes, ready for its death.
        if let Some(f) = character.as_ref().and_then(|c| c.fight.clone()) {
            self.drop_kinds.extend(f.drops.iter().map(|d| d.name.clone()));
            // fighting.md rule 36 (M5 5c-9): the projectile it shoots.
            let bolt_shape = f.projectile.clone().and_then(|file| self.load_projectile(&file, &p.name));
            for shape in [f.dead_dts, f.ided_kqs, f.projd_kqs, bolt_shape].into_iter().flatten() {
                self.load_corpse_shape(&shape, &p.name);
            }
        }
        // Missing locX/locY/locZ are 0 (objects.md Q19); only the file's
        // own position can have gaps.
        if load.position.is_none() && p.missing_loc.contains(&true) {
            let missing: Vec<&str> =
                ["locX", "locY", "locZ"].iter().zip(p.missing_loc).filter(|(_, m)| *m).map(|(k, _)| *k).collect();
            self.log.detail(format!("{label}[{}]: no {} in the file, taken as 0", p.name, missing.join("/")));
            *self.missing_loc_counts.entry(missing.join("/")).or_default() += usize::from(!unused);
        }
        if load.ignored_numbers > 0 && !unused {
            self.ignored_numbers += 1;
            self.log.detail(format!(
                "{label}[{}] ({} line {}): {} extra number(s) after x y z ignored, angles 0 0 0 (Q20 e)",
                p.name, load.from, load.line, load.ignored_numbers
            ));
        }
        if unused {
            // Templates for script copies sit at (0, 0, 0): nothing to see
            // there; one a script loads is kept as a template (M5 5d-3).
            if p.position == [0.0; 3] && !self.load_targets.contains(&base.to_ascii_lowercase()) {
                *self.unused_skipped.entry("at (0, 0, 0) (template)".into()).or_default() += 1;
                return;
            }
            let base_lc = base.to_ascii_lowercase();
            let named_in: Vec<&str> =
                self.all_scripts.iter().filter(|(_, t)| t.contains(&base_lc)).map(|(n, _)| n.as_str()).collect();
            self.log.detail(format!(
                "unused object {label}[{}] at ({:.0}, {:.0}, {:.0}); file named in scripts: {}",
                p.name,
                p.position[0],
                p.position[1],
                p.position[2],
                if named_in.is_empty() { "none".to_string() } else { named_in.join(", ") }
            ));
        } else {
            self.sections += 1;
        }
        // connor-collision.md rule 7 (D-10a): the script gets ConnorCollision.
        if s.get("conCollisionAction").and_then(|v| v.trim().parse::<f64>().ok()).is_some_and(|v| v != 0.0) {
            self.log.detail(format!("[{}] conCollisionAction on (colliderMask {:?})", p.name, s.get("colliderMask").map(str::trim)));
            self.con_collision.push(p.name.to_ascii_lowercase());
        }
        if let Some(h) = s.get("hidden").filter(|_| !unused) {
            let with = if p.shape.is_some() || s.get("animLoops").is_some() { "with a model" } else { "no model" };
            *self.hidden_values.entry(format!("hidden={h} in the file ({with})")).or_default() += 1;
            self.log.detail(format!("[{}] hidden={h} groupsAlways={} -> drawn at the start: {}", p.name, p.groups_always, p.drawn()));
        }
        if load.inside_if {
            self.log.summary(format!("  NOTE {label}: loaded inside an if-block ({} line {}); placed anyway", load.from, load.line));
        }
        // A trap (M3 step 3d-2, traps.md rules 1 and 2): no model, its
        // position as written (keepOnGround ignored), a z of -1 on the
        // floor grid; it stays an invisible-object marker.
        // Spirit traps are traps with a `damage` (traps.md "Spirit traps").
        let is_trap = p.class.as_deref().is_some_and(|c| c.eq_ignore_ascii_case("KQTrap") || c.eq_ignore_ascii_case("KQSpiriTrap"));
        if !unused && is_trap {
            self.place_trap(&label, s, p);
            return;
        }
        // U-10 (`objects.md` "River controls", Q193): invisible river-dipping
        // click boxes kept at their exact coordinates (no `keepOnGround`).
        if !unused && p.class.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(kq8_core::world::RIVER_CONTROL_CLASS)) {
            let num = |key: &str| s.number(key).and_then(Result::ok).map(|v| v as f32);
            let min = [num("BBMinX").unwrap_or(0.0), num("BBMinY").unwrap_or(0.0), num("BBMinZ").unwrap_or(0.0)];
            let max = [num("BBMaxX").unwrap_or(0.0), num("BBMaxY").unwrap_or(0.0), num("BBMaxZ").unwrap_or(0.0)];
            let stretch_dist = num("stretchDist").unwrap_or(kq8_core::world::RIVER_REACH);
            let accepts_inventory = s.get("acceptsInventory").map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
            let rusted_one = self.rusted_rivers.iter().any(|n| n.eq_ignore_ascii_case(&p.name));
            self.log.detail(format!(
                "river {label}[{}] at ({:.0}, {:.0}, {:.0}): box {:?}..{:?}, stretchDist {stretch_dist:.0}, accepts {:?}, rustedOne {rusted_one}",
                p.name, p.position[0], p.position[1], p.position[2], min, max, accepts_inventory
            ));
            self.river_controls.push(kq8_core::world::RiverControl {
                name: p.name.clone(),
                placement: kq8_core::collide::Placement { rotation: kq8_data::objects::rotation(p.angles), position: p.position },
                min,
                max,
                stretch_dist,
                accepts_inventory,
                rusted_one,
                gone: false,
            });
            self.located.insert(p.name.to_ascii_lowercase(), Located { position: p.position, angles: p.angles, drawn: Drawn::Nothing });
            self.markers.push(Marker {
                name: p.name.clone(),
                class: kq8_core::world::RIVER_CONTROL_CLASS.into(),
                script: None,
                kind: MarkerKind::ClickBox,
                position: p.position,
                angles: p.angles,
                rotated: true,
                bounds: Some((min, max)),
                hazer_radii: None,
                anm: false,
            });
            if let Some(l) = self.located.get_mut(&p.name.to_ascii_lowercase()) {
                l.drawn = Drawn::Marker(self.markers.len() - 1);
            }
            *self.by_class.entry("RiverControl (river dip, U-10)".into()).or_default() += 1;
            return;
        }
        // `KQHazer` proximity haze zone (`object-lighting.md` rules 23a–23e).
        if !unused && p.class.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(kq8_core::hazer::CLASS)) {
            let num = |key: &str| s.number(key).and_then(Result::ok).map(|v| v as f32);
            let mut pos = p.position;
            if pos[2] == -1.0 {
                if let Some(g) = self.terrain.ground_at(kq8_data::terrain::Level::Surface, pos[0], pos[1]) {
                    self.log.detail(format!("hazer [{}]: locZ -1 -> surface height {:.0}", p.name, g.height));
                    pos[2] = g.height;
                }
            }
            let radius = num("radius").unwrap_or(1.0);
            let inner_radius = num("innerRadius").unwrap_or(1.0);
            let haze_center_factor = num("hazeCenterFactor").unwrap_or(0.0);
            let (mask, problem) = collider_value(s, "colliderMask", kq8_core::hazer::DEFAULT_COLLIDER_MASK);
            if let Some(problem) = problem {
                self.log.detail(format!("hazer [{}]: {problem}", p.name));
            }
            self.log.detail(format!(
                "hazer {label}[{}] at ({:.0}, {:.0}, {:.0}): radius {radius:.0}, innerRadius {inner_radius:.0}, hazeCenterFactor {haze_center_factor:.2}, colliderMask {mask:#x}",
                p.name, pos[0], pos[1], pos[2]
            ));
            self.hazers.push(kq8_core::hazer::Hazer::new(p.name.clone(), pos, radius, inner_radius, haze_center_factor, mask));
            self.located.insert(p.name.to_ascii_lowercase(), Located { position: pos, angles: p.angles, drawn: Drawn::Nothing });
            self.markers.push(Marker {
                name: p.name.clone(),
                class: kq8_core::hazer::CLASS.into(),
                script: None,
                kind: MarkerKind::HazeZone,
                position: pos,
                angles: [0.0; 3],
                rotated: false,
                bounds: Some(([-radius, -radius, -radius], [radius, radius, radius])),
                hazer_radii: Some((radius, inner_radius)),
                anm: false,
            });
            if let Some(l) = self.located.get_mut(&p.name.to_ascii_lowercase()) {
                l.drawn = Drawn::Marker(self.markers.len() - 1);
            }
            *self.by_class.entry("KQHazer (haze zone, Batch 1)".into()).or_default() += 1;
            return;
        }
        // A conversation info object (M4 4e-3, conversation.md rule 3): no
        // model, no place of its own; its spot, areas and cameras.
        if !unused && p.class.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(kq8_data::conv_info::CLASS)) {
            if let Some(info) = kq8_data::conv_info::ConvInfo::from_section(s) {
                self.character_lines.push(format!(
                    "{label}[{}]: conversation info for {}: spot ({:.0}, {:.0}, {:.0}), {} areas, {} cameras{}",
                    info.name,
                    info.partner(),
                    info.spot[0],
                    info.spot[1],
                    info.spot[2],
                    info.areas.len(),
                    info.cameras.len(),
                    if info.problems.is_empty() { String::new() } else { format!("; problems: {}", info.problems.join("; ")) }
                ));
                self.conv_infos.push(info);
                *self.by_class.entry("KQConvInfo (conversation info, M4)".into()).or_default() += 1;
                return;
            }
        }
        if !unused && p.class.as_deref().is_some_and(|c| c.eq_ignore_ascii_case("KQPointLight")) {
            self.place_point_light(&label, s, p);
            return;
        }
        // A copy prepared for a script's `loadKQ <file>` while playing
        // (M3 3k-4): the file is named by such a line and has a place of
        // its own.
        // No place of its own: (0, 0, 0) before the ground raise below
        // (objects.md Q19 rules 2-3: Dead City's `paddle2`, lifted to 912,
        // is still a template).
        let no_place = p.position == [0.0; 3];
        let dormant = (unused && !no_place && self.load_targets.contains(&base.to_ascii_lowercase())) || self.adding;
        if self.adding {
            let script = s.get("script").map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
            self.added.push((p.name.clone(), base.to_ascii_lowercase(), script));
            self.log.summary(format!("dormant {label}[{}]: prototype for a script's KQMonster::add (K-1)", p.name));
        } else if dormant {
            let script = s.get("script").map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
            self.dormant.push((base.to_ascii_lowercase(), p.name.clone(), script));
            self.log.summary(format!("dormant {label}[{}]: prepared for a script's loadKQ (M3 3k-4)", p.name));
        }
        // T4-5: a `KQEmitter` loaded by a script while playing (`altar.cs`: `lucfire.kq`,
        // which has no locX/locY/locZ because it follows `Lucreto`'s `Box01`).
        if unused
            && self.load_targets.contains(&base.to_ascii_lowercase())
            && p.class.as_deref().is_some_and(|c| c.eq_ignore_ascii_case("KQEmitter"))
        {
            self.load_runtime_emitter(&base);
            return;
        }
        // A trap a script loads while playing (`ax.cs`'s `henchtp.kq`): its
        // box built as at the start (`objects.md` rule 6), switched off
        // until the `loadKQ` (traps.md rules 1, 2).
        if dormant && is_trap {
            self.dormant_traps.push(p.name.to_ascii_lowercase());
            self.place_trap(&label, s, p);
            return;
        }
        if unused && no_place && self.load_targets.contains(&base.to_ascii_lowercase()) && is_trap {
            let (settings, problem) = trap_settings_from_section(s, &p);
            if let Some(problem) = problem {
                self.log.detail(format!("trap template [{}]: {problem}", p.name));
            }
            self.log.summary(format!("template trap {label}[{}]: prepared for a script's loadKQ", p.name));
            self.trap_templates.push((base.to_ascii_lowercase(), settings));
            return;
        }
        if (!unused || dormant) && p.class.as_deref().is_some_and(|c| c.eq_ignore_ascii_case("KQAudibleObject")) {
            let p_name = p.name.clone();
            self.place_audible(&label, s, p);
            if dormant {
                if let Some(a) = self.audibles.last_mut() {
                    a.dormant = true;
                }
            } else if self.load_targets.contains(&base.to_ascii_lowercase()) {
                let file_key = base.to_ascii_lowercase();
                if !self.reloadable_live.iter().any(|(f, _, _)| f == &file_key) {
                    let script = s.get("script").map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
                    self.reloadable_live.push((file_key, p_name, script));
                }
            }
            return;
        }
        if !unused && p.class.as_deref().is_some_and(|c| c.eq_ignore_ascii_case("KQMusic")) {
            self.place_music(&label, s, p);
            return;
        }

        // Ground rules, when the object is loaded, so `getLoc` sees the
        // result: loadKQ z of -1 = on the floor, -2 = on the surface
        // (objects.md Q17, water.md); otherwise keepOnGround raises onto
        // its grid, never lowers (Q10). Restored kept/saved placements keep
        // their exact saved Z without re-snapping while preserving
        // `p.keep_on_ground` for character movers at runtime.
        if !restored_placement {
            let (terrain, [x, y, _]) = (self.terrain, p.position);
            let height = |level| terrain.ground_at(level, x, y).map(|g| g.height);
            let grounded = p.grounded_position(height);
            let level = p.ground_level();
            if p.z_on_ground.is_some() {
                self.log.detail(format!(
                    "put [{}] on the {:?} grid (loadKQ z={:.0}, keepOnGround={:?}): z={}",
                    p.name,
                    level.unwrap(),
                    p.position[2],
                    p.keep_on_ground,
                    level.and_then(height).map_or("none (outside the grid, kept as written)".into(), |g| format!("{g:.0}"))
                ));
                if level.and_then(height).is_some_and(|g| g != grounded[2]) {
                    self.log.detail(format!(
                        "  then raised [{}] by keepOnGround onto the {:?} grid at z={:.0}",
                        p.name,
                        p.keep_on_ground.level().unwrap(),
                        grounded[2]
                    ));
                }
                self.on_ground_marker += usize::from(!unused);
                p.position = grounded;
            } else if grounded != p.position {
                self.log.detail(format!(
                    "raised [{}] from z={:.0} onto the {:?} grid at z={:.0}",
                    p.name,
                    p.position[2],
                    level.unwrap(),
                    grounded[2]
                ));
                self.raised += usize::from(!unused);
                p.position = grounded;
            }
        }
        let key = p.name.to_ascii_lowercase();
        if let Some(v) = s.get("stats").filter(|_| !unused) {
            self.object_stats.push((p.name.clone(), v.to_string()));
        }
        if let Some(snd) = s.get("ouchSound").map(str::trim).filter(|v| !v.is_empty() && !unused) {
            self.object_ouch_sounds.insert(key.clone(), snd.to_string());
        }
        // A character prepared for a script's loadKQ (not placed now): it
        // joins the speakers when loaded (2026-10-22, the Castle's Lucreto).
        if unused && (self.adding || self.load_targets.contains(&base.to_ascii_lowercase())) && p.class.as_deref().and_then(kq8_data::characters::Class::of).is_some() {
            let script = s.get("script").map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
            let keys = kq8_data::characters::CharacterKeys::from_section(s);
            let (goodbye, welcome_back) = keys.map_or((None, None), |k| (k.goodbye, k.welcome_back));
            self.dormant_monsters.push(kq8_core::world::Monster { name: p.name.clone(), position: p.position, script, goodbye, welcome_back });
        }
        if !unused {
            self.located.insert(key.clone(), Located { position: p.position, angles: p.angles, drawn: Drawn::Nothing });
            if p.class.as_deref().and_then(kq8_data::characters::Class::of).is_some() {
                let script = s.get("script").map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
                // conversation.md rule 20: its goodbye and welcome-back lines.
                let keys = kq8_data::characters::CharacterKeys::from_section(s);
                let (goodbye, welcome_back) = keys.map_or((None, None), |k| (k.goodbye, k.welcome_back));
                self.monsters.push(kq8_core::world::Monster { name: p.name.clone(), position: p.position, script, goodbye, welcome_back });
            } else if let Some(proj_file) = s.get("projectileFile").map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) {
                let num = |k: &str, d: f32| s.number(k).and_then(Result::ok).map_or(d, |v| v as f32);
                let shoot_offset = [num("shootOffsetX", 0.0), num("shootOffsetY", 0.0), num("shootOffsetZ", 0.0)];
                let rel_aim_point = [num("relAimPointX", 0.0), num("relAimPointY", 0.0), num("relAimPointZ", 0.0)];
                let damage = s.number("objProjDamage").and_then(Result::ok).map_or(kq8_core::fight::DEFAULT_OBJ_PROJ_DAMAGE, |v| v.trunc() as i64);
                if let Some(shape) = self.load_projectile(&proj_file, &p.name) {
                    self.load_corpse_shape(&shape, &p.name);
                }
                self.object_launchers.push(kq8_core::fight::ObjectLauncher {
                    name: p.name.clone(),
                    projectile_file: proj_file,
                    base: kq8_core::collide::Placement {
                        position: p.position,
                        rotation: kq8_data::objects::rotation(p.angles),
                    },
                    shoot_offset,
                    rel_aim_point,
                    damage,
                });
            }
            // 4d-7a: does it cast a shadow (characters.md rule 36)? The
            // world's mask from Options.cs (else the built-in 1);
            // `allowShadows` taken as on (its default; Daventry's world.cs
            // says 1).
            if let Some(ff) = character.as_ref().and_then(|c| c.keys.fire_file.clone()) {
                self.load_runtime_emitter(&ff);
            }
            if let Some(c) = character.as_mut() {
                let world_mask = *self.shadow_world_mask.get_or_insert_with(|| {
                    crate::menu_view::read_user_or_game(&self.game, "Options.cs")
                        .and_then(|b| kq8_data::characters::shadow_mask_setting(&b))
                        .unwrap_or(kq8_data::characters::BUILT_IN_SHADOW_MASK)
                });
                let casts = kq8_data::characters::casts_shadow(world_mask, c.keys.shadow_mask, true, p.translucency);
                c.casts_shadow = casts;
                let allow_word = if self.allow_shadows { "on" } else { "off" };
                self.character_lines.push(format!(
                    "shadow [{}]: {} (world mask {world_mask} AND shadowMask {} = {}; translucency {}; allowShadows {allow_word}) (rule 36; drawn on the terrain, 4d-7b-2)",
                    p.name,
                    if casts && self.allow_shadows { "CASTS a shadow" } else if casts { "CASTS when allowShadows on (currently off)" } else { "no shadow" },
                    c.keys.shadow_mask,
                    world_mask & c.keys.shadow_mask,
                    p.translucency
                ));
            }
            // 4d-6a: how far above the ground grids a character starts
            // (characters.md rule 8: gravity would bring it down).
            if let Some(c) = &character {
                let [x, y, z] = p.position;
                let show = |g: Option<kq8_data::terrain::Ground>| g.map_or("none".to_string(), |g| format!("{:.0} (gap {:.0})", g.height, z - g.height));
                self.character_lines.push(format!(
                    "gravity check [{}]: z {z:.0}; floor grid {}, surface {}; gravity {}, keepOnGround {:?}, flyingObject {}",
                    p.name,
                    show(self.terrain.floor_at(x, y)),
                    show(self.terrain.height_at(x, y)),
                    if c.keys.gravity { "on" } else { "off" },
                    p.keep_on_ground,
                    u8::from(c.keys.flying)
                ));
            }
        }

        // Animated objects name their model through their current
        // animation, shown at its start frame (objects.md "Animated
        // objects at load").
        let mut animation = None;
        // objects.md "Animated objects at load" rule 3 (Q189, U-8a): a
        // `KQAnimObject` and the classes built on it never load their
        // `shapeName`; they are drawn from their current movement's model
        // (Dead City's scales name files that don't exist; Barren's `KQDoor`
        // symbol buttons `symbol1`–`symbol4` and `symbol1b`–`symbol4b` set
        // both `shapeName` and `animLoops`). `current_loop` returns `Ok(None)`
        // for subclasses without `animLoops`.
        let anim_object = p.class.as_deref().is_some_and(|c| {
            [
                "KQAnimObject",
                "KQDoor",
                "KQChest",
                "KQAnimOnce",
                "KQBoulder",
                "KQPushTile",
                "KQSwampTile",
                "KQLavaTile",
                "KQPortal",
            ]
            .iter()
            .any(|k| c.eq_ignore_ascii_case(k))
        });
        if p.shape.is_none() || anim_object {
            match kq8_data::objects::current_loop(&file, s) {
                Ok(Some(c)) => {
                    if let Some(old) = p.shape.as_deref().filter(|o| !o.eq_ignore_ascii_case(&c.shape)) {
                        self.log.detail(format!("animated {label}[{}]: shapeName={old} not used, its movement's model {} instead (objects.md \"Animated objects at load\" rule 3)", p.name, c.shape));
                    }
                    p.shape = Some(c.shape.clone());
                    animation = Some(c);
                }
                Ok(None) => {}
                Err(e) if p.shape.is_some() => {
                    self.log.detail(format!("animated {label}[{}]: animation lookup failed ({e}): its shapeName is drawn (ours)", p.name));
                }
                Err(e) => {
                    self.log.detail(format!("skip {label}[{}]: animation lookup failed: {e}", p.name));
                    *self.skipped_map(unused).entry("animation lookup failed".into()).or_default() += 1;
                    return;
                }
            }
        }
        // An emitter has no model of its own (it stays an invisible-object
        // marker); its particles are drawn by `effects_view.rs`.
        if !unused && p.class.as_deref().is_some_and(|c| c.eq_ignore_ascii_case("KQEmitter")) {
            self.place_emitter(&label, s, &p, load);
        }
        // A particle catcher: no model; its names are looked up once all
        // start-up scripts have run (emitters.md "Particle catchers" rule 2).
        // potions.md rule 31 (M5 5g-7): an object Clarity reveals.
        // Batch 2 D-6: a copy prepared for a script's loadKQ too (Dead
        // City's `tileshow`); core calls it only once it is in the world.
        if (!unused || dormant) && p.groups_always & kq8_core::potions::REVEAL_BIT != 0 && !self.reveal_objects.iter().any(|n| n.eq_ignore_ascii_case(&p.name)) {
            self.reveal_objects.push(p.name.clone());
        }
        // M6 6e-6: a portal's keys, under its placed name, for the Portal
        // state (world-change.md rules 1-6). Dormant portals (e.g. Swamp
        // `swpgate5.kq` / `skport4`, loaded by `Snail.cs`) are registered too.
        if (!unused || dormant) && p.class.as_deref().is_some_and(|c| c.eq_ignore_ascii_case("KQPortal")) {
            if let Some(mut keys) = kq8_data::magic_map::PortalKeys::from_section(s) {
                keys.name = p.name.clone();
                self.portals.push(keys);
            }
        }
        if !unused && p.class.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(kq8_core::swamp_tile::CLASS)) {
            let height_num = s.number("heightNum").and_then(Result::ok).map_or(0, |v| v.trunc() as i32);
            let dam_factor = s.number("damFactor").and_then(Result::ok).unwrap_or(kq8_core::swamp_tile::DEFAULT_DAM_FACTOR);
            self.swamp_tiles.push(kq8_core::swamp_tile::SwampTile::new(&p.name, height_num, dam_factor));
        }
        if !unused && p.class.as_deref().is_some_and(|c| c.eq_ignore_ascii_case("KQParticleCatcher")) {
            self.catchers.push((p.name.clone(), kq8_data::effects::CatcherSettings::from_section(s)));
        }
        // A ground animator: no model; it changes ground squares (3b-3).
        if !unused && p.class.as_deref().is_some_and(|c| c.eq_ignore_ascii_case("KQTerrainAnimator")) {
            self.animators.push((p.name.clone(), kq8_data::effects::AnimatorSettings::from_section(s)));
        }
        if !unused && animation.is_some() && p.class.as_deref().is_some_and(|c| c.eq_ignore_ascii_case("KQDoor")) {
            self.place_door(&label, &file, p, Mover::Door);
            return;
        }
        // A chest (3e-4): moves and is drawn like a door.
        if !unused && animation.is_some() && p.class.as_deref().is_some_and(|c| c.eq_ignore_ascii_case("KQChest")) {
            self.place_door(&label, &file, p, Mover::Chest);
            return;
        }
        // A clickable animated object with a script, still when loaded
        // (3e-5: `smlchst1`, `jar1`, the baskets): its script may play
        // another movement. One that already plays stays with `anim_view`.
        let scripted = p.class.as_deref().is_some_and(|c| c.eq_ignore_ascii_case("KQAnimObject"))
            && s.get("script").is_some_and(|v| !v.trim().is_empty())
            && collider_value(s, "colliderType", kq8_core::collide::DEFAULT_TYPE).0 & kq8_core::click::CLICKABLE != 0;
        if !unused && scripted {
            let kept = self.kept_states.contains_key(&p.name.to_ascii_lowercase());
            match &animation {
                Some(c) if c.speed == 0.0 || kept => {
                    self.place_door(&label, &file, p, Mover::Object);
                    return;
                }
                _ => self.log.detail(format!("object {label}[{}]: scripted and clickable, but its movement plays at load: left to anim_view (not clickable yet)", p.name)),
            }
        }
        let reason = if p.has_matrix_key {
            Some("uses an RMat key (not supported)".to_string())
        } else {
            match &p.shape {
                None => Some(format!(
                    "no model ({})",
                    if s.get("animFile").is_some() { "uses an .anm file" } else { "no shapeName or animLoops" }
                )),
                Some(sh) if sh.to_ascii_lowercase().ends_with(".dig") && s.get("material").is_none() => {
                    Some("building without material=".to_string())
                }
                Some(sh) if sh.to_ascii_lowercase().ends_with(".dig") => None,
                Some(sh) if !sh.to_ascii_lowercase().ends_with(".kqs") => {
                    Some(format!("shapeName is not a .kqs ({})", sh.rsplit('.').next().unwrap_or("")))
                }
                Some(_) => None,
            }
        };
        if let Some(r) = reason {
            self.log.detail(format!("skip {label}[{}]: {r}", p.name));
            if p.shape.is_none() && !unused {
                let bounds = section_bounds(s);
                self.markers.push(Marker {
                    name: p.name.clone(),
                    class: p.class.clone().unwrap_or_else(|| "?".into()),
                    script: s.get("script").map(|v| v.trim().to_string()).filter(|v| !v.is_empty()),
                    kind: if bounds.is_some() { MarkerKind::OtherBox } else { MarkerKind::Point },
                    position: p.position,
                    angles: p.angles,
                    rotated: true,
                    bounds,
                    hazer_radii: None,
                    anm: s.get("animFile").is_some(),
                });
                if let Some(l) = self.located.get_mut(&key) {
                    l.drawn = Drawn::Marker(self.markers.len() - 1);
                }
            }
            *self.skipped_map(unused).entry(r).or_default() += 1;
            return;
        }
        let shape = p.shape.clone().unwrap();
        // One model per (file, start frame) combination.
        let model_key = match &animation {
            Some(c) => format!("{}|{}|{}|{}", shape.to_ascii_lowercase(), c.sequence.to_ascii_lowercase(), c.start, c.repeat),
            None => shape.to_ascii_lowercase(),
        };
        let start = animation.as_ref().map(|c| (c.sequence.as_str(), c.start, c.repeat));
        let material_list = s.get("material").map(str::to_string);
        let is_dig = shape.to_ascii_lowercase().ends_with(".dig");
        let alt_dil = is_dig
            .then(|| {
                s.get("althwLightmapName")
                    .map(|v| v.split(|c: char| c.is_whitespace() || c == '#').next().unwrap_or("").to_string())
                    .filter(|v| !v.is_empty())
            })
            .flatten();
        let using_alt = is_dig && s.number("usingAltLighting").and_then(Result::ok).is_some_and(|v| v != 0.0);
        let model_key = match &material_list {
            Some(m) => format!("{model_key}|{}", m.to_ascii_lowercase()),
            None => model_key,
        };
        let model_key = match &alt_dil {
            Some(d) => format!("{model_key}|alt={}|{}", d.to_ascii_lowercase(), u8::from(using_alt)),
            None if using_alt => format!("{model_key}|alt=1"),
            None => model_key,
        };
        let slot = match self.index_of.get(&model_key) {
            Some(slot) => *slot,
            None => {
                let slot = self.load_shape(&shape, material_list.as_deref(), start, alt_dil.as_deref(), using_alt);
                self.index_of.insert(model_key, slot);
                slot
            }
        };
        let Some(i) = slot else {
            self.log.detail(format!("skip {label}[{}]: model {shape} could not be loaded", p.name));
            *self.skipped_map(unused).entry("model could not be loaded".into()).or_default() += 1;
            return;
        };
        let class = p.class.clone().unwrap_or("?".into());
        let boulder = class.eq_ignore_ascii_case("KQBoulder");
        let lava_tile = class.eq_ignore_ascii_case("KQLavaTile");
        let push_tile = class.eq_ignore_ascii_case(kq8_core::push_tile::PUSH_TILE_CLASS).then(|| s.number("tilepos").and_then(Result::ok).unwrap_or(0.0) as i32);
        if lava_tile {
            self.has_lava_tiles = true;
        }
        if let Some(c) = &animation {
            self.log.detail(format!(
                "animated {label}[{}]: movement {}{} loop={} {} start={} speed={} repeat={} fourth={} -> {}{}",
                p.name,
                c.movement,
                if c.fell_back { " (no usable currAnimName: movement 0)" } else { "" },
                c.shape,
                c.sequence,
                c.start,
                c.speed,
                c.repeat,
                c.unknown,
                self.shapes[i].1.frame_note,
                p.flags.as_ref().map_or(String::new(), |f| format!(" flags={f}"))
            ));
            if c.fell_back && !unused {
                self.fell_back += 1;
            }
        }
        if let Some(f) = p.flags.clone().filter(|_| !unused) {
            *self.flag_values.entry(f).or_default() += 1;
        }
        if unused {
            self.unused_placed += 1;
        } else {
            *self.by_class.entry(if animation.is_some() { format!("{class} (animated)") } else { class }).or_default() += 1;
        }
        // Buildings default to type 0x28 (camera.md "Obstacles"), other
        // objects to 0x41.
        let default_type = if shape.to_ascii_lowercase().ends_with(".dig") { BUILDING_TYPE } else { kq8_core::collide::DEFAULT_TYPE };
        let (collider_type, problem_t) = collider_value(s, "colliderType", default_type);
        let (collider_mask, problem_m) = collider_value(s, "colliderMask", kq8_core::collide::DEFAULT_MASK);
        for problem in [problem_t, problem_m].into_iter().flatten() {
            self.log.summary(format!("collision: {label}[{}]: {problem}", p.name));
        }
        // The elevator switch opens this portal by script. Its placeholder
        // rock is inside the car and must not block the walk to the switch.
        let collider_type = if self.world.name.eq_ignore_ascii_case("IceWorld")
            && p.name.eq_ignore_ascii_case("teleport")
            && p.class.as_deref().is_some_and(|c| c.eq_ignore_ascii_case("KQPortal"))
            && collider_type == 1 && collider_mask == 0
        {
            self.log.detail("IceWorld elevator: teleport is a script destination, no solid rock");
            0
        } else {
            collider_type
        };
        let text = |k: &str| s.get(k).map(|v| v.split(|c: char| c.is_whitespace() || c == '#').next().unwrap_or("").to_string()).filter(|v| !v.is_empty());
        let number = |k: &str| s.number(k).and_then(Result::ok);
        self.collision.push(CollisionInfo {
            shape,
            collider_type,
            collider_mask,
            script: text("script"),
            accepts_inventory: text("acceptsInventory"),
            accept_all_items: number("acceptAllItems").is_some_and(|v| v != 0.0),
            // clicking.md rule 10: buildings default to 1, others to 0.
            too_far_away_action: number("tooFarAwayAction").map_or(if default_type == BUILDING_TYPE { kq8_core::world::BUILDING_TOO_FAR_AWAY_ACTION } else { 0 }, |v| v as i64),
            do_not_point_at: number("doNotPointAt").is_some_and(|v| v != 0.0),
            footsound_type: number("footsoundType").map(|v| v as i64),
            ball_stack: number("collisionShape").is_some_and(|v| v == 1.0),
            character_box: character.as_ref().map(|c| c.box_type.clone()),
            gravity: number("useGravity").filter(|&v| v != 0.0).map(|_| {
                let keep_on_ground = match p.keep_on_ground {
                    kq8_data::objects::KeepOnGround::Floor => -1,
                    kq8_data::objects::KeepOnGround::Surface => 1,
                    kq8_data::objects::KeepOnGround::Off => 0,
                };
                kq8_core::world::StillGravity {
                    collision_mask: collider_mask,
                    keep_on_ground,
                    step_up: number("stepUpAmount").map_or(kq8_core::connor_mover::STEP, |v| v as f32),
                    step_down: number("stepDownAmount").map_or(kq8_core::connor_mover::STEP, |v| v as f32),
                }
            }),
        });
        let flags = p.flags.clone();
        // F-6: remember every start-up placement's first occurrence so files
        // loaded at the start and re-loaded while playing (e.g. `gwings.kq`,
        // `permwrld.cs`'s torches, `azrieltp.cs`) can become templates in
        // `playing_templates`.
        let base_lc = base.to_ascii_lowercase();
        if !unused && !self.used_no_place.iter().any(|(f, _)| *f == base_lc) {
            self.used_no_place.push((base_lc, self.placed.len()));
        }
        // M5 5d-3: a file a script loads while playing (`loadKQ <file> <name> ...`),
        // even if it has default coordinates in the `.kq` file (e.g. Dead City's
        // `sclfthr.kq`, loaded via `loadKQ sclfthr.kq @ $KQObject::loc`).
        if unused && self.load_targets.contains(&base.to_ascii_lowercase()) && !self.template_files.iter().any(|(f, _)| f.eq_ignore_ascii_case(base)) {
            self.template_files.push((base.to_ascii_lowercase(), self.placed.len()));
            self.log.summary(format!("template {label}[{}]: kept for a script's loadKQ while playing (M5 5d-3)", p.name));
        }
        self.placed.push((p, i, unused));
        // A movement that plays (speed not 0), or more than one movement
        // (a script may switch it, 3i-4): every movement's frames (3c).
        // Not a `KQBoulder`: it controls its own animation (shown still
        // in the original), not studied yet (objects.md Q51 rule 8, step
        // 3r-2).
        let movement_count = kq8_data::objects::movement_loops(&file, s).ok().flatten().map_or(0, |m| m.len());
        if let Some(c) = animation.as_ref().filter(|c| c.speed != 0.0 || movement_count > 1) {
            self.place_animated(&label, &file, c, flags.as_deref(), character.clone(), boulder, lava_tile, push_tile);
        }
        if let (false, Some(l)) = (unused, self.located.get_mut(&key)) {
            l.drawn = Drawn::Model(self.placed.len() - 1);
        }
    }

    /// The hand weapons' movement sets Connor switches to when one is
    /// ready (M5 5c fix, **stand-in**: `fighting.md` rule 39 and
    /// `inventory.md` rule 9 say the weapon is readied, not what it plays;
    /// the user saw the fists-up stance, and `confists.anm` holds a whole
    /// set: Q138): for each `ShortAnimList` entry whose weapon is in the
    /// world or named in a world script (`Fists` always), its file's
    /// sections, list name and file.
    /// The weapons left out: their item type (lower case) and list file
    /// (M6 6c-2: loaded when given).
    #[allow(clippy::type_complexity)]
    fn weapon_sets(&mut self) -> (Vec<(Vec<kq8_data::kq_text::Section>, String, Option<String>)>, Vec<(String, String)>) {
        let Some(f) = &self.connor_fight else { return (Vec::new(), Vec::new()) };
        let mut late = Vec::new();
        let kinds: Vec<String> = self.items.objects.iter().map(|o| o.kind.to_ascii_lowercase()).collect();
        // ranged-weapons.md rule 10 (M5 5f-4): the ranged weapons' lists
        // too, for those this world's object files name (a monster's drop:
        // `sprgnbow`'s Small Crossbow in `MONSTERS.KQ`); `NoRanged` is his
        // own list.
        let mut kq_text = String::new();
        for (_, _, bytes) in self.world.entries_ending(".kq") {
            if let Ok(b) = bytes {
                kq_text.push_str(&String::from_utf8_lossy(&b).to_ascii_lowercase());
            }
        }
        let mut sets = Vec::new();
        let all: Vec<(String, String, bool)> = f.short_lists.iter().map(|(w, a)| (w.clone(), a.clone(), false)).chain(f.long_lists.iter().map(|(w, a)| (w.clone(), a.clone(), true))).collect();
        for (weapon, file, ranged) in all {
            if ranged && weapon.eq_ignore_ascii_case("NoRanged") {
                continue;
            }
            let kind = format!("{}{weapon}", kq8_data::items::PREFIX).to_ascii_lowercase();
            // Also a weapon a world script names (made or given after
            // Connor is loaded: `WorldInv.cs`'s dagger and small axe; the
            // user's check, 5d fix 9).
            let w = weapon.to_ascii_lowercase();
            let named = self.all_scripts.iter().find(|(_, t)| t.to_ascii_lowercase().contains(&w)).map(|(n, _)| n.clone());
            let in_files = ranged && kq_text.contains(&kind);
            if !weapon.eq_ignore_ascii_case("Fists") && !kinds.contains(&kind) && named.is_none() && !in_files {
                late.push((kind, file));
                continue;
            }
            if let Some(n) = &named {
                self.log.summary(format!("connor: weapon set {file} ({weapon}): named in {n}"));
            }
            let sections = read_set(self.game, self.world, &file);
            match sections.first().map(|s| s.name.clone()) {
                Some(name) => sets.push((sections, name, Some(file))),
                None => self.log.summary(format!("connor: weapon set {file} ({weapon}): not found")),
            }
        }
        (sets, late)
    }

    /// The movements Connor's Special state can play (M3 step 3i-7,
    /// `anim-scripts.md` rule 16), found in the world's scripts
    /// (`KQMonster::setState Connor special <list>`): his own beyond
    /// [`CONNOR_MOVEMENTS`] from `Conner.anm`, and those of the lists named
    /// by `AnimList=` (read from the world's archives, else `GAME/Kq`),
    /// loaded as `<list>/<movement>`. Their transitions are not used
    /// (logged); their cues are.
    fn special_movements(
        &mut self,
        anm: &[kq8_data::kq_text::Section],
        list: &str,
        palette: &[Rgb; 256],
        assets: &mut ConnorAssets,
        index_of: &mut BTreeMap<String, usize>,
    ) {
        use kq8_data::kq_text;
        // What the scripts ask for: (list file or None, movement word).
        let mut wanted: std::collections::BTreeSet<(Option<String>, String)> = Default::default();
        // Plain movement names (no `AnimList=`) not in `CONNOR_MOVEMENTS`, so
        // we also preload them from Connor's weapon lists (e.g. Swamp
        // `SWHNCHMN.CS` `setState Connor special kill2`).
        let mut plain_special: std::collections::BTreeSet<String> = Default::default();
        let mut lines = 0;
        for (_, text) in &self.all_scripts {
            for line in text.lines().map(|l| l.split('#').next().unwrap_or("")) {
                let words: Vec<&str> = line.split_whitespace().collect();
                let Some(i) = words.windows(3).position(|w| w[0] == "kqmonster::setstate" && w[1] == "connor" && w[2] == "special") else { continue };
                lines += 1;
                let items = words[i + 3..].join(",").replace('\'', "");
                let record = std::cell::RefCell::new(Vec::new());
                let resolve = |l: Option<&str>, w: &str| -> Option<&'static str> {
                    record.borrow_mut().push((l.map(str::to_string), w.to_string()));
                    Some("")
                };
                kq8_core::connor::special_steps(&items, &resolve);
                for (l, w) in record.into_inner() {
                    if l.is_none() && !CONNOR_MOVEMENTS.iter().any(|m| m.eq_ignore_ascii_case(&w)) {
                        plain_special.insert(w.clone());
                    }
                    wanted.insert((l, w));
                }
            }
        }
        // pushing.md rule 11g (Q173): a `KQPaddleObject` (Dead City's
        // `paddle2`, loaded by a script) plays these itself; no script
        // line names them.
        let paddle = self.load_targets.iter().any(|f| {
            self.world.load(f).and_then(Result::ok).is_some_and(|(_, bytes)| {
                kq_text::parse(&bytes).first().and_then(|s| s.get("classType")).is_some_and(|c| c.trim().eq_ignore_ascii_case(kq8_core::world::PADDLE_CLASS))
            })
        });
        if paddle {
            for m in ["pushccw", "pushcw", "pushoff", "pushoff2"] {
                wanted.insert((Some("padpush.anm".to_string()), m.to_string()));
            }
        }
        // ranged-weapons.md 8b (U-9c): the ThrowRock state plays his own
        // `throw` (Conner.anm movement 41) wherever a rock can be held.
        wanted.insert((None, crate::connor_view::ROCK_THROW.to_string()));
        // tile-puzzle.md rule 23 (U-8b): the Scales state plays these
        // itself; a script line only names the state.
        let scales = self.all_scripts.iter().any(|(_, text)| text.lines().any(|l| {
            let w: Vec<&str> = l.split('#').next().unwrap_or("").split_whitespace().collect();
            w.windows(3).any(|w| w[0] == "kqmonster::setstate" && w[1] == "connor" && w[2] == "scales")
        }));
        if scales {
            for m in crate::connor_view::SCALES_MOVEMENTS {
                wanted.insert((Some(crate::connor_view::SCALES_LIST.to_string()), m.to_string()));
            }
        }
        // objects.md "River controls" (U-10, Q193): `RiverControl` plays
        // `dipLock` / `dipShield` from `river.anm`; preload whenever present
        // because `place_connor` runs before `rivercon*.kq`.
        if self.world.load("river.anm").is_some() {
            for m in ["dipLock", "dipShield"] {
                wanted.insert((Some("river.anm".to_string()), m.to_string()));
            }
        }
        // pushing.md rule 13c (Batch 7): `KQPushTile` uses `tempush.anm` from code.
        if self.world.load("tempush.anm").is_some() {
            for m in ["tempush", "tempushf", "trypush", "trypushf"] {
                wanted.insert((Some("tempush.anm".to_string()), m.to_string()));
            }
        }
        // ranged-weapons.md 9 (U-11): any `KQWeepBolt::hurtAnim` not already
        // in CONNOR_MOVEMENTS.
        for (_, _, bytes) in self.world.entries_ending(".kq") {
            let Ok(bytes) = bytes else { continue };
            if let Some(hurt) = kq_text::parse(&bytes).first().and_then(kq8_data::characters::ProjectileKeys::from_section).and_then(|k| k.weep).and_then(|w| w.hurt_anim) {
                wanted.insert((None, hurt));
            }
        }
        // fighting.md rules 39-40 (M5 5c-5): the swings of each hand
        // weapon's list (Connor.kq's ShortAnimList); **stand-in**: only
        // these come from the weapon's list, the rest stays Conner.anm.
        if let Some(f) = &self.connor_fight {
            // 5d fix 10 (the user's check: the dagger's draw and sheath were
            // cut short): drawing starts with his own `away` (the hand to
            // the holster) and putting away ends with his own `out`, from
            // Conner.anm, in every world, not only where a script names them
            // (Swamp's sword and hammer had neither: the user's check).
            for m in ["away", "out"] {
                wanted.insert((None, m.to_string()));
            }
            for (_, file) in &f.short_lists {
                for m in kq8_core::fight::SWINGS {
                    wanted.insert((Some(file.clone()), m.to_string()));
                }
                // The swap (ranged-weapons.md rule 6, M5 5f-3); `away`
                // before a conversation (conversation.md rule 7).
                for m in ["draw", "undraw", "away", "away2", "out"] {
                    wanted.insert((Some(file.clone()), m.to_string()));
                }
            }
            // ranged-weapons.md rules 6, 20 (M5 5f-4): the ranged lists'
            // swap and shot.
            for (w, file) in &f.long_lists {
                if w.eq_ignore_ascii_case("NoRanged") {
                    continue;
                }
                for m in ["attack", "away", "away2", "out"] {
                    wanted.insert((Some(file.clone()), m.to_string()));
                }
                // azriel-hammer.md rules 1, 3 (M6 6b-3): the throw's wait
                // and catch.
                if w.eq_ignore_ascii_case("AzrielHammer") {
                    for m in ["wait", "catch"] {
                        wanted.insert((Some(file.clone()), m.to_string()));
                    }
                }
            }
            // ranged-weapons.md rule 10 + anim-scripts.md rule 16: preload
            // plain `setState Connor special <movement>` names across Connor's
            // weapon `.anm` lists (e.g. Swamp `SWHNCHMN.CS` `kill2`).
            for word in &plain_special {
                for (_, file) in &f.short_lists {
                    wanted.insert((Some(file.clone()), word.clone()));
                }
                for (w, file) in &f.long_lists {
                    if !w.eq_ignore_ascii_case("NoRanged") {
                        wanted.insert((Some(file.clone()), word.clone()));
                    }
                }
            }
            // ranged-weapons.md rule 9: preload optional `[movement]` names
            // passed to `KQConner::setDoMode <0|1|4> <movement>` (e.g. Swamp
            // `CHEST1.CS` `setDoMode 0 rise`).
            for (_, text) in &self.all_scripts {
                for line in text.lines().map(|l| l.split('#').next().unwrap_or("")) {
                    let words: Vec<&str> = line.split_whitespace().collect();
                    let Some(i) = words.iter().position(|w| w.eq_ignore_ascii_case("kqconner::setdomode")) else { continue };
                    let (Some(mode), Some(mv)) = (words.get(i + 1), words.get(i + 2)) else { continue };
                    let mv = mv.trim_matches(|c| c == '"' || c == '\'');
                    if mv.is_empty() {
                        continue;
                    }
                    match *mode {
                        "0" => {
                            for (_, file) in &f.short_lists {
                                wanted.insert((Some(file.clone()), mv.to_string()));
                            }
                        }
                        "1" => {
                            for (w, file) in &f.long_lists {
                                if !w.eq_ignore_ascii_case("NoRanged") {
                                    wanted.insert((Some(file.clone()), mv.to_string()));
                                }
                            }
                        }
                        "4" => {
                            wanted.insert((None, mv.to_string()));
                        }
                        _ => {}
                    }
                }
            }
        }
        // M6 6e-7: the portals' own lists (world-change.md rules 4, 20.3).
        for (file, anim) in &self.portal_movements {
            if !file.eq_ignore_ascii_case("conner.anm") {
                wanted.insert((Some(file.clone()), anim.clone()));
            }
        }
        // characters.md rule 22 (Q214): preload `.anm` files referenced by
        // `KQMonster::changeAnmFile Connor <file>` (e.g. temple2 `pushbk2.cs`
        // loading `hallight.anm`) so `setState Connor Special ...` and `EndLoop`
        // find their movements.
        let mut connor_alt_anms: std::collections::BTreeSet<String> = Default::default();
        for (_, text) in &self.all_scripts {
            for line in text.lines().map(|l| l.split('#').next().unwrap_or("")) {
                let words: Vec<&str> = line.split_whitespace().collect();
                if let [cmd, who, file, ..] = words.as_slice() {
                    if cmd.eq_ignore_ascii_case("kqmonster::changeanmfile")
                        && who.eq_ignore_ascii_case("connor")
                        && !file.eq_ignore_ascii_case("conner.anm")
                    {
                        let cleaned = file.trim_matches(|c| c == '"' || c == '\'');
                        if cleaned.to_ascii_lowercase().ends_with(".anm") {
                            connor_alt_anms.insert(cleaned.to_string());
                        }
                    }
                }
            }
        }
        let mut files: BTreeMap<String, Option<Vec<kq_text::Section>>> = BTreeMap::new();
        for f in connor_alt_anms {
            let sections = files.entry(f.clone()).or_insert_with(|| {
                let bytes = match self.world.load(&f) {
                    Some(Ok((_, b))) => Some(b),
                    _ => self.game.find(&format!("GAME/Kq/{f}")).and_then(|p| std::fs::read(p).ok()),
                };
                bytes.map(|b| kq_text::parse(&b))
            });
            if let Some(secs) = sections {
                if let Some(head) = secs.iter().find(|s| s.get("classType").is_some_and(|c| c.trim().eq_ignore_ascii_case("KQAnimLoopList"))) {
                    let count: usize = head.get("nMovement").and_then(|v| v.trim().parse().ok()).unwrap_or(0);
                    for i in 0..count {
                        if let Some(mv) = head.get(&format!("Movement{i}")).map(str::trim).filter(|s| !s.is_empty()) {
                            wanted.insert((Some(f.clone()), mv.to_string()));
                        }
                    }
                }
            }
        }
        // ropeandhook.md rule 13 (M6 6a-3): the rope list, in worlds whose
        // scripts have rope places.
        if self.all_scripts.iter().any(|(_, t)| t.to_ascii_lowercase().contains("kqconner::setrope")) {
            for m in kq8_core::rope::ROPE_MOVEMENTS {
                wanted.insert((Some(kq8_core::rope::ROPE_LIST.to_string()), m.to_string()));
            }
        }
        let mut loaded = Vec::new();
        let mut problems = Vec::new();
        for (file, word) in wanted {
            let (sections, list_name, loaded_name) = match &file {
                None => {
                    if CONNOR_MOVEMENTS.iter().any(|m| m.eq_ignore_ascii_case(&word)) {
                        continue;
                    }
                    (anm.to_vec(), list.to_string(), None)
                }
                Some(f) => {
                    let sections = files.entry(f.clone()).or_insert_with(|| {
                        let bytes = match self.world.load(f) {
                            Some(Ok((_, b))) => Some(b),
                            _ => self.game.find(&format!("GAME/Kq/{f}")).and_then(|p| std::fs::read(p).ok()),
                        };
                        bytes.map(|b| kq_text::parse(&b))
                    });
                    let Some(sections) = sections.clone() else {
                        problems.push(format!("{f}: not found"));
                        continue;
                    };
                    let Some(name) = sections.first().map(|s| s.name.clone()) else {
                        problems.push(format!("{f}: no section"));
                        continue;
                    };
                    (sections, name, Some(f.clone()))
                }
            };
            let mut with_ask = sections;
            with_ask.extend(kq_text::parse(format!("[ConnorAsks]\nanimLoops={list_name}\ncurrAnimName={word}\n").as_bytes()));
            let c = match kq8_data::objects::current_loop(&with_ask, with_ask.last().unwrap()) {
                Ok(Some(c)) if !c.fell_back => c,
                _ => {
                    problems.push(format!("{}: no movement {word}", file.as_deref().unwrap_or("Conner.anm")));
                    continue;
                }
            };
            // The movement's name as its list spells it.
            let spelled = with_ask
                .iter()
                .find(|s| s.name.eq_ignore_ascii_case(&list_name))
                .and_then(|s| s.get(&format!("Movement{}", c.movement)))
                .unwrap_or(&word)
                .to_string();
            let name = match &loaded_name {
                Some(f) => kq8_core::connor::special_movement_name(f, &spelled),
                None => spelled,
            };
            if assets.movements.iter().any(|m| m.name.eq_ignore_ascii_case(&name)) {
                continue;
            }
            let key = format!("{}|{}", c.shape.to_ascii_lowercase(), c.sequence.to_ascii_lowercase());
            let animation = match index_of.get(&key) {
                Some(&i) => i,
                None => {
                    self.log.quiet = true;
                    let a = load_animation(self.game, self.world, &c.shape, &c.sequence, palette, self.log);
                    self.log.quiet = false;
                    match a {
                        Ok(a) => {
                            assets.animations.push(a);
                            index_of.insert(key, assets.animations.len() - 1);
                            assets.animations.len() - 1
                        }
                        Err(e) => {
                            problems.push(format!("{name}: {} {}: {e}", c.shape, c.sequence));
                            continue;
                        }
                    }
                }
            };
            if !c.transitions.is_empty() {
                self.log.detail(format!("connor: special {name}: {} transition(s) not used", c.transitions.len()));
            }
            let a = &assets.animations[animation];
            self.log.detail(format!(
                "connor: special {name}: loop={} {} start {} speed {} repeat {} cut short {}: {} frames, {:.4} s, steps ({:.1}, {:.1}, {:.1}), cues {:?}",
                c.shape, c.sequence, c.start, c.speed, c.repeat, c.unknown != 0, a.frame_count, a.duration, a.step_sum[0], a.step_sum[1], a.step_sum[2], c.cues
            ));
            assets.movements.push(ConnorMovement {
                name: kq8_core::connor::intern(&name),
                animation,
                speed: c.speed,
                start: c.start,
                repeat: c.repeat,
                cut_short: c.unknown != 0,
                transitions: Vec::new(),
                cues: c.cues.clone(),
            });
            loaded.push(name);
        }
        self.log.summary(format!(
            "connor: special state (anim-scripts.md rule 16): {lines} setState lines in the scripts; {} movements loaded {loaded:?}; problems {problems:?}",
            loaded.len()
        ));
    }

    /// A door (M3 step 3a; docs/behaviour/doors.md): every movement with
    /// its cues and all frames of its shape (with their frame steps, which
    /// turn the door), and the keys clicking needs. Drawn and moved by
    /// `door_view.rs`, not as a still copy.
    fn place_door(&mut self, label: &str, file: &[kq8_data::kq_text::Section], p: kq8_data::objects::Placement, kind: Mover) {
        let chest = kind == Mover::Chest;
        let s = &file[0];
        let movements = match kq8_data::objects::movement_loops(file, s) {
            Ok(Some(m)) => m,
            Ok(None) => return,
            Err(e) => {
                self.log.summary(format!("door {label}[{}]: movements could not be read: {e}; not placed", p.name));
                return;
            }
        };
        let current = kq8_data::objects::current_loop(file, s).ok().flatten().map_or(0, |c| c.movement);
        let (game, world) = (self.game, self.world);
        let palette_name = self.palette_name.clone();
        let log = &mut *self.log;
        let palette = self.object_palette.get_or_insert_with(|| {
            log.quiet = true;
            let r = load_palette(world, Some(&palette_name), game, log);
            log.quiet = false;
            r
        });
        let palette = match palette {
            Ok(pal) => *pal,
            Err(e) => {
                let e = e.clone();
                self.log.summary(format!("door {label}[{}]: palette: {e}; not placed", p.name));
                return;
            }
        };
        let mut with_index = Vec::new();
        for (name, l) in movements {
            let key = format!("{}|{}", l.shape.to_ascii_lowercase(), l.sequence.to_ascii_lowercase());
            let index = match self.door_animation_index.get(&key) {
                Some(&i) => i,
                None => {
                    self.log.quiet = true;
                    let a = load_animation(game, world, &l.shape, &l.sequence, &palette, self.log);
                    self.log.quiet = false;
                    match a {
                        Ok(a) => {
                            self.door_animations.push(a);
                            self.door_animation_index.insert(key, self.door_animations.len() - 1);
                            self.door_animations.len() - 1
                        }
                        Err(e) => {
                            self.log.summary(format!("door {label}[{}]: movement {name}: {e}; door not placed", p.name));
                            return;
                        }
                    }
                }
            };
            for problem in l.cue_problems.iter().chain(&l.transition_problems) {
                self.log.detail(format!("door [{}]: {problem}", p.name));
            }
            with_index.push((name, l, index));
        }
        let text = |k: &str| s.get(k).map(|v| v.split(|c: char| c.is_whitespace() || c == '#').next().unwrap_or("").to_string());
        let number = |k: &str| s.number(k).and_then(Result::ok);
        // A chest's default type is its own (chests.md rule 2).
        let default_type = if chest { kq8_core::chest::CHEST_TYPE } else { kq8_core::collide::DEFAULT_TYPE };
        let (collider_type, problem_t) = collider_value(s, "colliderType", default_type);
        let (collider_mask, problem_m) = collider_value(s, "colliderMask", kq8_core::collide::DEFAULT_MASK);
        for problem in [problem_t, problem_m].into_iter().flatten() {
            self.log.summary(format!("door {label}[{}]: {problem}", p.name));
        }
        let shape = with_index.get(current).map_or(String::new(), |(_, l, _)| l.shape.clone());
        let chest = chest.then(|| {
            // chests.md rule 1.
            let f = |k: &str| number(k).map(|v| v as f32);
            let item_position = match (f("invLocX"), f("invLocY"), f("invLocZ")) {
                (Some(x), Some(y), Some(z)) => [x, y, z],
                _ => {
                    // Our choice: every chest in the data gives invLoc.
                    self.log.summary(format!("chest [{}]: no invLocX/Y/Z; the item would appear at the chest's own place", p.name));
                    p.position
                }
            };
            let remark = |prefix: &str| {
                let keys = ["Msg", "Noun", "Verb", "Case", "Seq", "End"].map(|k| number(&format!("{prefix}{k}")));
                keys.iter().any(Option::is_some).then(|| kq8_core::chest::Remark(keys.map(|v| v.unwrap_or(0.0) as i64)))
            };
            kq8_core::chest::ChestSettings {
                item: text("invItemTypeName").filter(|v| !v.is_empty()),
                quantity: number("invQuantity").map_or(1, |v| v as i64),
                item_position,
                item_angles: [f("invDirX").unwrap_or(0.0), f("invDirY").unwrap_or(0.0), f("invDirZ").unwrap_or(0.0)],
                take: remark("Take"),
                empty: remark("Empty"),
            }
        });
        let key_lc = p.name.to_ascii_lowercase();
        let is_chest = chest.is_some();
        let file_door_state = (!is_chest)
            .then(|| s.number("state").and_then(Result::ok))
            .flatten()
            .map(|v| kq8_core::door::DoorState::from_pers(v as i32));
        let initial_door_state = (!is_chest)
            .then(|| self.kept_doors.get(&key_lc).map(|d| d.state))
            .flatten()
            .or(file_door_state);
        let initial_chest = is_chest.then(|| self.kept_chests.get(&key_lc)).flatten();
        let initial_chest_state = initial_chest.map(|c| (c.state, c.remembered.clone()));
        let initial_chest_hidden = initial_chest.map(|c| c.hidden);
        let from_kept = self.kept_doors.contains_key(&key_lc)
            || self.kept_chests.contains_key(&key_lc)
            || self.kept_states.contains_key(&key_lc);
        let name_key = |k: &str| s.get(k).map(|v| v.trim().to_string());
        let door = DoorAssets {
            movements: with_index,
            current,
            anim_names: (name_key("currAnimName"), name_key("nextAnimName")),
            anim_pos: s.number("animPos").and_then(Result::ok).map(|v| v as f32),
            shape,
            script: text("script").filter(|v| !v.is_empty()),
            collider_type,
            collider_mask,
            accepts_inventory: text("acceptsInventory").filter(|v| !v.is_empty()),
            accept_all_items: number("acceptAllItems").is_some_and(|v| v != 0.0),
            too_far_away_action: number("tooFarAwayAction").map_or(0, |v| v as i64),
            do_not_point_at: number("doNotPointAt").is_some_and(|v| v != 0.0),
            bounds: None,
            placement: p,
            chest,
            initial_door_state,
            initial_chest_state,
            initial_chest_hidden,
            from_kept,
            object: kind == Mover::Object,
        };
        if let Some(v) = s.get("tooFar") {
            self.log.detail(format!("door [{}]: tooFar={v} not used (Q45 a)", door.placement.name));
        }
        let class = match kind {
            Mover::Door => "KQDoor (door, M3)",
            Mover::Chest => "KQChest (chest, M3)",
            Mover::Object => "KQAnimObject (scripted, clickable, M3 3e-5)",
        };
        *self.by_class.entry(class.into()).or_default() += 1;
        // So a later `move` reaches the door (F-1: newWorld.cs moves the
        // death halls' doors after loading them).
        if let Some(l) = self.located.get_mut(&door.placement.name.to_ascii_lowercase()) {
            l.drawn = Drawn::Door(self.doors.len());
        }
        self.doors.push(door);
    }

    /// An emitter (M3 step 3b-1; docs/behaviour/emitters.md): its keys and
    /// its particle model, loaded once like any object model.
    fn place_trap(&mut self, label: &str, s: &kq8_data::kq_text::Section, mut p: kq8_data::objects::Placement) {
        if p.position[2] == -1.0 || p.position[2] == -2.0 {
            let [x, y, z] = p.position;
            let (level, kind) = if z == -1.0 {
                (kq8_data::terrain::Level::Floor, "floor grid")
            } else {
                (kq8_data::terrain::Level::Surface, "surface")
            };
            match self.terrain.ground_at(level, x, y) {
                Some(g) => {
                    self.log.detail(format!("trap [{}]: locZ {z:.0} -> {kind} height {:.0}", p.name, g.height));
                    p.position[2] = g.height;
                }
                None => self.log.detail(format!("trap [{}]: locZ {z:.0} outside the {kind}; kept as {z:.0}", p.name)),
            }
        }
        let (mut settings, problem) = trap_settings_from_section(s, &p);
        if let Some(problem) = problem {
            self.log.detail(format!("trap [{}]: {problem}", p.name));
        }
        settings.rotation = kq8_data::objects::rotation(p.angles);
        let bounds = kq8_core::trap::rotate_bounds(settings.min, settings.max, &settings.rotation);
        self.log.detail(format!(
            "trap {label}[{}] at ({:.0}, {:.0}, {:.0}) angles ({:.3}, {:.3}, {:.3}): local box {:?}..{:?}, mask {:#x}, trapType {}, innerPercent {:?}, lookupCall {}, spirit damage {:?}, script {:?}",
            p.name, p.position[0], p.position[1], p.position[2], p.angles[0], p.angles[1], p.angles[2], settings.min, settings.max, settings.mask, settings.trap_type, settings.inner_percent, settings.lookup_call, settings.spirit_damage, settings.script
        ));
        let script = settings.script.clone();
        self.traps.push(settings);
        self.located.insert(p.name.to_ascii_lowercase(), Located { position: p.position, angles: p.angles, drawn: Drawn::Nothing });
        self.markers.push(Marker {
            name: p.name.clone(),
            class: p.class.clone().unwrap_or_else(|| "KQTrap".into()),
            script,
            kind: if p.class.as_deref().is_some_and(|c| c.eq_ignore_ascii_case("KQSpiriTrap")) {
                MarkerKind::DamageTrap
            } else {
                MarkerKind::GenericTrap
            },
            position: p.position,
            angles: [0.0; 3],
            rotated: false,
            bounds: Some(bounds),
            hazer_radii: None,
            anm: false,
        });
        if let Some(l) = self.located.get_mut(&p.name.to_ascii_lowercase()) {
            l.drawn = Drawn::Marker(self.markers.len() - 1);
        }
        *self.by_class.entry("KQTrap (trap, M3)".into()).or_default() += 1;
    }

    /// A `KQAudibleObject` (M3 step 3h-3, sound.md rules 43-44): its sound
    /// keys, its position as written; `deltaX/Y/Z` are not used ("Do not
    /// reproduce" 7). A marker at its position (no model).
    fn place_audible(&mut self, label: &str, s: &kq8_data::kq_text::Section, p: kq8_data::objects::Placement) {
        let num = |key: &str| s.get(key).and_then(|v| v.split_whitespace().next()?.parse::<f32>().ok());
        let file = s.get("soundFileName").map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        let Some(file) = file else {
            self.log.summary(format!("sound object {label}[{}]: no soundFileName; left out", p.name));
            return;
        };
        let placed = num("isSound3D").is_some_and(|v| v != 0.0);
        let (min, max) = (num("minDistance").unwrap_or(0.0), num("maxDistance").unwrap_or(0.0));
        self.log.summary(format!(
            "sound object {label}[{}] at ({:.0}, {:.0}, {:.0}): {file}, {}, min {min:.0} max {max:.0}",
            p.name,
            p.position[0],
            p.position[1],
            p.position[2],
            if placed { "placed (isSound3D=1)" } else { "plain (isSound3D=0)" }
        ));
        self.audibles.push(kq8_core::sound::Audible::new(&p.name, &file, placed, min, max, p.position));
        self.located.insert(p.name.to_ascii_lowercase(), Located { position: p.position, angles: [0.0; 3], drawn: Drawn::Nothing });
        self.markers.push(Marker {
            name: p.name.clone(),
            class: "KQAudibleObject".into(),
            script: None,
            kind: MarkerKind::Point,
            position: p.position,
            angles: [0.0; 3],
            rotated: false,
            bounds: None,
            hazer_radii: None,
            anm: false,
        });
        if let Some(l) = self.located.get_mut(&p.name.to_ascii_lowercase()) {
            l.drawn = Drawn::Marker(self.markers.len() - 1);
        }
        *self.by_class.entry("KQAudibleObject (sound object, M3 3h-3)".into()).or_default() += 1;
    }

    /// The music object (M3 step 3h-5, sound.md rule 57): `nMusic` tunes
    /// `music0` .. `music<n-1>`, bottom first. A marker at its position.
    fn place_music(&mut self, label: &str, s: &kq8_data::kq_text::Section, p: kq8_data::objects::Placement) {
        let n = s.get("nMusic").and_then(|v| v.split_whitespace().next()?.parse::<usize>().ok()).unwrap_or(0);
        let mut names = Vec::new();
        for i in 0..n {
            match s.get(&format!("music{i}")).map(str::trim).filter(|v| !v.is_empty()) {
                Some(v) => names.push(v.to_string()),
                None => self.log.summary(format!("music object {label}[{}]: no music{i}; left out", p.name)),
            }
        }
        self.log.summary(format!("music object {label}[{}]: nMusic={n}, tunes bottom first [{}]", p.name, names.join(", ")));
        if let Some(old) = &self.music {
            self.log.summary(format!("  NOTE a second music object; it replaces [{}]", old.object));
        }
        self.music = Some(kq8_core::music::Music::new(&p.name, &names));
        self.located.insert(p.name.to_ascii_lowercase(), Located { position: p.position, angles: [0.0; 3], drawn: Drawn::Nothing });
        self.markers.push(Marker {
            name: p.name.clone(),
            class: "KQMusic".into(),
            script: None,
            kind: MarkerKind::Point,
            position: p.position,
            angles: [0.0; 3],
            rotated: false,
            bounds: None,
            hazer_radii: None,
            anm: false,
        });
        if let Some(l) = self.located.get_mut(&p.name.to_ascii_lowercase()) {
            l.drawn = Drawn::Marker(self.markers.len() - 1);
        }
        *self.by_class.entry("KQMusic (music, M3 3h-5)".into()).or_default() += 1;
    }

    /// A `KQPointLight` (object-lighting.md rules 24, 25): kept by name with
    /// its light; a marker at the light's position (no model).
    fn place_point_light(&mut self, label: &str, s: &kq8_data::kq_text::Section, p: kq8_data::objects::Placement) {
        let mut lights = kq8_data::lights::Lights::default();
        lights.add_sections(label, std::slice::from_ref(s));
        for problem in &lights.problems {
            self.log.summary(format!("point light {label}[{}]: {problem}", p.name));
        }
        let Some(light) = lights.points.first().copied() else {
            self.log.summary(format!("point light {label}[{}]: not a point light (tsLightType not 2?); left out", p.name));
            return;
        };
        self.log.summary(format!(
            "point light {label}[{}] at ({:.0}, {:.0}, {:.0}), colour ({:.2}, {:.2}, {:.2}), Begin {:.0}, End {:.0}",
            p.name, light.position[0], light.position[1], light.position[2], light.colour[0], light.colour[1], light.colour[2], light.begin, light.end
        ));
        self.point_lights.push((p.name.clone(), light));
        self.located.insert(p.name.to_ascii_lowercase(), Located { position: light.position, angles: [0.0; 3], drawn: Drawn::Nothing });
        self.markers.push(Marker {
            name: p.name.clone(),
            class: "KQPointLight".into(),
            script: None,
            kind: MarkerKind::Point,
            position: light.position,
            angles: [0.0; 3],
            rotated: false,
            bounds: None,
            hazer_radii: None,
            anm: false,
        });
        if let Some(l) = self.located.get_mut(&p.name.to_ascii_lowercase()) {
            l.drawn = Drawn::Marker(self.markers.len() - 1);
        }
        *self.by_class.entry("KQPointLight (point light, M1 7c)".into()).or_default() += 1;
    }

    fn place_emitter(
        &mut self,
        label: &str,
        s: &kq8_data::kq_text::Section,
        p: &kq8_data::objects::Placement,
        load: &kq8_data::world_script::LoadKq,
    ) {
        let settings = kq8_data::effects::EmitterSettings::from_section(s);
        for problem in &settings.problems {
            self.log.summary(format!("emitter {label}[{}]: {problem}", p.name));
        }
        let written = kq8_data::objects::Placement::from_load(s, load).position;
        let shape = settings.shape.clone().and_then(|shape| {
            let key = shape.to_ascii_lowercase();
            match self.index_of.get(&key) {
                Some(slot) => *slot,
                None => {
                    let slot = self.load_shape(&shape, None, None, None, false);
                    self.index_of.insert(key, slot);
                    if slot.is_none() {
                        self.log.summary(format!("emitter {label}[{}]: particle model {shape} could not be loaded", p.name));
                    }
                    slot
                }
            }
        });
        self.emitters.push(EmitterAssets {
            name: p.name.clone(),
            written,
            position: p.position,
            settings,
            translucency: p.translucency,
            haze: (p.haze_solid, p.haze_multiplier),
            too_far: p.too_far,
            groups: [p.groups_always, p.groups_near, p.groups_far],
            shape,
            ground: [kq8_data::terrain::Level::Floor, kq8_data::terrain::Level::Surface]
                .map(|level| self.terrain.ground_at(level, p.position[0], p.position[1]).map(|g| g.height)),
        });
    }

    /// Preloads a `KQEmitter` `.kq` file referenced by a character (`KQDragonHead::fireFile`)
    /// so runtime attacks can spawn particles dynamically (`fighting.md` 7c, Batch 6).
    fn load_runtime_emitter(&mut self, file: &str) {
        let key = file.rsplit(['/', '\\']).next().unwrap_or(file).to_ascii_lowercase();
        if self.runtime_emitters.iter().any(|(k, _)| *k == key) {
            return;
        }
        let Some(Ok((_, bytes))) = self.world.load(&key) else {
            self.log.summary(format!("emitter template {file}: not found in world archives"));
            return;
        };
        let sections = kq8_data::kq_text::parse(&bytes);
        let Some(s) = sections.iter().find(|sec| sec.get("classType").is_some_and(|c| c.eq_ignore_ascii_case("KQEmitter"))) else {
            return;
        };
        let settings = kq8_data::effects::EmitterSettings::from_section(s);
        let p = kq8_data::objects::Placement::from_section(s);
        let shape = settings.shape.clone().and_then(|shape| {
            let skey = shape.to_ascii_lowercase();
            match self.index_of.get(&skey) {
                Some(slot) => *slot,
                None => {
                    let slot = self.load_shape(&shape, None, None, None, false);
                    self.index_of.insert(skey, slot);
                    slot
                }
            }
        });
        let name = s.name.clone();
        self.log.summary(format!("emitter template {key}: preloaded [{name}] shape {:?} follow {:?}", settings.shape, settings.follow));
        self.emitter_templates.push((key.clone(), name.clone()));
        self.runtime_emitters.push((
            key,
            EmitterAssets {
                name,
                written: p.position,
                position: p.position,
                settings,
                translucency: p.translucency,
                haze: (p.haze_solid, p.haze_multiplier),
                too_far: p.too_far,
                groups: [p.groups_always, p.groups_near, p.groups_far],
                shape,
                ground: [None, None],
            },
        ));
    }

    /// A movement's frames, loaded once per (model, loop, skin): its index
    /// in `object_animations`, `None` if it can't be loaded.
    fn movement_animation(&mut self, label: &str, name: &str, l: &kq8_data::objects::CurrentLoop, skin: Option<&(String, String)>) -> Option<usize> {
        let mut key = format!("{}|{}", l.shape.to_ascii_lowercase(), l.sequence.to_ascii_lowercase());
        if let Some((a, b)) = skin {
            key = format!("{key}|{}>{}", a.to_ascii_lowercase(), b.to_ascii_lowercase());
        }
        if let Some(i) = self.object_animation_index.get(&key) {
            return *i;
        }
        let loaded = self.object_palette().and_then(|palette| {
            self.log.quiet = true;
            let a = load_animation_skinned(self.game, self.world, &l.shape, &l.sequence, &palette, skin, self.log);
            self.log.quiet = false;
            a
        });
        let i = match loaded {
            Ok(a) => {
                self.object_animations.push(a);
                Some(self.object_animations.len() - 1)
            }
            Err(e) => {
                self.log.summary(format!("animated {label}: movement {name}: {} {}: {e}; drawn still", l.shape, l.sequence));
                None
            }
        };
        self.object_animation_index.insert(key, i);
        i
    }

    /// The object palette, loaded once.
    /// Batch 2 D-6 (`characters.md` rule 4a): the `newBmp` of every
    /// `KQObject::changeBmp <obj> <old> <new>` line in the world's scripts,
    /// read now so the swap can be drawn while playing.
    fn swap_looks(&mut self) -> Vec<(String, Look)> {
        let mut names: std::collections::BTreeSet<String> = self
            .all_scripts
            .iter()
            .flat_map(|(_, t)| t.lines())
            .filter_map(|l| {
                let w: Vec<&str> = l.split('#').next().unwrap_or("").split_whitespace().collect();
                (w.len() == 4 && w[0].eq_ignore_ascii_case("kqobject::changebmp")).then(|| w[3].to_string())
            })
            .collect();
        if !self.swamp_tiles.is_empty() {
            for t in kq8_core::swamp_tile::REVEAL_TEXTURES {
                names.insert(t.to_string());
            }
        }
        if self.has_lava_tiles {
            for t in ["lvtile01.bmp", "lvtile03.bmp", "lvtile05.bmp", "lvtile07.bmp", "lvtile11.bmp", "lvtile13.bmp", "lvtile17.bmp", "lvtile19.bmp"] {
                names.insert(t.to_string());
            }
        }
        let Ok(palette) = self.object_palette() else { return Vec::new() };
        self.log.quiet = true;
        let looks: Vec<(String, Look)> = names.iter().map(|n| (n.clone(), load_texture(self.world, self.game, n, &palette, self.log))).collect();
        self.log.quiet = false;
        let read = looks.iter().filter(|(_, l)| matches!(l, Look::Texture { .. })).count();
        self.log.summary(format!("changeBmp: {} picture(s) named by the scripts, {read} read: {:?} (characters.md rule 4a)", names.len(), names));
        looks
    }

    fn object_palette(&mut self) -> Result<[Rgb; 256], String> {
        let (game, world) = (self.game, self.world);
        let palette_name = self.palette_name.clone();
        let log = &mut *self.log;
        let palette = self.object_palette.get_or_insert_with(|| {
            log.quiet = true;
            let r = load_palette(world, Some(&palette_name), game, log);
            log.quiet = false;
            r
        });
        palette.clone()
    }

    /// Preloads `.anm` files referenced by `KQMonster::changeAnmFile <who> <file>`
    /// across world scripts (T4-7, stand-in pending `Q214`).
    fn load_alt_anms(&mut self) -> BTreeMap<String, Vec<(String, kq8_data::objects::CurrentLoop, usize)>> {
        let mut files: BTreeMap<String, String> = BTreeMap::new();
        for (_, text) in &self.all_scripts {
            for raw_line in text.lines() {
                let line = raw_line.split('#').next().unwrap_or("");
                for stmt in line.split(';') {
                    let mut words = stmt.split_whitespace();
                    let Some(cmd) = words.next() else { continue };
                    if cmd.eq_ignore_ascii_case("KQMonster::changeAnmFile") {
                        let Some(_who) = words.next() else { continue };
                        let Some(file) = words.next() else { continue };
                        let file = file.trim_matches('"').trim_matches('\'');
                        let key = file.rsplit(['/', '\\']).next().unwrap_or(file).to_ascii_lowercase();
                        if key.ends_with(".anm") {
                            files.entry(key).or_insert_with(|| file.to_string());
                        }
                    } else if cmd.eq_ignore_ascii_case("KQMonster::setState") {
                        let Some(who) = words.next() else { continue };
                        let Some(state) = words.next() else { continue };
                        if who.eq_ignore_ascii_case("connor") || !state.eq_ignore_ascii_case("special") {
                            continue;
                        }
                        for rest in words {
                            for token in rest.split(',') {
                                let t = token.trim().trim_matches('"').trim_matches('\'');
                                if t.len() >= 9 && t[..9].eq_ignore_ascii_case("animlist=") {
                                    let file = t[9..].trim();
                                    let key = file.rsplit(['/', '\\']).next().unwrap_or(file).to_ascii_lowercase();
                                    if key.ends_with(".anm") {
                                        files.entry(key).or_insert_with(|| file.to_string());
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        let mut out = BTreeMap::new();
        for (key, file) in files {
            let sections = read_set(self.game, self.world, &file);
            let Some(list_name) = sections.first().map(|s| s.name.clone()) else {
                self.log.summary(format!("changeAnmFile: {file}: not found or empty"));
                continue;
            };
            let mut stub = kq8_data::kq_text::Section::default();
            stub.name = "__change_anm__".to_string();
            stub.entries.push(("animLoops".to_string(), list_name));
            let mut combined = Vec::with_capacity(sections.len() + 1);
            combined.push(stub);
            combined.extend(sections);
            let listed = match kq8_data::objects::movement_loops(&combined, &combined[0]) {
                Ok(Some(m)) => m,
                Ok(None) => continue,
                Err(e) => {
                    self.log.summary(format!("changeAnmFile: {file}: {e}"));
                    continue;
                }
            };
            let mut movements = Vec::with_capacity(listed.len());
            let mut ok = true;
            for (name, l) in listed {
                match self.movement_animation(&format!("changeAnmFile:{file}"), &name, &l, None) {
                    Some(index) => movements.push((name, l, index)),
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok && !movements.is_empty() {
                self.log.summary(format!("changeAnmFile: preloaded {file} ({} movement(s))", movements.len()));
                out.insert(key, movements);
            }
        }
        out
    }

    /// The object just placed plays its movement (M3 step 3c): its loop's
    /// frames, loaded once per (model, loop).
    /// An animated object for `anim_view` and the script rules (3c, 3i-4):
    /// every movement's frames. If one can't be loaded the object is drawn
    /// still (as before for its current movement).
    fn place_animated(
        &mut self,
        label: &str,
        file: &[kq8_data::kq_text::Section],
        c: &kq8_data::objects::CurrentLoop,
        flags: Option<&str>,
        character: Option<CharacterAssets>,
        boulder: bool,
        lava_tile: bool,
        push_tile: Option<i32>,
    ) {
        let s = &file[0];
        let text = |k: &str| s.get(k).map(|v| v.split(|c: char| c.is_whitespace() || c == '#').next().unwrap_or("").to_string()).filter(|v| !v.is_empty());
        // A character's skin swap (characters.md rule 4) or an animated object's
        // `originalBmp`/`alternateBmp` keys (`temple3/order02..order09.kq`) gives its
        // own copies of the animations that use the swapped texture.
        let obj_skin = || Some((text("originalBmp")?, text("alternateBmp")?));
        let skin = character.as_ref().and_then(|c| c.skin.clone()).or_else(obj_skin);
        if character.is_none() {
            if let Some((ref old_bmp, ref new_bmp)) = skin {
                self.log.detail(format!("animated {label}: skin swap {old_bmp} -> {new_bmp} (originalBmp/alternateBmp)"));
            }
        }
        // Its mouth textures (rule 25).
        let mut lip_looks = Vec::new();
        if let Some(lips) = character.as_ref().and_then(|c| c.lips.clone()) {
            if let Ok(palette) = self.object_palette() {
                self.log.quiet = true;
                lip_looks = lips.shapes.iter().map(|n| n.as_ref().map(|n| load_texture(self.world, self.game, n, &palette, self.log))).collect();
                self.log.quiet = false;
            }
        }
        let listed = match kq8_data::objects::movement_loops(file, s) {
            Ok(Some(m)) => m,
            Ok(None) => return,
            Err(e) => {
                self.log.summary(format!("animated {label}: movements could not be read: {e}; drawn still"));
                return;
            }
        };
        let mut movements = Vec::with_capacity(listed.len());
        for (name, l) in listed {
            let Some(index) = self.movement_animation(label, &name, &l, skin.as_ref()) else { return };
            for problem in l.cue_problems.iter().chain(&l.transition_problems) {
                self.log.detail(format!("animated {label}: {problem}"));
            }
            if !l.transitions.is_empty() {
                // anim-scripts.md rule 4.2: no placed object has any (data);
                // characters play them (characters.md rule 20, M4 4d-11).
                let who = if character.is_some() { "a character's: played (characters.md rule 20)" } else { "on an object: played as for characters (anim-scripts.md rule 4.2 says none exist)" };
                self.log.summary(format!("animated {label}: movement {name} has transitions, {who}: {:?}", l.transitions.iter().map(|t| format!("{} -> {} via {} from {}", name, t.to, t.via, t.from)).collect::<Vec<_>>()));
            }
            movements.push((name, l, index));
        }
        // character-movement.md rules 15, 18 (M5 5a-6): the idle list's
        // fidgets, as `idle:<name>` after its own movements.
        if let Some(idle) = character.as_ref().and_then(|c| c.keys.idle_anim_file.clone()) {
            match self.read_anm(&idle) {
                Ok(list) => {
                    let file = kq8_data::kq_text::parse(&list.bytes);
                    let head = kq8_data::kq_text::Section { name: "idle".into(), entries: vec![("animLoops".to_string(), list.list.name.clone())] };
                    match kq8_data::objects::movement_loops(&file, &head) {
                        Ok(Some(listed)) => {
                            let mut names = Vec::new();
                            for (name, l) in listed {
                                if let Some(index) = self.movement_animation(label, &name, &l, skin.as_ref()) {
                                    names.push(name.clone());
                                    movements.push((format!("{}{name}", kq8_core::character_ai::IDLE_PREFIX), l, index));
                                }
                            }
                            self.character_lines.push(format!("{label}: idleAnimFile {idle}: fidgets {names:?} (character-movement.md rule 15)"));
                        }
                        Ok(None) => self.character_lines.push(format!("{label}: idleAnimFile {idle}: no movements")),
                        Err(e) => self.character_lines.push(format!("{label}: idleAnimFile {idle}: {e}")),
                    }
                }
                Err(e) => self.character_lines.push(format!("{label}: idleAnimFile {idle}: {e}; no fidgets")),
            }
        }
        // `flags` bit 8 (objects.md rule 4); a value that is not a whole
        // number counts as no flags.
        let flag_bits = flags.and_then(|f| f.trim().parse::<i64>().ok()).unwrap_or(0) as u32;
        let name_key = |k: &str| s.get(k).map(|v| v.trim().to_string());
        self.animated.push(AnimatedAssets {
            placed: self.placed.len() - 1,
            movements,
            current: c.movement,
            anim_names: (name_key("currAnimName"), name_key("nextAnimName")),
            anim_pos: s.number("animPos").and_then(Result::ok).map(|v| v as f32),
            random: flag_bits & kq8_core::anim::RANDOM_START != 0,
            script: text("script"),
            once: s.get("classType").is_some_and(|c| c.trim().eq_ignore_ascii_case("KQAnimOnce")),
            boulder,
            lava_tile,
            push_tile,
            initially_hidden: s.number("hidden").and_then(Result::ok).is_some_and(|v| v != 0.0),
            lip_looks,
            character,
        });
    }

    /// A character's `.anm` list (characters.md rule 6): the world's
    /// archives, else `GAME/Kq` (the search order 3i-7 uses for
    /// `AnimList=` files).
    fn read_anm(&mut self, name: &str) -> Result<LoadedAnm, String> {
        let bytes = match self.world.load(name) {
            Some(r) => r.map(|(_, b)| b)?,
            None => {
                let path = self.game.find(&format!("GAME/Kq/{name}")).ok_or("not found in the world or GAME/Kq")?;
                std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?
            }
        };
        let list = kq8_data::characters::AnimList::parse(&bytes)?;
        Ok(LoadedAnm { list, bytes })
    }

    /// `loadKQ monsters.kq` (characters.md rules 3, 4): each line's type
    /// (`GAME/Kq/Monstats.mtl`) names a file of the world, read as if
    /// loaded by `loadKQ`, then renamed and placed by the line. An unknown
    /// type makes nothing.
    /// `GAME/Kq/Monstats.mtl`, read once (characters.md rule 4).
    fn read_monster_types(&mut self) {
        use kq8_data::characters::MonsterTypes;
        if self.monster_types.is_none() {
            let types = match self.game.find("GAME/Kq/Monstats.mtl").map(std::fs::read) {
                Some(Ok(bytes)) => {
                    let (t, problems) = MonsterTypes::parse(&bytes);
                    for p in &problems {
                        self.log.summary(format!("characters: Monstats.mtl: {p}"));
                    }
                    t
                }
                _ => {
                    self.log.summary("characters: GAME/Kq/Monstats.mtl could not be read: no monster-list character is made");
                    MonsterTypes::default()
                }
            };
            self.monster_types = Some(types);
        }
    }

    /// One monster-list line (characters.md rule 4), from the world's
    /// list or (`unused`, K) a script's `KQMonster::add`. `false` when
    /// nothing was made.
    fn place_monster_line(&mut self, label: &str, line: kq8_data::characters::MonsterLine, load: &kq8_data::world_script::LoadKq, vars: &kq8_data::world_script::Vars, unused: bool) -> bool {
        let found = self.monster_types.as_ref().and_then(|t| t.find(&line.type_name)).map(|(t, folded)| (t.clone(), folded));
        let Some((kind, folded)) = found else {
            self.character_lines.push(format!("{label} {} {}: KQMonster::add - Monster type undefined ('{}'): nothing made", line.key, line.name, line.type_name));
            return false;
        };
        let bytes = match self.world.load(&kind.file) {
            Some(Ok(x)) => x,
            _ => {
                self.character_lines.push(format!("{label} {} {}: type {} file {} not in the world: nothing made", line.key, line.name, kind.name, kind.file));
                return false;
            }
        };
        self.list_files.insert(kind.file.to_ascii_lowercase());
        let from = format!("{label} {} (type {}{}, file {})", line.key, kind.name, if folded { ", matched ignoring capitals" } else { "" }, kind.file);
        let sub = kq8_data::world_script::LoadKq {
            file: kind.file.clone(),
            name: kq8_data::world_script::LoadName::Keep,
            position: None,
            angles: None,
            ignored_numbers: 0,
            from: from.clone(),
            line: load.line,
            inside_if: load.inside_if,
        };
        self.pending_line = Some(PendingLine {
            wander: line.movement.or(kind.movement.clone()),
            birth_delay: line.birth_delay.or(kind.birth_delay),
            type_name: kind.name.clone(),
            kind: kind.clone(),
            line,
            from,
        });
        self.adding = unused;
        self.place(&sub, Some(bytes), unused, vars);
        self.adding = false;
        self.pending_line = None;
        true
    }

    /// K (characters.md rule 3): every `KQMonster::add` line of the
    /// world's scripts, its words joined with tabs and read as one
    /// monster-list line, prepared hidden as a prototype named
    /// `<name>@add` (K-1), copied by each add. A name prepared
    /// twice (Dead City's `spiritW` in `weeper.cs` and `weeperup.cs`) is
    /// made once.
    fn prepare_script_adds(&mut self, vars: &kq8_data::world_script::Vars) {
        self.read_monster_types();
        let mut lines = Vec::new();
        for (script, text) in &self.all_scripts {
            for (n, raw) in text.lines().enumerate() {
                let words: Vec<&str> = raw.split_whitespace().collect();
                if words.first().is_some_and(|w| w.eq_ignore_ascii_case("KQMonster::add")) && words.len() > 2 {
                    lines.push((script.clone(), n + 1, words[1..].join("\t")));
                }
            }
        }
        let mut done: Vec<String> = Vec::new();
        for (script, n, joined) in lines {
            let key = format!("{script} line {n}");
            let mut line = match kq8_data::characters::MonsterLine::parse(&key, &joined) {
                Ok(l) => l,
                Err(e) => {
                    self.character_lines.push(format!("KQMonster::add in {key}: {e}; not prepared"));
                    continue;
                }
            };
            if done.iter().any(|d| d.eq_ignore_ascii_case(&line.name)) {
                self.character_lines.push(format!("KQMonster::add in {key}: {} already prepared", line.name));
                continue;
            }
            done.push(line.name.clone());
            // K-1: the prototype's own name, never a live one.
            let name = line.name.clone();
            line.name = format!("{name}{}", kq8_core::world::ADD_PROTOTYPE);
            let load = kq8_data::world_script::LoadKq {
                file: String::new(),
                name: kq8_data::world_script::LoadName::Keep,
                position: None,
                angles: None,
                ignored_numbers: 0,
                from: key.clone(),
                line: n,
                inside_if: true,
            };
            if self.place_monster_line(&key, line, &load, vars, true) {
                self.character_lines.push(format!("KQMonster::add in {key}: {name}'s prototype prepared, hidden; each add copies it (K-1)"));
            }
        }
    }

    fn place_monster_list(&mut self, label: &str, file: &[kq8_data::kq_text::Section], load: &kq8_data::world_script::LoadKq, vars: &kq8_data::world_script::Vars) {
        use kq8_data::characters::MonsterList;
        let (list, problems) = MonsterList::from_section(&file[0]);
        for p in &problems {
            self.log.summary(format!("characters: {label}: {p}"));
        }
        self.read_monster_types();
        let mut made = 0;
        for line in list.lines {
            made += usize::from(self.place_monster_line(label, line, load, vars, false));
        }
        self.log.summary(format!("characters: {label}: {made} of {:?} monster-list lines placed (characters.md rule 4)", list.declared));
    }

    fn skipped_map(&mut self, unused: bool) -> &mut BTreeMap<String, usize> {
        if unused { &mut self.unused_skipped } else { &mut self.skipped }
    }

    /// Loads a model or building once; `None` if it fails.
    fn load_shape(
        &mut self,
        shape: &str,
        material_list: Option<&str>,
        start: StartAt,
        alt_dil: Option<&str>,
        using_alt: bool,
    ) -> Option<usize> {
        // Per-model lines go to the file only.
        self.log.quiet = true;
        let r = if shape.to_ascii_lowercase().ends_with(".dig") {
            let (world, game) = (self.world, self.game);
            let log = &mut *self.log;
            let palette = self.interior_palette.get_or_insert_with(|| {
                let name = world_palette_name(world, "interiorPalette").unwrap_or_else(|| format!("{}.ppl", world.name));
                log.summary(format!("buildings: palette {name} (KQWorld::interiorPalette)"));
                load_palette(world, Some(&name), game, log)
            });
            match palette {
                Ok(pal) => load_building(game, world, shape, material_list.unwrap_or_default(), pal, alt_dil, using_alt, log),
                Err(e) => Err(e.clone()),
            }
        } else {
            load_model(self.game, self.world, shape, Some(&self.palette_name), start, self.log)
        };
        self.log.quiet = false;
        match r {
            Ok(m) => {
                self.shapes.push((shape.to_string(), m));
                Some(self.shapes.len() - 1)
            }
            Err(e) => {
                self.log.detail(format!("model {shape} failed: {e}"));
                None
            }
        }
    }

    fn load_item_shape(&mut self, shape: &str) -> Option<usize> {
        let key = shape.to_ascii_lowercase();
        match self.index_of.get(&key) {
            Some(slot) => *slot,
            None => {
                let slot = self.load_shape(shape, None, None, None, false);
                self.index_of.insert(key, slot);
                slot
            }
        }
    }

    /// Summary lines, then the result.
    /// Loads the model of every item type that can appear in this world:
    /// those the start-up scripts made, those the world's scripts make or
    /// throw (`KQMonster::inventory`, `give`, `KQObject::tossItems`), those
    /// its chests hold (`invItemTypeName`), plus any remaining equipment models
    /// present in this world or `GAME/Common` (so `give` or carried items
    /// render when swapped or dropped). Returns `IDName` -> model, and the
    /// lines for `items.log`.
    fn item_models(&mut self, script: &kq8_data::world_script::ScriptRun) -> (BTreeMap<String, usize>, Vec<String>) {
        let mut named: Vec<String> = self.items.objects.iter().map(|o| o.kind.clone()).collect();
        // U-10 (`objects.md` "River controls"): rusted items created when
        // Connor dips his BrokenShield or IronLock.
        if !self.river_controls.is_empty() {
            named.push("INVITEM_RustedBrokenShield".into());
            named.push("INVITEM_RustedLock".into());
        }
        // fighting.md rule 31 (M5 5c-8): what the fighters drop.
        named.extend(self.drop_kinds.iter().cloned());
        // Carried/world item kinds from a restored save or journey.
        named.extend(self.extra_item_kinds.iter().cloned());
        for (_, text) in &self.all_scripts {
            for line in text.lines() {
                let w: Vec<&str> = line.split('#').next().unwrap_or("").split_whitespace().collect();
                // anim-scripts.md rule 16 (Q167; C-3): `Inv <item>` in a
                // Special list (`...,hdthree,inv,smcrossbow'`).
                let words: Vec<&str> = line.split('#').next().unwrap_or("").split([',', ' ', '\t', '\'', '"']).filter(|x| !x.is_empty()).collect();
                if w.first().is_some_and(|c| *c == "kqmonster::setstate") {
                    named.extend(words.windows(2).filter(|p| p[0] == "inv").map(|p| p[1].to_string()));
                }
                match w.first().copied() {
                    Some("kqmonster::inventory") => named.extend(w.get(2).map(|s| s.to_string())),
                    Some("give") => named.extend(w.get(1).map(|s| s.to_string())),
                    // U-9a: `rockHit.cs` lays a rock.
                    Some("kqmonster::dropitem") => named.extend(w.get(2).map(|s| s.to_string())),
                    Some("kqobject::tossitems") => named.extend(w.get(3).into_iter().flat_map(|v| v.split(',')).map(str::to_string)),
                    _ => {}
                }
            }
        }
        for (_, _, bytes) in self.world.entries_ending(".kq") {
            let Ok(bytes) = bytes else { continue };
            for s in kq8_data::kq_text::parse(&bytes) {
                named.extend(s.get("invItemTypeName").map(str::to_string));
            }
        }
        // ranged-weapons.md rule 21 (M5 5f-4): the bolt files of the ranged
        // weapons that can appear here, and their shapes; also those of
        // every other ranged weapon whose file this world has, for a
        // console `give` (azriel-hammer.md rule 10: Daventry's
        // `prhammer.kq`; M6 6b-3).
        let mut ranged: Vec<(String, String)> = named
            .iter()
            .filter_map(|n| self.items.kind(n.strip_prefix("invitem_").unwrap_or(n)))
            // U-9b (ranged-weapons.md 8b): the rock's `prrock.kq` too.
            .filter(|t| t.category == "LongWeapon" || t.category == "Rock")
            .filter_map(|t| Some((t.name.clone(), t.extra.clone()?)))
            .collect();
        for t in self.items.types.types.iter().filter(|t| t.category == "LongWeapon") {
            if let Some(file) = t.extra.clone().filter(|f| !ranged.iter().any(|(_, r)| r.eq_ignore_ascii_case(f)) && matches!(self.world.load(f), Some(Ok(_)))) {
                ranged.push((t.name.clone(), file));
            }
        }
        for (kind, file) in ranged {
            if let Some(shape) = self.load_projectile(&file, &format!("Connor's {kind}")) {
                self.load_corpse_shape(&shape, &kind);
            }
        }
        // potions.md rule 20 (M5 5g-4): the shield's orbits. The game tries
        // `orbit1.kq`, `orbit2.kq` and `orbit3.kq`; all three are in
        // `GAME/Kq` (the note said only the first exists: Q145), the same
        // shield 2.09 rad apart.
        for n in 1..=3 {
            let file = format!("orbit{n}.kq");
            let bytes = match self.world.load(&file) {
                Some(Ok((_, b))) => Some(b),
                _ => self.game.find(&format!("GAME/Kq/{file}")).and_then(|p| std::fs::read(p).ok()),
            };
            match bytes.and_then(|b| kq8_data::kq_text::parse(&b).first().and_then(kq8_data::characters::OrbitKeys::from_section)) {
                Some(k) => {
                    let slot = k.shape.clone().and_then(|s| {
                        self.load_corpse_shape(&s, &format!("orbit{n}"));
                        self.corpse_shapes.get(&s.to_ascii_lowercase()).copied()
                    });
                    self.item_lines.push(format!("{file}: shape {:?} (model slot {slot:?}), radius {}, start {:?}, step {:?} rad per update, z offset {}, translucency {} (potions.md rule 20)", k.shape, k.radius, k.start_angle, k.step_angle, k.z_offset, k.translucency));
                    self.orbit.push((k, slot));
                }
                None => self.item_lines.push(format!("{file} not found or not a KQOrbitObj: no orbit from it (potions.md rule 20)")),
            }
        }
        let mut shapes = BTreeMap::new();
        let mut failed = Vec::new();
        let mut unknown = std::collections::BTreeSet::new();
        for name in named {
            // The scripts' text was lower-cased (`all_scripts`), so the
            // exact `INVITEM_` of rule 2 is gone: strip it to look up.
            let name = name.strip_prefix("invitem_").map_or(name.clone(), str::to_string);
            let Some(t) = self.items.kind(&name).cloned() else {
                if !name.starts_with('$') {
                    unknown.insert(name);
                }
                continue;
            };
            let failure = format!("{} ({})", t.name, t.shape);
            if shapes.contains_key(&t.name) || failed.contains(&failure) {
                continue;
            }
            let slot = self.load_item_shape(&t.shape);
            match slot {
                Some(i) => {
                    shapes.insert(t.name.clone(), i);
                }
                // Models are looked up in this world and `GAME/Common`
                // only (as objects').
                None => failed.push(failure),
            }
        }
        // Preload any remaining equipment models that exist in this world or
        // `GAME/Common` (same pattern as console-given ranged weapons above),
        // so equipment given via console `give` or carried from another world
        // renders when swapped onto a shop shelf or dropped in the world.
        for (name, shape) in extra_equipment_types(&self.items.types.types, &shapes) {
            if model_shape(self.game, self.world, &shape).is_ok() {
                if let Some(i) = self.load_item_shape(&shape) {
                    shapes.insert(name, i);
                }
            }
        }
        // fighting.md rule 31a, anim-scripts.md rule 16 (C-1): each item
        // model's part `body` in the frame it is drawn with, for laying
        // the item on a model part.
        let mut bodies = Vec::new();
        let mut no_body = Vec::new();
        for kind in shapes.keys() {
            let Some(t) = self.items.kind(kind) else { continue };
            let found = model_shape(self.game, self.world, &t.shape).ok().and_then(|(_, shape, _)| shape.part_transforms(shape.rest_sequence()).into_iter().find(|(n, _)| n.eq_ignore_ascii_case("body")));
            match found {
                Some((_, b)) => bodies.push((t.shape.clone(), b)),
                None => no_body.push(t.shape.clone()),
            }
        }
        bodies.sort_by(|a, b| a.0.cmp(&b.0));
        bodies.dedup_by(|a, b| a.0.eq_ignore_ascii_case(&b.0));
        no_body.sort();
        no_body.dedup();
        self.item_lines.push(format!("item models: part body read for {} shapes; none in {no_body:?} (their own origin is laid instead; fighting.md rule 31a, anim-scripts.md rule 16)", bodies.len()));
        self.items.set_bodies(bodies);
        let it = &self.items.objects;
        let mut lines = std::mem::take(&mut self.item_lines);
        let summary = format!(
            "items: start-up scripts: {} item lines ({} inside if-blocks, run anyway); {} items made: {} in the world ({} hidden), {} carried; models for {} types; failed {failed:?}; names not in the type list: {unknown:?}",
            script.item_commands,
            script.item_commands_inside_if,
            it.len(),
            it.iter().filter(|o| o.in_world()).count(),
            it.iter().filter(|o| o.hidden).count(),
            it.iter().filter(|o| !o.in_world()).count(),
            shapes.len()
        );
        self.log.summary(&summary);
        lines.insert(0, summary);
        lines.push(format!("item types with a model here: {:?}", shapes.keys().collect::<Vec<_>>()));
        (shapes, lines)
    }

    fn finish(mut self) -> Objects {
        let alt_anms = self.load_alt_anms();
        let swap_looks = self.swap_looks();
        let log = self.log;
        // Check from the numbers: lowest point of each placed model vs ground.
        let mut gaps = Vec::new();
        for (p, i, _) in self.placed.iter().filter(|x| !x.2) {
            let t = p.transform();
            let lowest = self.shapes[*i]
                .1
                .groups
                .iter()
                .flat_map(|g| g.triangles.iter().flat_map(|tri| tri.positions))
                .map(|v| t.apply(v)[2])
                .fold(f32::INFINITY, f32::min);
            let ground = self.terrain.floor_at(p.position[0], p.position[1]).map(|g| g.height);
            let gap = ground.map(|h| lowest - h);
            log.detail(format!(
                "object [{}] class={} shape={} at ({:.0}, {:.0}, {:.0}) angles=({:.2}, {:.2}, {:.2}) lowest_point={lowest:.0} ground={} gap={}",
                p.name,
                p.class.as_deref().unwrap_or("?"),
                self.shapes[*i].0,
                p.position[0],
                p.position[1],
                p.position[2],
                p.angles[0],
                p.angles[1],
                p.angles[2],
                ground.map_or("none".into(), |h| format!("{h:.0}")),
                gap.map_or("-".into(), |g| format!("{g:.0}"))
            ));
            if let Some(g) = gap {
                gaps.push(g);
            }
        }
        let count = |f: &dyn Fn(f32) -> bool| gaps.iter().filter(|g| f(**g)).count();
        log.summary(format!(
            "objects: {} loaded objects, {} placed using {} different models; skipped: {:?}",
            self.sections,
            self.placed.len() - self.unused_placed,
            self.shapes.len(),
            self.skipped
        ));
        log.summary(format!(
            "  unused objects (in .kq files no start-up script loads; shown with key H): {} placed; skipped: {:?}",
            self.unused_placed, self.unused_skipped
        ));
        log.summary(format!("  placed per class: {:?}", self.by_class));
        let hidden: Vec<&str> =
            self.placed.iter().filter(|(p, _, unused)| !unused && !p.drawn()).map(|(p, _, _)| p.name.as_str()).collect();
        log.summary(format!(
            "  hidden (Q18): {:?}; placed but hidden at the start (shown with key H): {} {hidden:?}",
            self.hidden_values,
            hidden.len()
        ));
        log.summary(format!("  loaded objects with position keys missing (taken as 0, Q19): {:?}", self.missing_loc_counts));
        log.summary(format!(
            "  .kq values that are $variables: {:?}; loadKQ lines with extra numbers ignored (Q20 e): {}; move lines: {:?}",
            self.kq_variables, self.ignored_numbers, self.move_notes
        ));
        log.summary(format!("  files where several sections have a position (first used): {}", self.several_positions));
        log.summary(format!(
            "  put on the ground by a loadKQ z of -1/-2: {}; raised onto the ground (keepOnGround): {}; animated objects without a usable currAnimName (movement 0 used): {}; 'flags' values: {:?}",
            self.on_ground_marker, self.raised, self.fell_back, self.flag_values
        ));
        log.summary(format!(
            "  lowest point minus ground: within 50 units={} 50..500 above={} more than 500 above={} 50..500 below={} more than 500 below={}",
            count(&|g| g.abs() <= 50.0),
            count(&|g| g > 50.0 && g <= 500.0),
            count(&|g| g > 500.0),
            count(&|g| (-500.0..-50.0).contains(&g)),
            count(&|g| g < -500.0)
        ));
        log.summary(format!(
            "  invisible objects (markers, key H): {} with no model ({} boxed), {} characters in .anm files",
            self.markers.iter().filter(|m| !m.anm).count(),
            self.markers.iter().filter(|m| m.bounds.is_some()).count(),
            self.markers.iter().filter(|m| m.anm).count()
        ));
        for m in &self.markers {
            let box_info = m.bounds.map_or(String::new(), |(lo, hi)| format!(", box {lo:?}..{hi:?}{}", if m.rotated { " (rotated)" } else { "" }));
            log.detail(format!(
                "marker [{}] class={} [{}] at ({:.0}, {:.0}, {:.0}){box_info}{}",
                m.name, m.class, m.kind.label(), m.position[0], m.position[1], m.position[2], if m.anm { " (.anm character)" } else { "" }
            ));
        }
        // The camera object the world script loads (`cam3rd.kq`, named
        // KQCamera): where the following camera starts (Q27 d).
        let camera_start = self.located.get("kqcamera").map(|l| l.position);
        // Building colliders, placed exactly as drawn (connor-physics.md
        // "Against a building").
        let mut buildings = Vec::new();
        let mut building_types = Vec::new();
        let mut building_clicks = Vec::new();
        let mut footsounds = BTreeMap::new();
        let mut digs: BTreeMap<String, Option<kq8_data::building::Building>> = BTreeMap::new();
        for (k, (p, i, unused)) in self.placed.iter().enumerate() {
            let shape = &self.shapes[*i].0;
            if *unused || !shape.to_ascii_lowercase().ends_with(".dig") {
                continue;
            }
            let dig = digs.entry(shape.to_ascii_lowercase()).or_insert_with(|| {
                let bytes = self.world.load(shape)?.ok()?;
                kq8_data::building::Building::parse(&bytes.1).ok()
            });
            let Some(dig) = dig else {
                log.summary(format!("collision: [{}] {shape} could not be read; no collider", p.name));
                continue;
            };
            let placement = kq8_core::collide::Placement { rotation: kq8_data::objects::rotation(p.angles), position: p.position };
            let c = kq8_core::collide::BuildingCollider::new(&p.name, dig, placement);
            log.detail(format!(
                "collision: building [{}] {shape}: {} nodes, {} leaves, world box ({:.0}, {:.0}, {:.0})..({:.0}, {:.0}, {:.0})",
                p.name,
                dig.nodes.len(),
                dig.leaf_flags.len(),
                c.world_min[0],
                c.world_min[1],
                c.world_min[2],
                c.world_max[0],
                c.world_max[1],
                c.world_max[2]
            ));
            let info = &self.collision[k];
            building_clicks.push(kq8_core::world::ActiveBuilding {
                name: p.name.clone(),
                collision_type: info.collider_type,
                script: info.script.clone(),
                accepts_inventory: info.accepts_inventory.clone(),
                accept_all_items: info.accept_all_items,
                too_far_away_action: info.too_far_away_action,
                do_not_point_at: info.do_not_point_at,
                bounds: c.bounds,
                placement: c.placement,
            });
            footsounds.insert(p.name.to_ascii_lowercase(), info.footsound_type);
            if let Some(n) = info.footsound_type {
                log.summary(format!("footsteps: building [{}] footsoundType={n} (sound.md rule 39)", p.name));
            }
            buildings.push(c);
            building_types.push(info.collider_type);
        }
        log.summary(format!("collision: {} building colliders", buildings.len()));
        let (objects, clickables, view_boxes, dormant_colliders) = object_colliders(self.game, &self.shapes, &self.placed, &self.collision, &self.markers, (&self.dormant_monsters, &self.dormant), log);
        // M5 5d-3: the templates, with their boxes from BOUNDS.KQ.
        let table = self.game.find("GAME/patch/BOUNDS.KQ").and_then(|p| std::fs::read(p).ok()).map(|b| kq8_data::bounds::BoundingBoxes::parse(&b).0);
        let templates: Vec<TemplateAssets> = self
            .template_files
            .iter()
            .map(|(file, k)| {
                let (p, _, _) = &self.placed[*k];
                let info = &self.collision[*k];
                let bounds = table.as_ref().and_then(|t| t.lookup(&info.shape.to_ascii_lowercase()).or_else(|| t.lookup(&p.name))).map(|e| (e.min, e.max));
                let animated = self.animated.iter().any(|a| a.placed == *k);
                log.summary(format!(
                    "template {file}: [{}] {}, script {:?}, box {bounds:?}, type 0x{:X} mask 0x{:X}",
                    p.name,
                    if animated { "animated" } else { "still" },
                    info.script,
                    info.collider_type,
                    info.collider_mask
                ));
                TemplateAssets {
                    file: file.clone(),
                    placed: *k,
                    name: p.name.clone(),
                    script: info.script.clone(),
                    bounds,
                    collider_type: info.collider_type,
                    collider_mask: info.collider_mask,
                    accepts_inventory: info.accepts_inventory.clone(),
                    accept_all_items: info.accept_all_items,
                    too_far_away_action: info.too_far_away_action,
                    do_not_point_at: info.do_not_point_at,
                    gravity: info.gravity.clone(),
                    animated,
                }
            })
            .collect();
        let not_blocking: Vec<String> = buildings
            .iter()
            .zip(&building_types)
            .filter(|(_, t)| *t & VIEW_BLOCKING == 0)
            .map(|(b, t): (&kq8_core::collide::BuildingCollider, &u32)| format!("{} ({t:#x})", b.name))
            .collect();
        log.summary(format!(
            "camera view blockers: {} of {} buildings (not: {not_blocking:?}), {} object boxes (bit 0x8 or 0x1000) {:?}, plus doors as they stand",
            buildings.len() - not_blocking.len(),
            buildings.len(),
            view_boxes.len(),
            view_boxes.iter().map(|b| b.name.as_str()).collect::<Vec<_>>()
        ));
        let mut doors = self.doors;
        door_bounds(self.game, &mut doors, log);
        // Emitters follow any `move` of their object.
        let mut emitters = self.emitters;
        for e in &mut emitters {
            if let Some(l) = self.located.get(&e.name.to_ascii_lowercase()) {
                e.position = l.position;
            }
        }
        let mut traps = self.traps;
        for t in &mut traps {
            if let Some(l) = self.located.get(&t.name.to_ascii_lowercase()) {
                t.position = l.position;
            }
        }
        let mut river_controls = self.river_controls;
        for r in &mut river_controls {
            if let Some(l) = self.located.get(&r.name.to_ascii_lowercase()) {
                r.placement = kq8_core::collide::Placement { rotation: kq8_data::objects::rotation(l.angles), position: l.position };
            }
        }
        let mut hazers = self.hazers;
        for h in &mut hazers {
            if let Some(l) = self.located.get(&h.name.to_ascii_lowercase()) {
                h.position = l.position;
            }
        }
        // Monsters where the start-up scripts' `move` left them.
        let mut monsters = self.monsters;
        for m in &mut monsters {
            if let Some(l) = self.located.get(&m.name.to_ascii_lowercase()) {
                m.position = l.position;
            }
        }
        let mut object_launchers = self.object_launchers;
        for l in &mut object_launchers {
            if let Some(loc) = self.located.get(&l.name.to_ascii_lowercase()) {
                l.base.position = loc.position;
                l.base.rotation = kq8_data::objects::rotation(loc.angles);
            }
        }
        let mut known: Vec<String> = self.located.keys().cloned().collect();
        known.extend(self.markers.iter().map(|m| m.name.to_ascii_lowercase()));
        known.extend(self.animators.iter().map(|(n, _)| n.to_ascii_lowercase()));
        let shadow_world_mask = self.shadow_world_mask.unwrap_or_else(|| {
            crate::menu_view::read_user_or_game(&self.game, "Options.cs")
                .and_then(|b| kq8_data::characters::shadow_mask_setting(&b))
                .unwrap_or(kq8_data::characters::BUILT_IN_SHADOW_MASK)
        });
        Objects {
            map: self.map,
            shadow_world_mask,
            allow_shadows: self.allow_shadows,
            allow_shadows_explicit: None,
            shapes: self.shapes,
            placed: self.placed,
            markers: self.markers,
            connor: self.connor,
            camera_start,
            buildings,
            building_types,
            building_clicks,
            view_boxes,
            objects,
            doors,
            door_animations: self.door_animations,
            clickables,
            known,
            vars: Default::default(),
            scripts: Vec::new(),
            attack_dist: self.attack_dist,
            connor_stats: self.connor_stats,
            connor_immunities: self.connor_immunities,
            connor_fight: self.connor_fight,
            connor_inventory: self.connor_inventory,
            connor_start: self.connor_start,
            object_stats: self.object_stats,
            monsters,
            dormant_monsters: self.dormant_monsters,
            talk: None,
            game_bounds: match self.game.find("GAME/patch/BOUNDS.KQ").map(std::fs::read) {
                Some(Ok(bytes)) => Some(kq8_data::bounds::BoundingBoxes::parse(&bytes).0),
                _ => None,
            },
            emitters,
            runtime_emitters: self.runtime_emitters,
            emitter_templates: self.emitter_templates,
            catchers: self.catchers,
            traps,
            conv_infos: self.conv_infos,
            audibles: self.audibles,
            dormant: self.dormant,
            reloadable_live: self.reloadable_live,
            dormant_traps: self.dormant_traps,
            dormant_colliders,
            con_collision: self.con_collision,
            added: self.added,
            templates,
            trap_templates: self.trap_templates,
            music: self.music,
            footsounds,
            point_lights: self.point_lights,
            animators: self.animators,
            animated: self.animated,
            alt_anms,
            object_animations: self.object_animations,
            pack: None,
            items: Default::default(),
            item_shapes: BTreeMap::new(),
            corpse_shapes: self.corpse_shapes,
            projectiles: self.projectiles,
            orbit: self.orbit,
            reveal_objects: self.reveal_objects,
            swap_looks,
            portals: self.portals,
            portal_files: self.portal_files,
            item_lines: Vec::new(),
            character_lines: self.character_lines,
            ground: None,
            max_monsters: None,
            damage_timers: Vec::new(),
            river_controls,
            hazers,
            swamp_tiles: self.swamp_tiles,
            object_launchers,
            object_ouch_sounds: self.object_ouch_sounds,
            aliases: Vec::new(),
            not_starting_help: crate::talk_view::not_starting_help(self.game),
            arrival_alt_lightmaps: self.arrival_alt_lightmaps,
            restored_world_items: None,
            restored_corpses: Vec::new(),
            restored_gone: std::collections::BTreeSet::new(),
            restored_kept_names: Vec::new(),
            restored_plain_hidden: Vec::new(),
            restored_dying: Vec::new(),
            restored_anm_files: Vec::new(),
            restored_collision_overrides: BTreeMap::new(),
            restored_custom_homes: BTreeMap::new(),
            restored_pushed_places: BTreeMap::new(),
            restored_accepts_overrides: BTreeMap::new(),
            restored_health: BTreeMap::new(),
            restored_bmp_swaps: BTreeMap::new(),
            restored_dither_overrides: BTreeMap::new(),
            restored_translucency: BTreeMap::new(),
            restored_gravity_overrides: BTreeMap::new(),
            restored_no_turn_overrides: BTreeMap::new(),
            restored_alarm_spoken: std::collections::BTreeSet::new(),
            restored_must_flee: std::collections::BTreeSet::new(),
            restored_came_in: Vec::new(),
            world_name: String::new(),
        }
    }
}

fn trap_settings_from_section(
    s: &kq8_data::kq_text::Section,
    p: &kq8_data::objects::Placement,
) -> (kq8_core::trap::TrapSettings, Option<String>) {
    let num = |key: &str| s.get(key).and_then(|v| v.trim().parse::<f32>().ok());
    let (mask, problem) = collider_value(s, "colliderMask", 0);
    let trap_type = s.get("trapType").and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(0);
    let settings = kq8_core::trap::TrapSettings {
        name: p.name.clone(),
        position: p.position,
        rotation: kq8_core::trap::IDENTITY_ROTATION,
        min: [num("BBMinX").unwrap_or(0.0), num("BBMinY").unwrap_or(0.0), num("BBMinZ").unwrap_or(0.0)],
        max: [num("BBMaxX").unwrap_or(0.0), num("BBMaxY").unwrap_or(0.0), num("BBMaxZ").unwrap_or(0.0)],
        script: s.get("script").map(|v| v.trim().to_string()).filter(|v| !v.is_empty()),
        mask,
        trap_type,
        inner_percent: num("innerPercent"),
        lookup_call: num("lookupCall").is_some_and(|v| v != 0.0),
        spirit_damage: p
            .class
            .as_deref()
            .is_some_and(|c| c.eq_ignore_ascii_case("KQSpiriTrap"))
            .then(|| num("damage").unwrap_or(0.0)),
    };
    (settings, problem)
}

/// The object colliders (M2 step 2d-5; connor-physics.md "Collision
/// shape", "Which pairs collide", "When an object takes part"): every
/// object the start-up scripts load and we place, apart from buildings,
/// with its place after `move`, hidden ones too. The box comes from
/// `BOUNDS.KQ`, first by the shape's name, then by the object's own name;
/// none: never collides. Names are compared with case (Q34 a), but the
/// shape's name is lower-cased first: our stand-in until Q39 (every shape
/// entry in the table is lower case; 25 Daventry objects write theirs
/// with capitals). Type 0 and mask 0: never collides. Only pairs
/// with Connor are kept (nothing else moves yet). `KQMonster`s are ball
/// stacks (Connor against them is not traced; none are placed in M2).
fn object_colliders(
    game: &GameDir,
    shapes: &[(String, Model)],
    placed: &[(kq8_data::objects::Placement, usize, bool)],
    collision: &[CollisionInfo],
    markers: &[Marker],
    (dormant_monsters, dormant): (&[kq8_core::world::Monster], &[(String, String, Option<String>)]),
    log: &mut Log,
) -> (Vec<kq8_core::collide::BoxCollider>, Vec<kq8_core::world::Clickable>, Vec<kq8_core::collide::BoxCollider>, Vec<kq8_core::collide::BoxCollider>) {
    use kq8_core::collide::{pair_collides, BoxCollider, ColliderKind, Placement, CONNOR_MASK, CONNOR_TYPE};
    // Its collision settings (3j).
    let kind = |info: &CollisionInfo, p: &kq8_data::objects::Placement| ColliderKind {
        collision_type: info.collider_type,
        collision_mask: info.collider_mask,
        ball_stack: info.ball_stack,
        keep_on_ground: p.keep_on_ground.level().is_some(),
    };
    let table = match game.find("GAME/patch/BOUNDS.KQ").map(std::fs::read) {
        Some(Ok(bytes)) => kq8_data::bounds::BoundingBoxes::parse(&bytes).0,
        _ => {
            log.summary("collision: GAME/patch/BOUNDS.KQ could not be read: no object colliders");
            return (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        }
    };
    let mut objects = Vec::new();
    let mut clickables = Vec::new();
    let mut view_boxes = Vec::new();
    let mut dormant_colliders = Vec::new();
    let mut clickable_without_box = 0;
    let mut by_class: BTreeMap<String, usize> = BTreeMap::new();
    let mut left_out: BTreeMap<&str, usize> = BTreeMap::new();
    let mut by_name = 0;
    let mut case_only = Vec::new();
    let mut lowered = 0;
    let mut fixed = Vec::new();
    for ((p, i, unused), info) in placed.iter().zip(collision) {
        // An object prepared for a script's `loadKQ` (Daventry's raven
        // `Ravens`, loaded by `stngrl.cs`; Castle Daventry's key
        // `keepkeys`, loaded by `kingart.cs`): its click box is made now
        // but switched off until the load brings it in (as its trap box for
        // a trap, objects.md "Where a world's objects come from" rule 6:
        // the same steps as at the start).
        let waiting = *unused
            && if info.character_box.is_some() {
                dormant_monsters.iter().any(|m| m.name.eq_ignore_ascii_case(&p.name))
            } else {
                dormant.iter().any(|(_, n, _)| n.eq_ignore_ascii_case(&p.name))
            };
        if (*unused && !waiting) || shapes[*i].0.to_ascii_lowercase().ends_with(".dig") {
            continue;
        }
        let class = p.class.as_deref().unwrap_or("?");
        let what = format!("[{}] class={class} shape={}", p.name, info.shape);
        if let Some(box_type) = &info.character_box {
            // A character (M4 4d-2): its box by type, else by name,
            // else by its starting movement's model filename (characters.md
            // rule 9, Q211). Clickable with it (doors.md rule 10); never
            // solid for Connor yet (a ball stack, M5).
            *left_out.entry("character (not solid for Connor yet)").or_default() += 1;
            let found = box_type
                .as_deref()
                .and_then(|t| table.lookup(t).map(|e| (e, "type")))
                .or_else(|| table.lookup(&p.name).map(|e| (e, "name")))
                .or_else(|| table.lookup(&info.shape).map(|e| (e, "start shape")));
            let Some((entry, from)) = found else {
                log.detail(format!("collision: {what}: character with no box (type {box_type:?}, name, start shape '{}'): can't be clicked", info.shape));
                clickable_without_box += usize::from(info.collider_type & kq8_core::click::CLICKABLE != 0);
                continue;
            };
            if info.collider_type & kq8_core::click::CLICKABLE != 0 {
                let mut c = kq8_core::world::Clickable::plain(
                    &p.name,
                    class,
                    entry.min,
                    entry.max,
                    Placement { rotation: kq8_data::objects::rotation(p.angles), position: p.position },
                    info.collider_type,
                );
                c.script = info.script.clone();
                c.accepts_inventory = info.accepts_inventory.clone();
                c.accept_all_items = info.accept_all_items;
                c.too_far_away_action = info.too_far_away_action;
                c.do_not_point_at = info.do_not_point_at;
                c.gone = waiting;
                log.detail(format!("collision: {what}: character, clickable, box {} by {from}{}", entry.name, if waiting { "; off until a script's loadKQ brings it in" } else { "" }));
                clickables.push(c);
            }
            continue;
        }
        // clicking.md rule 21: every object with a script gets its calls
        // (`Init`, `Cue`), whatever it collides with. One that has no box
        // to use (Dead City's `ShadBat`, the Shadow fight on arrival) is
        // kept for its script only: an empty box, so it is never clicked,
        // hit or picked as a target.
        let script_only = |c: &mut Vec<kq8_core::world::Clickable>| {
            let mut k = kq8_core::world::Clickable::plain(
                &p.name,
                class,
                [0.0; 3],
                [0.0; 3],
                Placement { rotation: kq8_data::objects::rotation(p.angles), position: p.position },
                info.collider_type,
            );
            k.script = info.script.clone();
            k.gone = waiting;
            c.push(k);
        };
        if info.collider_type == 0 && info.collider_mask == 0 {
            *left_out.entry("type 0 and mask 0").or_default() += 1;
            if info.script.is_some() {
                log.detail(format!("collision: {what}: type 0 and mask 0: never collides; kept for its script {:?} (clicking.md rule 21)", info.script));
                script_only(&mut clickables);
            } else {
                log.detail(format!("collision: {what}: type 0 and mask 0: never collides"));
            }
            continue;
        }
        let shape_lc = info.shape.to_ascii_lowercase();
        let found = table.lookup(&shape_lc).map(|e| (e, "shape")).or_else(|| table.lookup(&p.name).map(|e| (e, "name")));
        if found.as_ref().is_some_and(|(_, from)| *from == "shape") && shape_lc != info.shape && table.lookup(&info.shape).is_none() {
            lowered += 1;
            log.detail(format!("collision: {what}: found only with the shape name lower-cased (Q39 stand-in)"));
        }
        let Some((entry, from)) = found else {
            let other_case = table.find_all(&p.name).next();
            if let Some(e) = other_case {
                case_only.push(format!("{} ({})", p.name, e.name));
                *left_out.entry("not in BOUNDS.KQ (only with other case)").or_default() += 1;
            } else {
                *left_out.entry("not in BOUNDS.KQ").or_default() += 1;
            }
            if info.script.is_some() {
                log.detail(format!("collision: {what}: no box in BOUNDS.KQ: never collides; kept for its script {:?} (clicking.md rule 21)", info.script));
                script_only(&mut clickables);
            } else {
                log.detail(format!("collision: {what}: no box in BOUNDS.KQ: never collides"));
            }
            clickable_without_box += usize::from(info.collider_type & kq8_core::click::CLICKABLE != 0);
            continue;
        };
        // Clickable (doors.md rule 10): picked by its box, whatever it
        // collides with.
        // Blocks the camera's view (camera.md "Obstacles"), whatever it
        // collides with. (Not for one waiting for a `loadKQ`: only its
        // click box is prepared, see below.)
        if info.collider_type & VIEW_BLOCKING != 0 && !waiting {
            view_boxes.push(BoxCollider {
                name: p.name.clone(),
                min: entry.min,
                max: entry.max,
                placement: Placement { rotation: kq8_data::objects::rotation(p.angles), position: p.position },
                kind: kind(info, p),
            });
        }
        // Not clickable but with a script (the barrels, type 0x141): kept
        // too, for its script (`clicking.md` rule 21: every object with a
        // script gets `Init`) and Connor's hits (M5 5c fix 5); the click
        // pick tests the clickable bit itself.
        if info.collider_type & kq8_core::click::CLICKABLE != 0 || info.script.is_some() {
            let mut c = kq8_core::world::Clickable::plain(
                &p.name,
                class,
                entry.min,
                entry.max,
                Placement { rotation: kq8_data::objects::rotation(p.angles), position: p.position },
                info.collider_type,
            );
            // 3f: its script and click keys.
            c.script = info.script.clone();
            c.accepts_inventory = info.accepts_inventory.clone();
            c.accept_all_items = info.accept_all_items;
            c.too_far_away_action = info.too_far_away_action;
            c.do_not_point_at = info.do_not_point_at;
            c.gone = waiting;
            if waiting {
                log.detail(format!("collision: {what}: clickable, box {} by {from}; off until a script's loadKQ brings it in", entry.name));
            }
            clickables.push(c);
        }
        if !pair_collides(CONNOR_TYPE, CONNOR_MASK, info.collider_type, info.collider_mask) {
            *left_out.entry("type and mask: not tested against Connor").or_default() += 1;
            log.detail(format!(
                "collision: {what}: type {:#x} mask {:#x}: not tested against Connor (type 4, mask 0x281b)",
                info.collider_type, info.collider_mask
            ));
            continue;
        }
        by_name += usize::from(from == "name");
        let written = table.entries.iter().find(|e| e.item == entry.item);
        if written.is_some_and(|w| w.min != entry.min) {
            fixed.push(format!("{} ({})", p.name, entry.name));
        }
        let placement = Placement { rotation: kq8_data::objects::rotation(p.angles), position: p.position };
        if waiting {
            *left_out.entry("waiting for a loadKQ (solid + click box prepared)").or_default() += 1;
            log.detail(format!(
                "collision: {what}: solid box item{}={} by its {from} ({:.0}, {:.0}, {:.0})..({:.0}, {:.0}, {:.0}), type {:#x} mask {:#x}, prepared for loadKQ",
                entry.item, entry.name, entry.min[0], entry.min[1], entry.min[2], entry.max[0], entry.max[1], entry.max[2], info.collider_type, info.collider_mask
            ));
            dormant_colliders.push(BoxCollider { name: p.name.clone(), min: entry.min, max: entry.max, placement, kind: kind(info, p) });
            continue;
        }
        log.detail(format!(
            "collision: {what}: box item{}={} by its {from} ({:.0}, {:.0}, {:.0})..({:.0}, {:.0}, {:.0}), type {:#x} mask {:#x}, at ({:.0}, {:.0}, {:.0}) angles ({:.2}, {:.2}, {:.2}){}",
            entry.item,
            entry.name,
            entry.min[0],
            entry.min[1],
            entry.min[2],
            entry.max[0],
            entry.max[1],
            entry.max[2],
            info.collider_type,
            info.collider_mask,
            p.position[0],
            p.position[1],
            p.position[2],
            p.angles[0],
            p.angles[1],
            p.angles[2],
            if p.drawn() { "" } else { " (hidden: still collides)" }
        ));
        *by_class.entry(class.to_string()).or_default() += 1;
        objects.push(BoxCollider { name: p.name.clone(), min: entry.min, max: entry.max, placement, kind: kind(info, p) });
    }
    log.summary(format!(
        "collision: {} object colliders (per class {by_class:?}; {by_name} found by the object's own name, the rest by shape; {lowered} only with the shape name lower-cased, Q39); left out: {left_out:?}",
        objects.len()
    ));
    if !case_only.is_empty() {
        log.summary(format!("collision: in BOUNDS.KQ only with other case (left out, Q34 a): {case_only:?}"));
    }
    if !fixed.is_empty() {
        log.summary(format!("collision: inside-out boxes fixed (Q34 c): {fixed:?}"));
    }
    log.summary(format!(
        "collision: no collider (no model of ours): {} markers, {} of them .anm characters",
        markers.len(),
        markers.iter().filter(|m| m.anm).count()
    ));
    log.summary(format!(
        "click: {} clickable objects other than doors (collision type bit 0x20, with a box); {clickable_without_box} clickable without a box (can't be picked)",
        clickables.len()
    ));
    for c in &clickables {
        log.detail(format!("click: clickable [{}] class {} type {:#x}", c.name, c.class, c.collision_type));
    }
    (objects, clickables, view_boxes, dormant_colliders)
}

/// Each door's box from `BOUNDS.KQ`, by the same rule as other objects
/// (shape name lower-cased first, then the object's own name).
fn door_bounds(game: &GameDir, doors: &mut [DoorAssets], log: &mut Log) {
    let Some(Ok(bytes)) = game.find("GAME/patch/BOUNDS.KQ").map(std::fs::read) else {
        log.summary("doors: GAME/patch/BOUNDS.KQ could not be read: doors have no box");
        return;
    };
    let table = kq8_data::bounds::BoundingBoxes::parse(&bytes).0;
    for d in doors {
        let found = table.lookup(&d.shape.to_ascii_lowercase()).or_else(|| table.lookup(&d.placement.name));
        d.bounds = found.as_ref().map(|e| (e.min, e.max));
        match found {
            Some(e) => log.detail(format!("doors: [{}] box item{}={} ({:?}..{:?})", d.placement.name, e.item, e.name, e.min, e.max)),
            None => log.summary(format!("doors: [{}] {} has no box in BOUNDS.KQ: can't be clicked, doesn't collide", d.placement.name, d.shape)),
        }
    }
}

/// A building (`.dig`) as a `Model`, so it is placed and drawn like any
/// object (rules: docs/behaviour/buildings.md). Not used: lighting
/// (`.dil`), the visibility tables.
pub fn load_building(
    game: &GameDir,
    world: &World,
    dig: &str,
    material_list: &str,
    palette: &[Rgb; 256],
    alt_dil: Option<&str>,
    using_alt: bool,
    log: &mut Log,
) -> Result<Model, String> {
    use kq8_data::building::Building;
    let (label, bytes) = world.load(dig).ok_or(format!("building '{dig}' not found in {}", world.name))??;
    let b = Building::parse(&bytes).map_err(|e| format!("{label}: {e}"))?;
    let (list_at, list_bytes) = world.load(material_list).ok_or(format!("material list '{material_list}' not found"))??;
    let list = kq8_data::MaterialList::parse(&list_bytes).map_err(|e| format!("{list_at}: {e}"))?;
    let (tris, bad) = b.triangles();
    log.summary(format!(
        "building: {label} v{} surfaces={} triangles={} bad_surfaces={bad} materials from {list_at} ({})",
        b.version,
        b.surfaces.len(),
        tris.len(),
        list.materials.len()
    ));
    // Its light maps (M1 5c, object-lighting.md rules 12-16).
    let light = building_light_maps(world, dig, &b, log);
    let atlas = match &light {
        Some(l) => crate::building_light::LightAtlas::build(l),
        None => crate::building_light::LightAtlas::white(b.surfaces.len()),
    };
    // Surfaces with no light map and material 255 (Castle D's 96, which
    // have no material either) are not drawn (Q67 c).
    let no_map = |i: usize| light.as_ref().and_then(|l| l.surfaces.get(i)).is_some_and(|s| !s.has_map());
    let mut skipped_surfaces = std::collections::BTreeSet::new();
    let mut by_material: BTreeMap<u8, Vec<kq8_data::building::BuildingTriangle>> = BTreeMap::new();
    for t in tris {
        if t.material == 255 && no_map(t.surface) {
            skipped_surfaces.insert(t.surface);
            continue;
        }
        by_material.entry(t.material).or_default().push(t);
    }
    let lit = (0..b.surfaces.len()).filter(|&i| atlas.places.get(i).is_some_and(|p| p.is_some())).count();
    let without = (0..b.surfaces.len()).filter(|&i| no_map(i) && !skipped_surfaces.contains(&i)).count();
    log.summary(format!(
        "  light: {lit} of {} surfaces lit by their map; {without} without a map (full bright); {} not drawn (no map, material 255); light picture {}x{}",
        b.surfaces.len(),
        skipped_surfaces.len(),
        atlas.width,
        atlas.height
    ));
    let mut groups = Vec::new();
    let mut not_drawn = 0;
    for (index, tris) in by_material {
        let m = list.materials.get(index as usize);
        let look = match m {
            None => Look::Missing(format!("material index {index} not in list of {}", list.materials.len())),
            Some(m) if m.kind() == MaterialKind::Texture && !m.texture.is_empty() => {
                load_texture(world, game, &m.texture, palette, log)
            }
            Some(m) if m.kind() == MaterialKind::Rgb => Look::Color(m.rgb),
            Some(m) => {
                // Kind 0 = nothing to draw (models-and-textures.md
                // "Material flags"): leave these surfaces out.
                log.summary(format!("  material {index}: kind {:?} flags 0x{:X}: {} triangles not drawn", m.kind(), m.flags, tris.len()));
                not_drawn += tris.len();
                continue;
            }
        };
        // Texels -> 0..1 by the texture's size; the texture repeats
        // (buildings.md rule 3, "likely").
        let size = match &look {
            Look::Texture { width, height, .. } => [*width as f32, *height as f32],
            _ => [1.0, 1.0],
        };
        // Each corner's place in the light picture (rule 13).
        let light_uvs: Vec<[[f32; 2]; 3]> = tris
            .iter()
            .map(|t| match (&light, b.surfaces.get(t.surface)) {
                (Some(l), Some(s)) => t.texels.map(|texel| atlas.light_uv(l, t.surface, s, texel)),
                _ => [atlas.white_uv(); 3],
            })
            .collect();
        let triangles: Vec<Triangle> = tris
            .iter()
            .map(|t| {
                // Front faces are clockwise, as for models: measured on the
                // outer sides of every building's box (99.7% of ~23,000
                // surfaces) and seen by eye. This overrides buildings.md
                // rule 2 (anticlockwise); see QUESTIONS.md Q15.
                let order = [0, 1, 2];
                Triangle {
                    positions: order.map(|k| t.positions[k]),
                    uvs: order.map(|k| [t.texels[k][0] / size[0], t.texels[k][1] / size[1]]),
                    material: index as i32,
                    node: t.surface,
                    face: 0,
                    normals: [kq8_data::shape::front_normal(&t.positions); 3],
                    // Walls get point lights by their own rule (rule 16).
                    part_ball: [0.0; 4],
                }
            })
            .collect();
        let what = match &look {
            Look::Texture { name, width, height, .. } => format!("texture {name} {width}x{height}"),
            Look::Color(c) => format!("colour {c:?}"),
            Look::Missing(why) => format!("MISSING ({why}), drawn magenta"),
        };
        log.summary(format!(
            "  material {index}: flags={} triangles={} -> {what}",
            m.map_or("-".into(), |m| format!("0x{:X}", m.flags)),
            triangles.len()
        ));
        // Lit by the building's light maps, not by the sun (M1 5c).
        groups.push(Group { material: index as i32, triangles, look, shading: Shading::PLAIN, light_uvs });
    }
    if not_drawn > 0 {
        log.summary(format!("  {not_drawn} triangles with kind-0 materials not drawn"));
    }
    // Point lights on its surfaces (M1 7d, rule 16).
    let (alt_light_atlas, alt_wall_light) = match (alt_dil, &light) {
        (Some(alt_name), Some(_)) => match building_light_maps_named(world, alt_name, &b, log) {
            Some(al) => {
                let alt_atlas = crate::building_light::LightAtlas::build(&al);
                if alt_atlas.width == atlas.width && alt_atlas.height == atlas.height && alt_atlas.places == atlas.places {
                    let (data, _) = crate::wall_lights::WallData::new(al, &b);
                    log.summary(format!(
                        "  alt light: {alt_name} compatible ({}x{}, {} surfaces)",
                        alt_atlas.width,
                        alt_atlas.height,
                        data.light.surfaces.len()
                    ));
                    (Some(alt_atlas), Some(std::sync::Arc::new(data)))
                } else {
                    log.summary(format!(
                        "  alt light: {alt_name} atlas layout differs ({}x{} vs {}x{}); ignoring",
                        alt_atlas.width, alt_atlas.height, atlas.width, atlas.height
                    ));
                    (None, None)
                }
            }
            None => (None, None),
        },
        _ => (None, None),
    };
    let wall_light = light.map(|l| {
        let (data, agree) = crate::wall_lights::WallData::new(l, &b);
        log.summary(format!(
            "  point lights (rule 16): {} of {} surfaces can be lit (a map and a P0/U/V rectangle); facing by bit 0x80 agrees with the corner order on {agree}",
            data.lightable.len(),
            b.surfaces.len()
        ));
        std::sync::Arc::new(data)
    });
    Ok(Model {
        label,
        groups,
        min: b.bounds_min,
        max: b.bounds_max,
        frame_note: "building".into(),
        light_atlas: Some(atlas),
        alt_light_atlas,
        surfaces: (0..b.surfaces.len()).map(|i| b.surface_corners(i).map(|c| c.into_iter().map(|(p, _)| p).collect()).unwrap_or_default()).collect(),
        lights: Vec::new(),
        wall_light,
        alt_wall_light,
        start_alt_light: using_alt,
        ball: None,
    })
}

/// A building's light maps: `<shape>.dil` from the world's archives
/// (object-lighting.md rule 12). `None`, logged, if it is missing, unreadable,
/// or does not match the `.dig` (build id, surface count): the building is
/// then drawn full bright (note: edge cases).
fn building_light_maps(
    world: &World,
    dig: &str,
    b: &kq8_data::building::Building,
    log: &mut Log,
) -> Option<kq8_data::dil::BuildingLight> {
    let base = dig.rsplit(['/', '\\']).next().unwrap_or(dig);
    let name = format!("{}.dil", base.rsplit_once('.').map_or(base, |(stem, _)| stem));
    building_light_maps_named(world, &name, b, log)
}

fn building_light_maps_named(
    world: &World,
    name: &str,
    b: &kq8_data::building::Building,
    log: &mut Log,
) -> Option<kq8_data::dil::BuildingLight> {
    use kq8_data::lightmap::Channels;
    let (label, bytes) = match world.load(name) {
        None => {
            log.summary(format!("  light: {name} not in {}; drawn full bright", world.name));
            return None;
        }
        Some(Err(e)) => {
            log.summary(format!("  light: {name}: {e}; drawn full bright"));
            return None;
        }
        Some(Ok(x)) => x,
    };
    let l = match kq8_data::dil::BuildingLight::parse(&bytes) {
        Ok(l) => l,
        Err(e) => {
            log.summary(format!("  light: {label}: {e}; drawn full bright"));
            return None;
        }
    };
    if l.build_id != b.build_id || l.surfaces.len() != b.surfaces.len() {
        log.summary(format!(
            "  light: {label} doesn't match the .dig (build id {} vs {}, surfaces {} vs {}); drawn full bright",
            l.build_id,
            b.build_id,
            l.surfaces.len(),
            b.surfaces.len()
        ));
        return None;
    }
    let mut red = [0usize; 16];
    l.values().for_each(|v| red[Channels::of(v).red as usize] += 1);
    let mut order: Vec<usize> = (0..16).collect();
    order.sort_by_key(|&v| std::cmp::Reverse(red[v]));
    let top: Vec<String> = order.iter().take(3).map(|&v| format!("{v} x{}", red[v])).collect();
    let misses = (0..l.surfaces.len()).filter(|&i| !l.fits(i, &b.surfaces[i])).count();
    log.summary(format!(
        "  light: {label}, {} texels, red most common {}; surfaces failing the size rule: {misses}",
        red.iter().sum::<usize>(),
        top.join(", ")
    ));
    Some(l)
}

fn classify_markers(markers: &mut [Marker], scripts: &[(String, Vec<u8>)]) {
    for m in markers {
        let is_spirit = m.class.eq_ignore_ascii_case("KQSpiriTrap");
        if !is_spirit && !m.class.eq_ignore_ascii_case("KQTrap") {
            continue;
        }
        let wanted = m.script.as_deref().and_then(|s| s.rsplit(['/', '\\']).next());
        let text = wanted.and_then(|w| {
            scripts
                .iter()
                .find(|(n, _)| n.rsplit(['/', '\\']).next().is_some_and(|b| b.eq_ignore_ascii_case(w)))
                .map(|(_, bytes)| String::from_utf8_lossy(bytes).into_owned())
        });
        m.kind = classify_trap_script(wanted, text.as_deref(), is_spirit);
    }
}

/// Equipment item types not yet in `loaded`, excluding the three
/// `PLACEHOLDERS` (`INVITEM_Fists`, `INVITEM_NoRanged`, `INVITEM_NoArmor`).
/// Used so equipment given via console `give` or carried from another world
/// still renders when swapped onto a shop shelf or dropped in the world.
fn extra_equipment_types(
    types: &[kq8_data::items::ItemType],
    loaded: &BTreeMap<String, usize>,
) -> Vec<(String, String)> {
    types
        .iter()
        .filter(|t| {
            !t.shape.is_empty()
                && !loaded.contains_key(&t.name)
                && !kq8_core::connor_inventory::places(&t.category).is_empty()
                && !kq8_core::connor_inventory::PLACEHOLDERS
                    .iter()
                    .any(|p| p.eq_ignore_ascii_case(&t.name))
        })
        .map(|t| (t.name.clone(), t.shape.clone()))
        .collect()
}

#[cfg(test)]
mod marker_tests {
    use super::{classify_trap_script, MarkerKind};

    #[test]
    fn trap_classification_matches_script_purpose_and_priority() {
        assert_eq!(classify_trap_script(None, None, true), MarkerKind::DamageTrap);
        assert_eq!(classify_trap_script(Some("portaltp.cs"), None, false), MarkerKind::GenericTrap);

        let river = "if test $2 == On\n  sendEvent 0 Connor KQAttackEvent $1 0 5000 1\nendif";
        assert_eq!(classify_trap_script(Some("rivrtrap.cs"), Some(river), false), MarkerKind::DamageTrap);

        let roof = "KQMonster::setState Connor Special away,KillConnor";
        assert_eq!(classify_trap_script(Some("roof.cs"), Some(roof), false), MarkerKind::DamageTrap);

        let coal = "if test $2 == On\n  KQObject::lightOnFire $3 1\nendif";
        assert_eq!(classify_trap_script(Some("coaltrap.cs"), Some(coal), false), MarkerKind::DamageTrap);

        let arrow = "KQConner::setRelDamage 0.5\nKQConner::reduceHealth 5";
        assert_eq!(classify_trap_script(Some("arw.cs"), Some(arrow), false), MarkerKind::DamageTrap);

        let commented = "# sendEvent 0 Connor KQAttackEvent $1 0 5000 1\n# KQConner::setRope Bottom\necho safe";
        assert_eq!(classify_trap_script(Some("safe.cs"), Some(commented), false), MarkerKind::GenericTrap);

        let rope = "KQConner::setRope Bottom 182550 123862 4600 0 0 1.5";
        assert_eq!(classify_trap_script(Some("ropetrap.cs"), Some(rope), false), MarkerKind::RopeTrap);

        let portal1 = "KQMonster::setState Connor Portal portal $1";
        assert_eq!(classify_trap_script(Some("portaltp.cs"), Some(portal1), false), MarkerKind::PortalTrap);
        let portal2 = "KQMonster::setState Connor special portal\nKQMonster::setState Connor special portalx";
        assert_eq!(classify_trap_script(Some("portrap6.cs"), Some(portal2), false), MarkerKind::PortalTrap);

        let walk = "KQConner::setRun 0\nKQMusic::push minside.aud";
        assert_eq!(classify_trap_script(Some("walk_la.cs"), Some(walk), false), MarkerKind::WalkRunTrap);
        assert_eq!(classify_trap_script(Some("run_la.cs"), Some("KQMusic::pop minside.aud"), false), MarkerKind::WalkRunTrap);

        let music = "if test $2 == On\n  KQMusic::push mwizard.aud\nelse if test $2 == Off\n  KQMusic::pop mwizard.aud\nendif";
        assert_eq!(classify_trap_script(Some("mwiztrap.cs"), Some(music), false), MarkerKind::MusicTrap);

        let generic = "if test $2 == On\n  sendEvent 0 trip1 KQCueEvent 1 0\nendif";
        assert_eq!(classify_trap_script(Some("plate.cs"), Some(generic), false), MarkerKind::GenericTrap);
    }
}

/// Apply a saved or kept world placement onto a freshly parsed `.kq`
/// `Placement` without clearing `keep_on_ground`.
///
/// `anim_view.rs` reads `p.keep_on_ground` to configure each character's
/// runtime mover, and friendly NPCs with `colliderMask = 0x0` (such as
/// Daventry's `Wizard`) rely on `keepOnGround` to stay on the floor under
/// gravity. Load-time ground snapping is skipped separately via
/// `restored_placement` in `place_file` so restored objects keep their exact
/// saved Z (including pushed-down objects like `Bricks`).
fn restore_kept_placement(p: &mut kq8_data::objects::Placement, saved: &kq8_core::collide::Placement) {
    p.position = saved.position;
    p.angles = kq8_data::objects::angles_of(saved.rotation);
    p.z_on_ground = None;
    p.missing_loc = [false; 3];
}

#[cfg(test)]
mod item_tests {
    use std::collections::BTreeMap;

    use kq8_data::items::ItemType;

    use super::extra_equipment_types;

    fn item_type(name: &str, category: &str, shape: &str) -> ItemType {
        ItemType {
            key: String::new(),
            class: "KQInventoryItemType".into(),
            name: name.into(),
            id: None,
            category: category.into(),
            land_sound: None,
            pickup_sound: None,
            shape: shape.into(),
            radius: None,
            translucency: None,
            stats: [0; 5],
            combine: false,
            picture: String::new(),
            message: String::new(),
            mode: "NoModeChange".into(),
            duration: 0.0,
            use_sound: None,
            cursor: None,
            extra: None,
        }
    }

    #[test]
    fn extra_equipment_types_filters_placeholders_non_equipment_and_loaded() {
        let types = vec![
            item_type("INVITEM_LeatherArmor", "Armor", "leathr.kqs"),
            item_type("INVITEM_BroadSword", "ShortWeapon", "bsword.kqs"),
            item_type("INVITEM_ChainMailSuit", "UnderArmor", "chnml01.kqs"),
            item_type("INVITEM_FullArmor", "FullArmor", "armor.kqs"),
            item_type("INVITEM_NoArmor", "Armor", "firebow1.kqs"),
            item_type("INVITEM_Fists", "ShortWeapon", "ax.kqs"),
            item_type("INVITEM_NoRanged", "LongWeapon", "firebow1.kqs"),
            item_type("INVITEM_Crystal", "HealthItem", "crystl.KQS"),
            item_type("INVITEM_SilverCoins", "Money", "pouch.kqs"),
            item_type("INVITEM_ShardFuse", "QuestItem", "shardfus.kqs"),
            item_type("INVITEM_EmptyShape", "Armor", ""),
        ];
        let loaded = BTreeMap::from([("INVITEM_BroadSword".to_string(), 7)]);
        assert_eq!(
            extra_equipment_types(&types, &loaded),
            vec![
                ("INVITEM_LeatherArmor".to_string(), "leathr.kqs".to_string()),
                ("INVITEM_ChainMailSuit".to_string(), "chnml01.kqs".to_string()),
                ("INVITEM_FullArmor".to_string(), "armor.kqs".to_string()),
            ]
        );
    }

    #[test]
    fn restore_kept_placement_preserves_keep_on_ground() {
        use kq8_data::kq_text;
        use kq8_data::objects::{KeepOnGround, Placement};
        use kq8_data::world_script::{LoadKq, LoadName};

        let load = LoadKq {
            file: "wizard.kq".into(),
            name: LoadName::Keep,
            position: None,
            angles: None,
            ignored_numbers: 0,
            from: String::new(),
            line: 1,
            inside_if: false,
        };
        let saved = kq8_core::collide::Placement {
            position: [190_807.0, 198_274.0, 6_630.0],
            rotation: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        };

        for (raw, expected) in [
            ("-1", KeepOnGround::Floor),
            ("1", KeepOnGround::Surface),
            ("0", KeepOnGround::Off),
        ] {
            let kq = format!(
                "[Wizard]\nclassType=KQMonster\nkeepOnGround={raw}\nlocX=100\nlocY=200\nlocZ=-1\n"
            );
            let sections = kq_text::parse(kq.as_bytes());
            let mut p = Placement::from_load(&sections[0], &load);
            assert_eq!(p.keep_on_ground, expected);

            super::restore_kept_placement(&mut p, &saved);

            assert_eq!(p.keep_on_ground, expected, "keep_on_ground must stay intact for runtime movers");
            assert_eq!(p.position, saved.position);
            assert_eq!(p.z_on_ground, None);
            assert_eq!(p.missing_loc, [false; 3]);
        }
    }

    #[test]
    fn world_prefers_patch_dir_overrides_and_deduplicates_entries_ending() {
        use kq8_data::GameDir;
        use std::path::Path;
        use std::time::{SystemTime, UNIX_EPOCH};

        let uniq = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let base = std::env::temp_dir().join(format!("kq8r_patch_override_test_{uniq}"));
        std::fs::create_dir_all(base.join("data")).unwrap();
        std::fs::write(base.join("Mask.exe"), b"").unwrap();
        let patch_dir = base.join("Barren").join("patch");
        std::fs::create_dir_all(&patch_dir).unwrap();
        std::fs::write(patch_dir.join("hello.cs"), b"echo patched").unwrap();

        let fake_game = GameDir::open(&base).unwrap();
        let fake_world = super::World::open(&fake_game, "Barren").unwrap();
        let (label, bytes) = fake_world.load("HELLO.CS").unwrap().unwrap();
        assert!(label.starts_with("patch:Barren/"), "unexpected label: {label}");
        assert_eq!(bytes, b"echo patched");
        let cs_entries = fake_world.entries_ending(".cs");
        assert_eq!(cs_entries.len(), 1);
        assert!(cs_entries[0].1.starts_with("patch:Barren/"));
        let _ = std::fs::remove_dir_all(&base);

        if Path::new("MASK/barren/patch").is_dir() {
            let game = GameDir::open("MASK").unwrap();
            let world = super::World::open(&game, "Barren").unwrap();
            let (label, bytes) = world.load("BROKBRIG.KQ").unwrap().unwrap();
            assert!(label.starts_with("patch:Barren/"), "unexpected label: {label}");
            let text = String::from_utf8_lossy(&bytes);
            assert!(text.contains("locY=151000"), "expected patched BROKBRIG.KQ locY=151000");

            let tiletps: Vec<_> = world
                .entries_ending(".cs")
                .into_iter()
                .filter(|(n, _, _)| n.eq_ignore_ascii_case("tiletps.cs"))
                .collect();
            assert_eq!(tiletps.len(), 1, "expected tiletps.cs exactly once");
            assert!(tiletps[0].1.starts_with("patch:Barren/"), "unexpected label: {}", tiletps[0].1);
        }
    }
}

#[cfg(all(test, feature = "path-tracing"))]
#[test]
#[ignore = "requires stock Daventry data in KQ8_GAME_DIR"]
fn daventry_plate_map() {
    let game = GameDir::open(std::env::var_os("KQ8_GAME_DIR").unwrap()).unwrap();
    let world = World::open(&game, "Daventry").unwrap();
    let mut log = Log::create("gear-mask").unwrap();
    let palette = load_palette(&world, Some("daventry.ppl"), &game, &mut log).unwrap();
    let Look::Texture { width: 256, height: 256, rgba, .. } =
        load_texture(&world, &game, "con18.bmp", &palette, &mut log) else { panic!("expected stock plate atlas") };
    let pixels = crate::potion_view::plate_pixels(&rgba);
    let mut steel = 0;
    let mut relief = 0;
    let mut sheltered = 0;
    let mut roughness = (255, 0);
    for (i, p) in pixels.chunks_exact(4).enumerate() {
        let (x,y) = (i % 256, i / 256);
        if (34..51).contains(&x) && (57..93).contains(&y) {
            let peak = *rgba[4*i..4*i+3].iter().max().unwrap();
            if peak <= 60 {
                assert_eq!(p[2], 0, "reflection on painted seam at {x},{y}");
                sheltered += 1;
            }
        }
        if p[2] == 0 { continue; }
        assert!(p[0].abs_diff(128) <= 20 && (103..=128).contains(&p[1]));
        assert!((36..130).contains(&y) && !(93..102).contains(&y));
        assert!(y < 77 || (22..235).contains(&x));
        steel += 1;
        relief += usize::from(p[0].abs_diff(128) + p[1].abs_diff(128) > 12);
        roughness = (roughness.0.min(p[3]), roughness.1.max(p[3]));
    }
    log.summary(format!("plate pixels={steel} sloped={relief} sheltered={sheltered} roughness={roughness:?}"));
    assert!(sheltered > 50);
    assert!(steel > 4500 && relief > 2500 && roughness.1 - roughness.0 > 40);
}

#[cfg(feature = "path-tracing")]
#[test]
#[ignore = "requires stock Daventry data in KQ8_GAME_DIR"]
fn daventry_all_gear_pbr_maps() {
    let game = GameDir::open(std::env::var_os("KQ8_GAME_DIR").unwrap()).unwrap();
    let world = World::open(&game, "Daventry").unwrap();
    let mut log = Log::create("all-gear-pbr").unwrap();
    let palette = load_palette(&world, Some("daventry.ppl"), &game, &mut log).unwrap();
    let connor_kq = std::fs::read_to_string(game.root().join("GAME/Kq/Connor.kq")).unwrap();
    let sections = kq8_data::kq_text::parse(connor_kq.as_bytes());
    let section = sections.iter().find(|s| s.name.eq_ignore_ascii_case("ConnerSkinList")).unwrap();
    let skins = kq8_data::characters::SkinList::from_section(section).unwrap();

    for skin in [
        "con1.bmp", "con2.bmp", "con3.bmp", "con8.bmp", "con12.bmp", "con18.bmp",
        "con24.bmp", "con30.bmp", "con31.bmp", "con64.bmp", "con65.bmp", "coniron.bmp",
    ] {
        let Look::Texture { width: 256, height: 256, rgba, .. } =
            load_texture(&world, &game, skin, &palette, &mut log)
        else {
            panic!("missing stock armor texture {skin}");
        };
        let (uw, uh, up) = crate::path_tracing::gear_pbr::upscale_4x(256, 256, &rgba);
        assert_eq!((uw, uh), (1024, 1024));
        let map = crate::path_tracing::gear_pbr::armor_pbr_pixels(skin, uw, uh, &up, &skins)
            .unwrap_or_else(|| panic!("expected 4x PBR map for {skin}"));
        let mut cov = 0usize;
        let mut sloped = 0usize;
        let mut r_min = 255u8;
        let mut r_max = 0u8;
        for p in map.chunks_exact(4) {
            if p[2] == 0 { continue; }
            cov += 1;
            sloped += usize::from(p[0].abs_diff(128) + p[1].abs_diff(128) > 8);
            r_min = r_min.min(p[3]);
            r_max = r_max.max(p[3]);
        }
        log.summary(format!("armor {skin}: covered={cov} sloped={sloped} rough=({r_min}..{r_max})"));
        assert!(cov > 400, "too few covered pixels on {skin}: {cov}");
        assert!(sloped > 100, "too few sloped pixels on {skin}: {sloped}");
    }

    for weapon in [
        "ldysword.bmp", "axdagger.bmp", "gldsword.bmp", "shield.bmp",
        "weapons2.bmp", "monstr01.bmp", "items22.bmp", "frstprsn.bmp",
        "weapons3.bmp", "weapons4.bmp", "weapons5.bmp", "crossbow.bmp",
    ] {
        let Look::Texture { width, height, rgba, .. } =
            load_texture(&world, &game, weapon, &palette, &mut log)
        else {
            panic!("missing stock weapon texture {weapon}");
        };
        let (uw, uh, up) = crate::path_tracing::gear_pbr::upscale_4x(width, height, &rgba);
        assert_eq!((uw, uh), (width * 4, height * 4));
        let map = crate::path_tracing::gear_pbr::weapon_pbr_pixels(weapon, uw, uh, &up)
            .unwrap_or_else(|| panic!("expected 4x PBR map for {weapon}"));
        let mut cov = 0usize;
        let mut sloped = 0usize;
        let mut r_min = 255u8;
        let mut r_max = 0u8;
        for p in map.chunks_exact(4) {
            if p[2] == 0 { continue; }
            cov += 1;
            sloped += usize::from(p[0].abs_diff(128) + p[1].abs_diff(128) > 8);
            r_min = r_min.min(p[3]);
            r_max = r_max.max(p[3]);
        }
        log.summary(format!("weapon {weapon} ({width}x{height}): covered={cov} sloped={sloped} rough=({r_min}..{r_max})"));
        assert!(cov > 100, "too few covered pixels on {weapon}: {cov}");
        assert!(sloped > 20, "too few sloped pixels on {weapon}: {sloped}");
    }
}
