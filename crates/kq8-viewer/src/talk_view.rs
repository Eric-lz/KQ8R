//! Remarks and speech in the viewer (M4 step 4a, docs/DESIGN.md; rules:
//! docs/behaviour/talking.md).
//!
//! 4a-2: [`load_talk`] reads the message files of `data/<World>/English`,
//! then `GAME/ENGLISH` (rule 1: the world's first, our reading of the
//! data), `TALKERS.SH`, and gives the world's rules a way to find a
//! line's voice and lip-sync files next to its message file (rule 4).
//! The queues themselves run in `kq8_core::talk`, inside the door
//! simulation; their lines go to `kq8-artifacts/logs/talk.log`.
//!
//! 4a-3: [`talk_step`] turns the talk events into voices for
//! `sound_view` (group 3; Connor's plain, others placed at the speaker,
//! 2,000 / 30,000) and the ducking switch (groups 0, 2, 5 x 0.2 while a
//! line without `nofade` plays; `sound.md` rules 53, 58).
//!
//! 4a-4: the caption panel ([`setup_caption`], [`caption_draw`]): the
//! line's text (stage directions taken out) at the bottom of the screen
//! while its queue is talking, if `Options::Captions` is true (rule 10).
//! STAND-IN: how the original draws the panel (font, place, wrapping) is
//! not studied (`talking.md` open question 4, M4 GUI): Bevy's own font,
//! white on a dark band, wrapped to 80% of the window.
//!
//! 4b-3: the caption is drawn as the original's (`kq8_core::caption`):
//! the world's `console.pft` font over the `stontran.pbm` stone strip,
//! both named by the layout `IDDLG_CAPTION` in `Gplayscr.gui`, coloured
//! by the world's palette (`interface.md` rule 1, Q106). Without those
//! files, the 4a-4 text panel above.
//!
//! 4c-1 (`interface.md` rules 46–52): the stone covers the whole caption
//! box (400 wide on the 800 × 600 screen of `set800mode 1`, STAND-IN
//! Q108), rows wrapped at that width, the box growing upwards from the
//! top of the highest bottom panel (the screen's bottom while there is no
//! bottom bar), centred half-way between the map's right edge (always
//! away: no map yet) and the screen's right edge. The screen is the
//! 4:3 rectangle in the middle of the window (4c-6).
//!
//! 4a-6: the mouth ([`mouth_draw`]): Connor's face texture (`baseLip`)
//! becomes `lip<n>` of his `lips=` list at each mouth change, `lip0` for
//! shapes of 8 or more and at rest (rule 18). Other characters are not
//! drawn yet: their changes are only in `talk.log`.

use bevy::prelude::*;
use kq8_core::talk::{Book, Talk, TalkEvent, Voice, CONNOR};
use kq8_data::msg::{parse_lips, MessageFile, Talkers, Tuple};
use kq8_data::{aud, GameDir};

use crate::door_view::DoorSim;
use crate::log::Log;

/// The message files, talkers and voice lookup for `world`, and the
/// `set` lines of `MASK/Options.cs` (the console variables it sets, e.g.
/// `Options::Captions`, rule 10).
pub fn load_talk(game: &GameDir, world: &str, log: &mut Log) -> (Talk, Vec<(String, String)>) {
    let mut book = Book::default();
    for folder in [format!("data/{world}/English"), "GAME/ENGLISH".to_string()] {
        let Some(dir) = game.find(&folder) else {
            log.summary(format!("talk: no folder {folder}"));
            continue;
        };
        let rel = dir.strip_prefix(game.root()).unwrap_or(&dir).to_string_lossy().replace('\\', "/");
        let mut names: Vec<_> = std::fs::read_dir(&dir).map(|d| d.filter_map(|e| e.ok()).map(|e| e.path()).collect()).unwrap_or_default();
        names.sort();
        for path in names {
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { continue };
            let is_msg = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("msg"));
            let Some(number) = stem.parse::<u16>().ok().filter(|_| is_msg) else { continue };
            match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| MessageFile::parse(number, &b)) {
                Ok(m) => {
                    let lines = m.lines.len();
                    let added = book.add(&rel, m, number);
                    log.summary(format!("talk: {rel}/{stem}.MSG: {lines} lines{}", if added { "" } else { " (number already read from another folder: not used)" }));
                }
                Err(e) => log.summary(format!("talk: {rel}/{stem}.MSG: {e}; not used")),
            }
        }
    }
    match game.find("GAME/ENGLISH/TALKERS.SH").map(std::fs::read) {
        Some(Ok(b)) => book.talkers = Talkers::parse(&b),
        _ => log.summary("talk: GAME/ENGLISH/TALKERS.SH not read: every line is spoken by its issuer"),
    }
    log.summary(format!("talk: {} message files, {} talkers", book.files.len(), book.talkers.names.len()));
    let mut talk = Talk::default();
    talk.book = book;
    let g = game.clone();
    talk.voices = Some(Box::new(move |folder: &str, t: Tuple| voice(&g, folder, t)));
    let sets = match crate::menu_view::read_user_or_game(game, "Options.cs") {
        Some(b) => options_sets(&b),
        None => Vec::new(),
    };
    for (k, v) in &sets {
        log.summary(format!("talk: Options.cs sets {k} = '{v}'"));
    }
    (talk, sets)
}

/// A line's voice file and its lip-sync file (rules 4, 17), both next to
/// its message file; `None` without a readable voice file.
fn voice(game: &GameDir, folder: &str, t: Tuple) -> Option<Voice> {
    let path = game.find(&format!("{folder}/{}", t.voice_name()))?;
    let sound = std::fs::read(&path).ok().and_then(|b| aud::parse(&b).ok())?;
    let rel = path.strip_prefix(game.root()).unwrap_or(&path).to_string_lossy().replace('\\', "/");
    let mouths = game.find(&format!("{folder}/{}", t.lip_name())).and_then(|p| std::fs::read(p).ok()).and_then(|b| parse_lips(&b).ok()).unwrap_or_default();
    Some(Voice { path: rel, seconds: sound.seconds(), mouths })
}

/// The `set <name> <value…>` lines of a console script such as
/// `Options.cs` (the value is the rest of the line, words joined by one
/// space, as the script runner's `set`).
pub fn options_sets(bytes: &[u8]) -> Vec<(String, String)> {
    let text: String = bytes.iter().map(|&b| b as char).collect();
    text.lines()
        .filter_map(|line| {
            let mut w = line.split('#').next().unwrap_or("").split_whitespace();
            (w.next()? == "set").then_some(())?;
            let name = w.next()?.to_string();
            Some((name, w.collect::<Vec<_>>().join(" ")))
        })
        .collect()
}

/// What the talk events ask of the sound, the captions and the mouths
/// (M4 4a-3 on), filled each update by [`talk_step`].
#[derive(Resource, Default)]
pub struct Speech {
    /// Voices to start or stop, for `sound_view`.
    pub voices: Vec<VoiceOrder>,
    /// A line that turns other sounds down is playing (rules 10-11).
    pub ducking: bool,
    /// The caption shown (4a-4): the issuer whose queue showed it, and
    /// the text; `None`: the panel is hidden (rule 11).
    pub caption: Option<(String, String)>,
    /// Mouth changes not drawn yet (4a-6): speaker, shape (0 at a line's
    /// end: rest).
    pub mouths: Vec<(String, u16)>,
}

/// A voice for the sound system.
#[derive(Debug, Clone, PartialEq)]
pub enum VoiceOrder {
    /// Line `line`'s voice file `path`: plain (`at` `None`, Connor's) or
    /// placed at the speaker (rule 10).
    Start { line: u64, path: String, at: Option<[f32; 3]>, why: String },
    /// Cut short (`clearSpeak`, rule 15).
    Stop { line: u64 },
}

/// After the scripts and the traps of an update: the talk events become
/// orders for the sound (4a-3). Logged to `talk.log` through the door
/// simulation's log lines.
pub fn talk_step(sim: Option<ResMut<DoorSim>>, mut speech: ResMut<Speech>, shared: Res<crate::Shared>) {
    let Some(mut sim) = sim else { return };
    let events = std::mem::take(&mut sim.active.world.talk.events);
    // The update these events belong to (the counter has moved on).
    let now = sim.active.world.updates.saturating_sub(1) as f64 / kq8_core::UPDATES_PER_SECOND;
    for e in events {
        match e.clone() {
            TalkEvent::Start { id, speaker, voice: Some(path), tuple, .. } => {
                // Rule 10: Connor's plain, anyone else's placed where the
                // speaker is when the line starts.
                let at = if speaker.eq_ignore_ascii_case(CONNOR) { None } else { sim.active.world.object_point(&speaker) };
                let line = match (speaker.eq_ignore_ascii_case(CONNOR), at) {
                    (true, _) => format!("line #{id}: voice {path} plain (Connor's)"),
                    (false, Some(p)) => format!("line #{id}: voice {path} placed at {speaker} ({:.0}, {:.0}, {:.0})", p[0], p[1], p[2]),
                    (false, None) => format!("line #{id}: voice {path}: {speaker} has no place: plain (our choice)"),
                };
                sim.active.world.talk.log.push(format!("t {now:8.3}: {line}"));
                speech.voices.push(VoiceOrder::Start { line: id, path, at, why: format!("speech {tuple} line #{id} by {speaker}") });
            }
            TalkEvent::End { id, cut: true, .. } => speech.voices.push(VoiceOrder::Stop { line: id }),
            _ => {}
        }
        // 4a-6, rules 11, 17: mouth changes; the end of a line rests it.
        match &e {
            TalkEvent::Mouth { speaker, shape, .. } => speech.mouths.push((speaker.clone(), *shape)),
            TalkEvent::End { speaker, .. } => speech.mouths.push((speaker.clone(), 0)),
            _ => {}
        }
        // 4a-4, rules 10-11: a line with a caption shows it; the queue
        // that showed it running empty hides it.
        match e {
            TalkEvent::Start { issuer, caption: Some(text), .. } => speech.caption = Some((issuer, text)),
            TalkEvent::Empty { issuer, .. } if speech.caption.as_ref().is_some_and(|(i, _)| *i == issuer) => speech.caption = None,
            _ => {}
        }
    }
    speech.ducking = sim.active.world.talk.ducking();
    sim.flush_talk(&shared);
}

/// The caption panel (4a-4).
#[derive(Component)]
pub struct CaptionPanel;

/// Its text.
#[derive(Component)]
pub struct CaptionText;

/// Spawns the hidden caption panel at the bottom of the window.
pub fn setup_caption(mut commands: Commands) {
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                bottom: Val::Px(40.0),
                left: Val::Percent(10.0),
                width: Val::Percent(80.0),
                justify_content: JustifyContent::Center,
                padding: UiRect::all(Val::Px(8.0)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.6)),
            Visibility::Hidden,
            CaptionPanel,
        ))
        .with_children(|p| {
            p.spawn((Text::new(""), TextFont { font_size: FontSize::Px(20.0), ..default() }, TextColor(Color::WHITE), CaptionText));
        });
}

/// What the caption picture is made from (4b-3).
#[derive(Resource)]
pub struct CaptionStyle {
    font: kq8_data::font::Font,
    /// The strip picture: width, height, palette indices.
    strip: Option<(u32, u32, Vec<u8>)>,
    palette: [kq8_data::palette::Rgb; 256],
    caption_box: kq8_core::caption::Box,
    /// Unscaled box width from `IDDLG_CAPTION` in `Gplayscr.gui`.
    raw_width: i32,
    /// The game's screen (800 × 600 with `set800mode 1`; 4c-1).
    screen: [u32; 2],
}

impl CaptionStyle {
    /// Switches the caption layout between `640x480` (`1.0x`) and `800x600` (`1.25x`) live.
    pub fn set_wide_mode(&mut self, wide: bool) -> bool {
        let screen = kq8_core::caption::screen(wide);
        if self.screen == screen {
            return false;
        }
        let scale = kq8_core::caption::scale(screen);
        self.screen = screen;
        self.caption_box.width = (self.raw_width.max(1) as f32 * scale).round() as u32;
        self.caption_box.scale = scale;
        true
    }
}

/// Whether `Options.cs` has the line `set800mode 1` (4c-1: the game's
/// screen is 800 × 600 then; `interface.md` rule 47).
pub fn set800mode(game: &GameDir) -> bool {
    let Some(bytes) = crate::menu_view::read_user_or_game(game, "Options.cs") else { return false };
    let text: String = bytes.iter().map(|&b| b as char).collect();
    text.lines().any(|line| {
        let mut w = line.split('#').next().unwrap_or("").split_whitespace();
        w.next().is_some_and(|c| c.eq_ignore_ascii_case("set800mode")) && w.next().is_some_and(|v| v.parse::<f64>().is_ok_and(|n| n != 0.0))
    })
}

/// Reads the last `notStartingHelp <0|1|2>` setting from `Options.cs` (`interface.md` rule 55).
pub fn not_starting_help(game: &GameDir) -> Option<u8> {
    let bytes = crate::menu_view::read_user_or_game(game, "Options.cs")?;
    let text: String = bytes.iter().map(|&b| b as char).collect();
    let mut out = None;
    for line in text.lines() {
        let mut w = line.split('#').next().unwrap_or("").split_whitespace();
        if w.next().is_some_and(|c| c.eq_ignore_ascii_case("notStartingHelp")) {
            if let Some(v) = w.next().and_then(|s| s.parse::<f64>().ok()) {
                out = Some((v.max(0.0) as u32).min(2) as u8);
            }
        }
    }
    out
}

/// The first of `names` (paths under the install) that exists.
fn first_found(game: &GameDir, names: &[String]) -> Option<(String, Vec<u8>)> {
    names.iter().find_map(|n| Some((n.clone(), std::fs::read(game.find(n)?).ok()?)))
}

/// 4b-3: reads the caption box of `GAME/Resource/Gplayscr.gui`
/// (`IDDLG_CAPTION` by the tag file), the font and strip picture it
/// names (`data/<World>/8gui.vol` first, then `GAME/8Gui` and
/// `GAME/Resource`), and the world's palette (`KQWorld::objectPalette`
/// from `world.cs`, Q118; `crate::load::load_screen_palette`). `None`
/// (logged) if any is missing.
pub fn load_caption(game: &GameDir, world: &crate::load::World, log: &mut Log) -> Option<CaptionStyle> {
    use kq8_data::gui::{self, Kind, Tags};
    fn fail(log: &mut Log, why: String) -> Option<CaptionStyle> {
        log.summary(format!("caption: {why}; the 4a-4 text panel is used"));
        None
    }
    let Some((_, tag_bytes)) = first_found(game, &["GAME/Resource/kqGuiTag.TTAG".into()]) else { return fail(log, "no kqGuiTag.TTAG".into()) };
    let (tags, _) = Tags::parse(&String::from_utf8_lossy(&tag_bytes));
    let Some((_, gui_bytes)) = first_found(game, &["GAME/Resource/Gplayscr.gui".into()]) else { return fail(log, "no Gplayscr.gui".into()) };
    let layout = match gui::parse(&gui_bytes) {
        Ok(l) => l,
        Err(e) => return fail(log, format!("Gplayscr.gui: {e}")),
    };
    let Some(id) = tags.id_of("IDDLG_CAPTION") else { return fail(log, "no IDDLG_CAPTION tag".into()) };
    let Some(c) = layout.find(id as u32) else { return fail(log, "no IDDLG_CAPTION in Gplayscr.gui".into()) };
    let Kind::Dialog { caption: Some(cap), picture } = &c.kind else { return fail(log, "IDDLG_CAPTION is not a caption dialog".into()) };
    let Some(font_name) = tags.string(cap.text.font) else { return fail(log, format!("font tag {} has no file name", cap.text.font)) };
    let find_gui = |name: &str| -> Option<(String, Vec<u8>)> {
        if let Some(Ok(pair)) = world.load_from("8gui", name) {
            return Some(pair);
        }
        first_found(game, &[format!("GAME/8Gui/{name}"), format!("GAME/Resource/{name}")])
    };
    let Some((font_path, font_bytes)) = find_gui(font_name) else { return fail(log, format!("font {font_name} not found")) };
    let font = match kq8_data::font::Font::parse(&font_bytes) {
        Ok(f) => f,
        Err(e) => return fail(log, format!("{font_path}: {e}")),
    };
    let strip_name = picture.and_then(|p| tags.string(p.bitmap));
    let strip = strip_name.and_then(find_gui).and_then(|(path, b)| match kq8_data::Bitmap::parse(&b) {
        Ok(bm) if bm.bit_count == 8 => Some((path, (bm.width, bm.height, bm.pixels))),
        Ok(_) => None,
        Err(e) => {
            log.summary(format!("caption: {path}: {e}; no strip"));
            None
        }
    });
    // interface.md rules 1c-1g (Q118): the world's objectPalette, as the bars.
    let (pal_found, pal_note) = crate::load::load_screen_palette(game, world);
    let Some((pal_path, pal_bytes)) = pal_found else { return fail(log, format!("no palette found ({pal_note})")) };
    let palette = match kq8_data::Palette::parse(&pal_bytes) {
        Ok(p) => p.shown_colors(),
        Err(e) => return fail(log, format!("{pal_path}: {e}")),
    };
    let [l, t, r, b] = c.rect;
    // 4c-1: the box's width scaled with the screen (rule 47, STAND-IN
    // Q108), one row per font height (rule 48).
    let wide = set800mode(game);
    let raw_width = (r - l).max(1);
    let screen = kq8_core::caption::screen(wide);
    let scale = kq8_core::caption::scale(screen);
    let caption_box = kq8_core::caption::Box {
        width: (raw_width as f32 * scale).round() as u32,
        row_height: font.char_height.max(1) as u32,
        text_y: cap.y.max(0) as u32,
        scale,
    };
    log.summary(format!(
        "caption: IDDLG_CAPTION ({l}, {t})-({r}, {b}), caption y {}, font {font_path} (height {}, h scale {}, spacing {}), strip {}, palette {pal_path}; set800mode {wide}: screen {}x{} (layout x {scale}), box {} px wide (the wrap width), rows {} px + {} (interface.md rules 46-48)",
        cap.y,
        font.char_height,
        font.h_scale,
        font.char_spacing,
        strip.as_ref().map_or("none".to_string(), |(p, (w, h, _))| format!("{p} {w}x{h}")),
        screen[0],
        screen[1],
        caption_box.width,
        caption_box.row_height,
        kq8_core::caption::STRIP_PAD
    ));
    Some(CaptionStyle { font, strip: strip.map(|(_, s)| s), palette, caption_box, raw_width, screen })
}

/// The caption picture's node (4b-3).
#[derive(Component)]
pub struct CaptionPicture;

/// Spawns the hidden caption picture at the bottom of the window.
pub fn setup_caption_picture(mut commands: Commands, style: Option<Res<CaptionStyle>>) {
    if style.is_none() {
        return;
    }
    commands.spawn((
        Node { position_type: PositionType::Absolute, top: Val::Percent(100.0), left: Val::Px(0.0), width: Val::Percent(0.0), height: Val::Percent(0.0), ..default() },
        // 4c-10: fills its box exactly.
        ImageNode { image_mode: bevy::ui::widget::NodeImageMode::Stretch, ..default() },
        Visibility::Hidden,
        // Above the panels (4c-2).
        ZIndex(1),
        CaptionPicture,
    ));
}

/// 4b-3: draws the caption picture when the caption changed; each change
/// in `viewer.log` with its rows and their widths. 4c-2: placed every
/// frame on the highest bottom panel as it slides (`interface.md` rule 51).
#[allow(clippy::too_many_arguments)]
/// The caption picture as last made: window pixels per screen pixel, and
/// its size in window pixels (2026-10-27).
#[derive(Default)]
pub struct CaptionMade {
    out: f32,
    size: [u32; 2],
    screen: [u32; 2],
}

#[allow(clippy::too_many_arguments)]
pub fn caption_picture_draw(
    speech: Res<Speech>,
    style: Option<Res<CaptionStyle>>,
    place: Res<crate::gui_view::CaptionPlace>,
    mut node: Query<(&mut Node, &mut ImageNode, &mut Visibility), With<CaptionPicture>>,
    mut images: ResMut<Assets<Image>>,
    mut last: Local<Option<String>>,
    mut rows_shown: Local<usize>,
    mut last_place: Local<Option<(i32, i32)>>,
    shared: Res<crate::Shared>,
    frame: Res<crate::gui_view::ScreenFrame>,
    (change, mut seen): (Res<crate::world_build::WorldChange>, Local<u64>),
    window: Query<&Window, With<bevy::window::PrimaryWindow>>,
    mut made: Local<CaptionMade>,
) {
    // A new world's caption picture is drawn again (M6 6e-2).
    if crate::world_build::new_world(&change, &mut seen) {
        (*last, *rows_shown, *last_place) = (None, 0, None);
    }
    use bevy::asset::RenderAssetUsages;
    use bevy::image::ImageSampler;
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    use kq8_core::caption;
    let Some(style) = style else { return };
    let Ok((mut n, mut image, mut vis)) = node.single_mut() else { return };
    let b = style.caption_box;
    let [sw, sh] = style.screen.map(|v| v as f32);
    // Rule 51: on the highest bottom panel (the screen's bottom without
    // panels), centred between the map's right edge (no map yet: away)
    // and the screen's right edge.
    let bottom = place.bottom.unwrap_or(sh);
    let map_right = place.map_right.unwrap_or_else(|| caption::map_away_right(sw));
    // The window's real pixels per pixel of the game's screen (the 4:3
    // frame is in logical pixels; Windows' display scaling on top): the
    // picture is made at that size so the stone's checkerboard stays even
    // (2026-10-27, `caption::stone_step`).
    let [_, _, fw, _] = frame.0;
    let scale_factor = window.single().map_or(1.0, |w| w.scale_factor());
    let out = fw / sw * scale_factor;
    // The speech changes every frame (the mouths): only a new caption
    // text, or a new window size, makes a new picture.
    let shown = speech.caption.as_ref().map(|(_, t)| t.clone());
    if *last != shown || (made.out - out).abs() > 1e-3 || made.screen != style.screen {
        made.out = out;
        made.screen = style.screen;
        *last = shown;
        *last_place = None;
        match speech.caption.as_ref().map(|(_, t)| t.as_str()) {
            None => {
                *rows_shown = 0;
                if *vis != Visibility::Hidden {
                    *vis = Visibility::Hidden;
                    shared.log.lock().unwrap().detail("caption picture hidden");
                }
            }
            Some(text) => {
                let rows = caption::wrap(&style.font, text, b.width as f32);
                *rows_shown = rows.len();
                if rows.is_empty() {
                    *vis = Visibility::Hidden;
                    shared.log.lock().unwrap().detail(format!("caption {text:?}: no rows; hidden"));
                } else {
                    let strip = style.strip.as_ref().map(|(w, h, p)| caption::Strip { width: *w, height: *h, pixels: p });
                    let (w, h, rgba) = caption::picture(&style.font, strip.as_ref(), &style.palette, &rows, b, out);
                    made.size = [w, h];
                    let mut picture = Image::new(Extent3d { width: w, height: h, depth_or_array_layers: 1 }, TextureDimension::D2, rgba, TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::default());
                    picture.sampler = ImageSampler::nearest();
                    image.image = images.add(picture);
                    *vis = Visibility::Inherited;
                    let widths: Vec<f32> = rows.iter().map(|l| caption::text_width(&style.font, l)).collect();
                    shared.log.lock().unwrap().detail(format!(
                        "caption picture shown: {} row(s) {rows:?}, widths {widths:?} px; box {}x{} made at {w}x{h} window pixels (x {out:.3}); the stone tiled, each of its pixels {} window pixel(s) square (interface.md rules 20a, 47-50)",
                        rows.len(),
                        b.width,
                        b.height(rows.len()),
                        caption::stone_step(b.scale, out)
                    ));
                }
            }
        }
    }
    if *rows_shown == 0 {
        return;
    }
    let (left, top) = caption::place(sw, &b, *rows_shown, bottom, map_right);
    // 4c-6: on the 4:3 screen in the middle of the window. Shown at the
    // picture's own size in window pixels, at a whole window pixel, so
    // no row or column of the stone is dropped or doubled (2026-10-27).
    let [fl, ft, fw, _] = frame.0;
    let k = fw / sw;
    let whole = |v: f32| (v * scale_factor).round() / scale_factor;
    n.left = Val::Px(whole(fl + left * k));
    n.top = Val::Px(whole(ft + top * k));
    n.width = Val::Px(made.size[0] as f32 / scale_factor);
    n.height = Val::Px(made.size[1] as f32 / scale_factor);
    let at = (left.round() as i32, top.round() as i32);
    if *last_place != Some(at) {
        *last_place = Some(at);
        shared.log.lock().unwrap().detail(format!(
            "caption box at left {left:.2} top {top:.2} bottom {bottom:.2} of {sw}x{sh}; centre {:.2} (map's right edge {map_right:.2}; interface.md rule 51); in the window at ({:.2}, {:.2}) size {}x{} window pixels",
            left + b.width as f32 / 2.0,
            whole(fl + left * k) * scale_factor,
            whole(ft + top * k) * scale_factor,
            made.size[0],
            made.size[1]
        ));
    }
}

/// Shows or hides the caption when it changed; each change in
/// `viewer.log`. With the original's caption picture (4b-3) this text
/// panel stays hidden.
pub fn caption_draw(
    speech: Res<Speech>,
    mut panel: Query<&mut Visibility, With<CaptionPanel>>,
    mut text: Query<&mut Text, With<CaptionText>>,
    style: Option<Res<CaptionStyle>>,
    shared: Res<crate::Shared>,
) {
    if !speech.is_changed() || style.is_some() {
        return;
    }
    let shown = speech.caption.as_ref().map(|(_, t)| t.as_str());
    let (Ok(mut vis), Ok(mut t)) = (panel.single_mut(), text.single_mut()) else { return };
    let was = (*vis != Visibility::Hidden).then(|| t.0.clone());
    if was.as_deref() == shown {
        return;
    }
    match shown {
        Some(s) => {
            t.0 = s.to_string();
            *vis = Visibility::Inherited;
            shared.log.lock().unwrap().detail(format!("caption shown: {s:?}"));
        }
        None => {
            *vis = Visibility::Hidden;
            shared.log.lock().unwrap().detail("caption hidden");
        }
    }
}

/// Applies the mouth changes (4a-6, rule 18) to Connor's face materials;
/// each change in `connor.log`.
pub fn mouth_draw(mut speech: ResMut<Speech>, connor: Option<ResMut<crate::connor_view::ConnorSim>>, mut materials: ResMut<Assets<crate::object_light::ObjectMaterial>>) {
    if speech.mouths.is_empty() {
        return;
    }
    let changes = std::mem::take(&mut speech.mouths);
    let Some(mut c) = connor else { return };
    if c.first_person {
        return;
    }
    for (speaker, shape) in changes {
        if !speaker.eq_ignore_ascii_case(CONNOR) || shape == c.mouth {
            continue;
        }
        // Rules 17-18 (corrected, Q114): codes above 7 are not mouth
        // shapes (8-16 gestures, above 16 nothing): the mouth stays.
        if shape > 7 {
            let updates = c.updates;
            c.log.detail(format!("connor update {updates}: lip-sync code {shape}: not a mouth shape; mouth unchanged (talking.md rule 17; codes 8-16 are his gestures, see the 'lip-sync code' lines)"));
            continue;
        }
        let n = shape as usize;
        let image = c.lip_images.get(n).cloned().flatten();
        let what = match &image {
            Some(img) => {
                for h in &c.face {
                    if let Some(mut m) = materials.get_mut(h) {
                        m.texture = Some(img.clone());
                    }
                }
                format!("lip{n} on {} face material(s)", c.face.len())
            }
            None => format!("lip{n} has no texture: face unchanged"),
        };
        c.mouth = shape;
        let updates = c.updates;
        c.log.detail(format!("connor update {updates}: mouth shape {shape}: {what} (talking.md rule 18)"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caption_style_set_wide_mode_switches_screen_and_wrap_width_live() {
        let font = kq8_data::font::Font {
            version: 0,
            font_flags: 0,
            text_flags: 0,
            char_height: 12,
            char_width: 8,
            text_color: 0,
            back_color: 0,
            baseline: 10,
            h_scale: 1.0,
            v_scale: 1.0,
            char_spacing: 1,
            char_first: 32,
            char_map: Vec::new(),
            glyphs: Vec::new(),
            bitmaps: Vec::new(),
            declared_bitmaps: 0,
            array_chunks: Vec::new(),
            palette: None,
            trailing: 0,
        };
        let mut style = CaptionStyle {
            font,
            strip: None,
            palette: [[0; 3]; 256],
            caption_box: kq8_core::caption::Box {
                width: 320,
                row_height: 12,
                text_y: 2,
                scale: 1.0,
            },
            raw_width: 320,
            screen: [640, 480],
        };

        assert!(!style.set_wide_mode(false));
        assert!(style.set_wide_mode(true));
        assert_eq!(style.screen, [800, 600]);
        assert!((style.caption_box.scale - 1.25).abs() < 1e-5);
        assert_eq!(style.caption_box.width, 400);

        assert!(!style.set_wide_mode(true));
        assert!(style.set_wide_mode(false));
        assert_eq!(style.screen, [640, 480]);
        assert!((style.caption_box.scale - 1.0).abs() < 1e-5);
        assert_eq!(style.caption_box.width, 320);
    }
}
