//! Cross-platform full-motion AVI movie playback (`Replay Intro` and script
//! `playMovie`, `docs/behaviour/submenus.md` rules 26–28, M4 step 4g-5 + Option B).
//!
//! Decodes all supported game video/audio streams onto a persistent 4:3 Bevy UI
//! overlay (`GlobalZIndex(200)`) and the cross-platform `kq8-audio` mixer
//! (`SoundSim`):
//! - **Audio:** Pure-Rust 8/16-bit PCM and 4-bit MS ADPCM (`kq8_data::avi::AviFile`).
//! - **Cinepak (`cvid`, GOG `W32mdl_1.avi` / `W32ndg_1.avi`):** Pure-Rust software
//!   decoder (`kq8_data::cinepak::CinepakDecoder`), zero external binaries.
//! - **Indeo 5 (`IV50`, original CD `.dll` files) & H.264 (GOG `w32opn_1.avi`):**
//!   Decodes raw RGBA frames over a pipe from a bundled/system `ffmpeg` binary.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use bevy::asset::RenderAssetUsages;
use bevy::image::ImageSampler;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use kq8_data::avi::AviFile;
use kq8_data::cinepak::{CinepakAvi, CinepakDecoder};
use kq8_data::GameDir;

use crate::gui_view::KeyAt;
use crate::menu_view::MenuView;
use crate::sound_view::SoundSim;
use crate::world_build::Persistent;
use crate::Shared;

const SKIP_ARM_DELAY_MS: f64 = 150.0;

fn ffmpeg_binary_name() -> &'static str {
    if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    }
}

/// Locates a bundled or system `ffmpeg` binary:
/// 1. Inside `kq8r/` next to `kq8r` (standard portable release archive layout)
/// 2. Next to the executable (`kq8r`)
/// 3. Inside `<game>/kq8r/` or `<game>/`
/// 4. In `kq8-artifacts/tools/` (dev convenience)
/// 5. On `PATH`
pub fn find_ffmpeg(game: Option<&GameDir>) -> Option<PathBuf> {
    let bin = ffmpeg_binary_name();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for candidate in [dir.join("kq8r").join(bin), dir.join(bin)] {
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    if let Some(g) = game {
        for candidate in [g.root().join("kq8r").join(bin), g.root().join(bin)] {
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let tools = Path::new("kq8-artifacts").join("tools").join(bin);
    if tools.is_file() {
        return Some(tools);
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let p = dir.join(bin);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// Resolves `requested` (e.g. `"w32opn_1.dll"`, `"W32mdl_1.dll"`, `"W32ndg_1.dll"`)
/// in `<game>/`, supporting both GOG (`.avi` + `.dll`) and original CD (`.dll` only)
/// installations cleanly.
pub fn resolve_movie_path(game: &GameDir, requested: &str) -> Option<PathBuf> {
    resolve_movie_path_with(game, requested, find_ffmpeg(Some(game)).is_some())
}

/// Pure helper allowing explicit `has_ffmpeg` control in unit tests.
pub fn resolve_movie_path_with(game: &GameDir, requested: &str, has_ffmpeg: bool) -> Option<PathBuf> {
    let trimmed = requested.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if let Some(stem) = lower.strip_suffix(".dll") {
        let avi_name = format!("{stem}.avi");
        let avi = game.find(&avi_name);
        if let Some(p) = &avi {
            let cinepak = AviFile::probe(p).is_ok_and(|info| info.video.is_cinepak());
            if cinepak || has_ffmpeg {
                return Some(p.clone());
            }
        }
        if let Some(dll) = game.find(trimmed) {
            return Some(dll);
        }
        if avi.is_some() {
            return avi;
        }
    }
    game.find(trimmed)
}

fn spawn_overlay(commands: &mut Commands, image: Handle<Image>) -> Entity {
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(Color::BLACK),
            GlobalZIndex(200),
            Persistent,
        ))
        .with_child((
            Node {
                height: Val::Percent(100.0),
                max_width: Val::Percent(100.0),
                aspect_ratio: Some(4.0 / 3.0),
                ..default()
            },
            ImageNode {
                image_mode: bevy::ui::widget::NodeImageMode::Stretch,
                ..ImageNode::new(image)
            },
            Persistent,
        ))
        .id()
}

struct FfmpegVideoStream {
    rx: Mutex<Option<Receiver<Vec<u8>>>>,
    child: Arc<Mutex<Option<Child>>>,
    reader: Option<JoinHandle<()>>,
}

impl FfmpegVideoStream {
    fn spawn(ffmpeg: &Path, movie_path: &Path, width: u32, height: u32) -> Result<Self, String> {
        let frame_bytes = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .filter(|&n| n > 0)
            .ok_or_else(|| format!("invalid video dimensions {width}x{height}"))?;

        let mut cmd = Command::new(ffmpeg);
        cmd.args(["-nostdin", "-v", "error", "-i"])
            .arg(movie_path)
            .args(["-f", "rawvideo", "-pix_fmt", "rgba", "-"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("failed to start {}: {e}", ffmpeg.display()))?;
        let mut stdout = child
            .stdout
            .take()
            .ok_or_else(|| "ffmpeg spawned without stdout pipe".to_string())?;
        let child_arc = Arc::new(Mutex::new(Some(child)));
        let child_for_thread = Arc::clone(&child_arc);

        let (tx, rx) = sync_channel::<Vec<u8>>(4);
        let reader = std::thread::spawn(move || {
            loop {
                let mut buf = vec![0u8; frame_bytes];
                if stdout.read_exact(&mut buf).is_err() {
                    break;
                }
                if tx.send(buf).is_err() {
                    break;
                }
            }
            if let Ok(mut guard) = child_for_thread.lock() {
                if let Some(mut c) = guard.take() {
                    let _ = c.kill();
                    let _ = c.wait();
                }
            }
        });

        Ok(Self {
            rx: Mutex::new(Some(rx)),
            child: child_arc,
            reader: Some(reader),
        })
    }

    fn stop(&mut self) {
        // Drop the receiver FIRST so a reader thread blocked in `tx.send(...)`
        // (because the bounded 4-frame buffer is full) wakes immediately.
        if let Ok(mut guard) = self.rx.lock() {
            guard.take();
        }
        // Kill the child next so a reader blocked in `stdout.read_exact` gets EOF.
        if let Ok(mut guard) = self.child.lock() {
            if let Some(mut c) = guard.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
        if let Some(handle) = self.reader.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for FfmpegVideoStream {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Debug)]
struct PendingMovie {
    path: PathBuf,
    allow_skip: bool,
    from_replay_intro: bool,
    sound_off: bool,
}

enum MovieBackend {
    Cinepak {
        avi: CinepakAvi,
        decoder: CinepakDecoder,
        current_frame: usize,
    },
    Ffmpeg {
        stream: FfmpegVideoStream,
        fps: f64,
        frame_count: usize,
        next_frame_to_read: usize,
        eof: bool,
    },
}

struct ActiveMovie {
    path: PathBuf,
    allow_skip: bool,
    from_replay_intro: bool,
    elapsed_ms: f64,
    skip_requested: bool,
    length_frames: u32,
    image: Handle<Image>,
    overlay_entity: Entity,
    uses_mixer_audio: bool,
    backend: MovieBackend,
}

#[derive(Resource, Default)]
pub struct MoviePlayer {
    pending: Option<PendingMovie>,
    active: Option<ActiveMovie>,
}

impl Drop for MoviePlayer {
    fn drop(&mut self) {
        self.stop_with(None, None);
    }
}

impl MoviePlayer {
    pub fn is_playing(&self) -> bool {
        self.active.is_some() || self.pending.is_some()
    }

    /// Queues a movie to be opened in [`movie_step`].
    pub fn queue_start(
        &mut self,
        path: PathBuf,
        allow_skip: bool,
        from_replay_intro: bool,
        sound_off: bool,
    ) {
        self.pending = Some(PendingMovie {
            path,
            allow_skip,
            from_replay_intro,
            sound_off,
        });
    }

    /// Opens and begins cross-platform playback of `path`.
    /// - Cinepak (`cvid`) decodes directly in pure Rust.
    /// - Other codecs (`IV50` Indeo 5, `H264`) stream RGBA frames from `ffmpeg`.
    /// - Audio (PCM / MS ADPCM) always decodes in pure Rust into `SoundSim` (`kq8-audio`).
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        &mut self,
        path: PathBuf,
        allow_skip: bool,
        from_replay_intro: bool,
        sound_off: bool,
        game: Option<&GameDir>,
        commands: &mut Commands,
        images: &mut Assets<Image>,
        mut sound: Option<&mut SoundSim>,
    ) -> Result<u32, String> {
        self.stop_with(Some(commands), sound.as_deref_mut());

        let avi = AviFile::open(&path)?;
        let (width, height, fps) = (avi.info.video.width, avi.info.video.height, avi.info.video.fps);
        let length_frames = avi.video_frames.len() as u32;
        let label = path.file_name().and_then(|n| n.to_str()).unwrap_or("movie");

        let (initial_rgba, backend) = if avi.info.video.is_cinepak() {
            let cinepak = CinepakAvi::from_avi(avi.clone())?;
            let mut decoder = CinepakDecoder::new(width, height);
            if let Some(first) = cinepak.frame_bytes(0) {
                decoder.decode_frame(first)?;
            }
            let init = decoder.rgba().to_vec();
            (
                init,
                MovieBackend::Cinepak {
                    avi: cinepak,
                    decoder,
                    current_frame: 0,
                },
            )
        } else {
            let ffmpeg = find_ffmpeg(game).ok_or_else(|| {
                format!(
                    "ffmpeg binary not found (needed for {} video in {}; place kq8r/{} or {} next to kq8r, in the game folder, or on PATH)",
                    avi.info.video.fourcc_str(),
                    path.display(),
                    ffmpeg_binary_name(),
                    ffmpeg_binary_name()
                )
            })?;
            let stream = FfmpegVideoStream::spawn(&ffmpeg, &path, width, height)?;
            let mut init = vec![0u8; (width as usize) * (height as usize) * 4];
            for px in init.chunks_exact_mut(4) {
                px[3] = 255;
            }
            (
                init,
                MovieBackend::Ffmpeg {
                    stream,
                    fps,
                    frame_count: length_frames as usize,
                    next_frame_to_read: 0,
                    eof: false,
                },
            )
        };

        let mut img = Image::new(
            Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            initial_rgba,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        );
        img.sampler = ImageSampler::linear();
        let image = images.add(img);
        let overlay_entity = spawn_overlay(commands, image.clone());

        let mut uses_mixer_audio = false;
        if !sound_off {
            if let (Some(snd_sim), Some(audio)) = (sound, avi.decode_audio()) {
                snd_sim.start_movie_audio(Arc::new(audio), label);
                uses_mixer_audio = true;
            }
        }

        self.active = Some(ActiveMovie {
            path,
            allow_skip,
            from_replay_intro,
            elapsed_ms: 0.0,
            skip_requested: false,
            length_frames,
            image,
            overlay_entity,
            uses_mixer_audio,
            backend,
        });
        Ok(length_frames)
    }

    fn stop_with(&mut self, commands: Option<&mut Commands>, sound: Option<&mut SoundSim>) {
        self.pending = None;
        if let Some(mut active) = self.active.take() {
            if active.uses_mixer_audio {
                if let Some(snd) = sound {
                    snd.stop_movie_audio();
                }
            }
            if let Some(cmds) = commands {
                cmds.entity(active.overlay_entity).despawn();
            }
            if let MovieBackend::Ffmpeg { stream, .. } = &mut active.backend {
                stream.stop();
            }
        }
    }
}

/// Polls active movie playback, updates Cinepak or FFmpeg frames on the 4:3 UI
/// overlay, handles queued `Replay Intro` and `playMovie` requests, and schedules
/// `Replay Intro`'s post-movie 200 ms theme restart.
#[allow(clippy::too_many_arguments)]
pub fn movie_step(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut movie: Option<ResMut<MoviePlayer>>,
    mut menu: Option<ResMut<MenuView>>,
    mut sim: Option<ResMut<crate::door_view::DoorSim>>,
    mut sound: Option<ResMut<SoundSim>>,
    time: Res<Time<Real>>,
    (keys, buttons, mut key_at): (
        Res<ButtonInput<KeyCode>>,
        Res<ButtonInput<MouseButton>>,
        Option<ResMut<KeyAt>>,
    ),
    turbo: Option<Res<crate::audit_view::TurboMode>>,
    shared: Res<Shared>,
) {
    let Some(movie) = movie.as_deref_mut() else { return };

    // 0. Start any queued `Replay Intro` movie.
    if let Some(req) = movie.pending.take() {
        let game = menu.as_ref().map(|m| m.game.clone());
        match movie.start(
            req.path.clone(),
            req.allow_skip,
            req.from_replay_intro,
            req.sound_off,
            game.as_ref(),
            &mut commands,
            &mut images,
            sound.as_deref_mut(),
        ) {
            Ok(len) => {
                let msg = format!(
                    "Replay Intro started {} ({len} frames, allowSkip={}; theme.aud faded over 1 s, submenus.md rules 27-28)",
                    req.path.display(),
                    req.allow_skip,
                );
                if let Some(m) = menu.as_deref_mut() {
                    m.summary(&shared, msg);
                } else {
                    shared.log.lock().unwrap().summary(format!("movie: {msg}"));
                }
            }
            Err(e) => {
                if let Some(m) = menu.as_deref_mut() {
                    m.summary(
                        &shared,
                        format!("Replay Intro could not start {}: {e}", req.path.display()),
                    );
                    if req.from_replay_intro {
                        let more = m.state.finish_replay_intro();
                        for a in more {
                            if let kq8_core::main_menu::MenuAction::Note(n) = a {
                                m.note(n);
                            }
                        }
                        m.theme_restart_timer_ms = Some(200.0);
                        m.mark_dirty();
                    }
                } else {
                    shared.log.lock().unwrap().summary(format!(
                        "movie: failed to start {}: {e}",
                        req.path.display()
                    ));
                }
            }
        }
    }

    // 1. Drain queued `playMovie <filename>` script requests (`allowSkip = false`).
    let connor_stats = sim.as_ref().and_then(|s| s.active.world.connor_stats);
    let is_turbo = turbo.is_some_and(|t| t.0);
    if let Some(s) = sim.as_deref_mut() {
        let requests = std::mem::take(&mut s.active.world.movie_requests);
        if !requests.is_empty() && !movie.is_playing() {
            if is_turbo {
                for (name, _) in requests {
                    shared.log.lock().unwrap().summary(format!("turbo: skipped movie {name}"));
                }
                if let Some(m) = menu.as_deref_mut() {
                    if std::mem::take(&mut m.pending_credits) {
                        m.open_credits(connor_stats, sound.as_deref_mut(), &shared);
                    }
                }
                return;
            }
            let game = menu.as_ref().map(|m| m.game.clone());
            let sound_off = sound.as_ref().is_some_and(|snd| snd.output_off());
            if let (Some((name, allow_skip)), Some(game)) = (requests.into_iter().next(), game) {
                if let Some(path) = resolve_movie_path(&game, &name) {
                    if let Some(snd) = sound.as_deref_mut() {
                        snd.set_game_paused(true);
                    }
                    match movie.start(
                        path.clone(),
                        allow_skip,
                        false,
                        sound_off,
                        Some(&game),
                        &mut commands,
                        &mut images,
                        sound.as_deref_mut(),
                    ) {
                        Ok(len) => shared.log.lock().unwrap().summary(format!(
                            "movie: playMovie {name} -> {} ({len} frames, allowSkip={allow_skip}; submenus.md rule 27)",
                            path.display()
                        )),
                        Err(e) => {
                            shared.log.lock().unwrap().summary(format!("movie: failed to play {name}: {e}"));
                            if let Some(snd) = sound.as_deref_mut() {
                                snd.set_game_paused(false);
                            }
                            if let Some(m) = menu.as_deref_mut() {
                                if std::mem::take(&mut m.pending_credits) {
                                    m.open_credits(connor_stats, sound.as_deref_mut(), &shared);
                                }
                            }
                        }
                    }
                } else {
                    shared.log.lock().unwrap().summary(format!(
                        "movie: playMovie {name}: not found in game folder; continuing without error (submenus.md rule 28)"
                    ));
                    if let Some(m) = menu.as_deref_mut() {
                        if std::mem::take(&mut m.pending_credits) {
                            m.open_credits(connor_stats, sound.as_deref_mut(), &shared);
                        }
                    }
                }
            }
        }
    }

    // 2. Drive active playback (advance Cinepak or FFmpeg frames, check skip).
    let Some(active) = movie.active.as_mut() else { return };

    let dt_ms = time.delta_secs_f64() * 1000.0;
    active.elapsed_ms += dt_ms;

    // Test hook `--key menu:movie:skip,N` or `--key movie:skip,N`.
    if let Some(ka) = key_at.as_mut() {
        let n_frame = menu.as_ref().map_or(0, |m| m.total_frames);
        if let Some(pos) = ka.0.iter().position(|(name, n)| {
            let lower = name.to_ascii_lowercase();
            (lower == "menu:movie:skip" || lower == "movie:skip") && n_frame >= *n
        }) {
            let (cmd, _) = ka.0.remove(pos);
            active.skip_requested = true;
            if let Some(m) = menu.as_deref_mut() {
                m.note(format!("test --key {cmd}"));
            }
        }
    }

    let mut finished_reason: Option<&'static str> = None;
    if active.skip_requested {
        finished_reason = Some("skipped");
    } else if active.allow_skip {
        let manual_input = active.elapsed_ms >= SKIP_ARM_DELAY_MS
            && (keys.get_just_pressed().next().is_some()
                || buttons.just_pressed(MouseButton::Left)
                || buttons.just_pressed(MouseButton::Right));
        if manual_input {
            finished_reason = Some("skipped");
        }
    }

    if finished_reason.is_none() {
        let image_handle = active.image.clone();
        match &mut active.backend {
            MovieBackend::Cinepak {
                avi,
                decoder,
                current_frame,
            } => {
                let target = ((active.elapsed_ms * avi.fps) / 1000.0).floor() as usize;
                if target >= avi.frame_count() {
                    finished_reason = Some("finished");
                } else if target > *current_frame {
                    let mut decoded_any = false;
                    for f in (*current_frame + 1)..=target {
                        if let Some(chunk) = avi.frame_bytes(f) {
                            if let Err(e) = decoder.decode_frame(chunk) {
                                shared.log.lock().unwrap().summary(format!(
                                    "movie: Cinepak decode error at frame {f}: {e}"
                                ));
                                finished_reason = Some("stopped");
                                break;
                            }
                            *current_frame = f;
                            decoded_any = true;
                        }
                    }
                    if decoded_any && finished_reason.is_none() {
                        write_rgba_to_image(&mut images, &image_handle, decoder.rgba());
                    }
                }
            }
            MovieBackend::Ffmpeg {
                stream,
                fps,
                frame_count,
                next_frame_to_read,
                eof,
            } => {
                let target = ((active.elapsed_ms * *fps) / 1000.0).floor() as usize;
                if *frame_count > 0 && target >= *frame_count {
                    finished_reason = Some("finished");
                } else {
                    let mut latest: Option<Vec<u8>> = None;
                    while !*eof && *next_frame_to_read <= target {
                        let recv = stream.rx.lock().map_or(Err(TryRecvError::Disconnected), |guard| {
                            guard
                                .as_ref()
                                .map_or(Err(TryRecvError::Disconnected), |rx| rx.try_recv())
                        });
                        match recv {
                            Ok(rgba) => {
                                latest = Some(rgba);
                                *next_frame_to_read += 1;
                            }
                            Err(TryRecvError::Empty) => break,
                            Err(TryRecvError::Disconnected) => {
                                *eof = true;
                                break;
                            }
                        }
                    }
                    if let Some(rgba) = latest {
                        write_rgba_to_image(&mut images, &image_handle, &rgba);
                    }
                    if *eof && target >= *next_frame_to_read {
                        finished_reason = Some("finished");
                    }
                }
            }
        }
    }

    if let Some(reason) = finished_reason {
        let path = active.path.clone();
        let len = active.length_frames;
        let from_replay = active.from_replay_intro;
        movie.stop_with(Some(&mut commands), sound.as_deref_mut());

        if from_replay {
            if let Some(m) = menu.as_deref_mut() {
                let more = m.state.finish_replay_intro();
                for a in more {
                    if let kq8_core::main_menu::MenuAction::Note(n) = a {
                        m.note(n);
                    }
                }
                m.theme_restart_timer_ms = Some(200.0);
                m.mark_dirty();
                m.summary(
                    &shared,
                    format!(
                        "Replay Intro {reason} ({}, {len} frames): movie closed, theme.aud restart scheduled in 200 ms (submenus.md rules 27-28)",
                        path.display()
                    ),
                );
            }
        } else {
            if let Some(m) = menu.as_deref_mut() {
                if std::mem::take(&mut m.pending_credits) {
                    m.open_credits(connor_stats, sound.as_deref_mut(), &shared);
                    return;
                }
            }
            if let Some(snd) = sound.as_deref_mut() {
                snd.set_game_paused(false);
            }
            shared.log.lock().unwrap().summary(format!(
                "movie: playMovie {reason} ({}, {len} frames); gameplay resumed",
                path.display()
            ));
        }
    }
}

fn write_rgba_to_image(images: &mut Assets<Image>, handle: &Handle<Image>, src: &[u8]) {
    if let Some(mut img) = images.get_mut(handle) {
        match img.data.as_mut() {
            Some(dst) if dst.len() == src.len() => dst.copy_from_slice(src),
            _ => img.data = Some(src.to_vec()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn minimal_riff_avi_header(fourcc: &[u8; 4]) -> Vec<u8> {
        let mut strh = vec![0u8; 56];
        strh[0..4].copy_from_slice(b"vids");
        strh[4..8].copy_from_slice(fourcc);
        strh[20..24].copy_from_slice(&1u32.to_le_bytes());
        strh[24..28].copy_from_slice(&15u32.to_le_bytes());

        let mut strf = vec![0u8; 40];
        strf[0..4].copy_from_slice(&40u32.to_le_bytes());
        strf[4..8].copy_from_slice(&640i32.to_le_bytes());
        strf[8..12].copy_from_slice(&480i32.to_le_bytes());
        strf[16..20].copy_from_slice(fourcc);

        let mut strl = Vec::new();
        strl.extend_from_slice(b"strh");
        strl.extend_from_slice(&(strh.len() as u32).to_le_bytes());
        strl.extend_from_slice(&strh);
        strl.extend_from_slice(b"strf");
        strl.extend_from_slice(&(strf.len() as u32).to_le_bytes());
        strl.extend_from_slice(&strf);

        let mut avih = vec![0u8; 56];
        avih[0..4].copy_from_slice(&66_666u32.to_le_bytes());
        avih[32..36].copy_from_slice(&640u32.to_le_bytes());
        avih[36..40].copy_from_slice(&480u32.to_le_bytes());

        let mut hdrl = Vec::new();
        hdrl.extend_from_slice(b"avih");
        hdrl.extend_from_slice(&(avih.len() as u32).to_le_bytes());
        hdrl.extend_from_slice(&avih);
        hdrl.extend_from_slice(b"LIST");
        hdrl.extend_from_slice(&((4 + strl.len()) as u32).to_le_bytes());
        hdrl.extend_from_slice(b"strl");
        hdrl.extend_from_slice(&strl);

        let mut avi = Vec::new();
        avi.extend_from_slice(b"RIFF");
        avi.extend_from_slice(&((4 + 8 + 4 + hdrl.len()) as u32).to_le_bytes());
        avi.extend_from_slice(b"AVI ");
        avi.extend_from_slice(b"LIST");
        avi.extend_from_slice(&((4 + hdrl.len()) as u32).to_le_bytes());
        avi.extend_from_slice(b"hdrl");
        avi.extend_from_slice(&hdrl);
        avi
    }

    #[test]
    fn resolve_movie_path_supports_gog_and_original_cd_installs() {
        let uniq = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("kq8_movie_test_{uniq}"));
        std::fs::create_dir_all(dir.join("data")).unwrap();
        std::fs::write(dir.join("Mask.exe"), b"").unwrap();

        // GOG layout: H264 + Cinepak .avi alongside IV50 .dll, plus a CD-only .dll.
        std::fs::write(dir.join("w32opn_1.avi"), minimal_riff_avi_header(b"H264")).unwrap();
        std::fs::write(dir.join("w32opn_1.dll"), minimal_riff_avi_header(b"IV50")).unwrap();
        std::fs::write(dir.join("W32mdl_1.avi"), minimal_riff_avi_header(b"cvid")).unwrap();
        std::fs::write(dir.join("W32mdl_1.dll"), minimal_riff_avi_header(b"IV50")).unwrap();
        std::fs::write(dir.join("W32ndg_1.dll"), minimal_riff_avi_header(b"IV50")).unwrap();

        let game = GameDir::open(&dir).unwrap();
        let file_name = |p: PathBuf| p.file_name().unwrap().to_str().unwrap().to_ascii_lowercase();

        // Cinepak .avi always preferred even without ffmpeg; H264 .avi preferred when ffmpeg exists.
        assert_eq!(file_name(resolve_movie_path_with(&game, "w32opn_1.dll", true).unwrap()), "w32opn_1.avi");
        assert_eq!(file_name(resolve_movie_path_with(&game, "w32opn_1.dll", false).unwrap()), "w32opn_1.dll");
        assert_eq!(file_name(resolve_movie_path_with(&game, "W32mdl_1.dll", false).unwrap()), "w32mdl_1.avi");
        assert_eq!(file_name(resolve_movie_path_with(&game, "W32ndg_1.dll", false).unwrap()), "w32ndg_1.dll");
        assert!(resolve_movie_path_with(&game, "nonexistent.dll", true).is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn find_ffmpeg_locates_binary_in_game_dir() {
        let uniq = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("kq8_ffmpeg_test_{uniq}"));
        std::fs::create_dir_all(dir.join("data")).unwrap();
        std::fs::write(dir.join("Mask.exe"), b"").unwrap();
        let expected = dir.join(ffmpeg_binary_name());
        std::fs::write(&expected, b"").unwrap();

        let game = GameDir::open(&dir).unwrap();
        let found = find_ffmpeg(Some(&game)).unwrap();
        assert_eq!(found, expected);

        let kq8r_dir = dir.join("kq8r");
        std::fs::create_dir_all(&kq8r_dir).unwrap();
        let in_kq8r = kq8r_dir.join(ffmpeg_binary_name());
        std::fs::write(&in_kq8r, b"").unwrap();
        assert_eq!(find_ffmpeg(Some(&game)).unwrap(), in_kq8r);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ffmpeg_stream_stop_does_not_deadlock_when_channel_is_full() {
        // Fill a bounded sync_channel(4) + block a sender thread on the 5th send,
        // verifying that dropping `rx` before `join()` unblocks immediately.
        let (tx, rx) = sync_channel::<Vec<u8>>(4);
        let reader = std::thread::spawn(move || {
            for _ in 0..8 {
                if tx.send(vec![0u8; 16]).is_err() {
                    break;
                }
            }
        });
        std::thread::sleep(std::time::Duration::from_millis(20));

        let mut stream = FfmpegVideoStream {
            rx: Mutex::new(Some(rx)),
            child: Arc::new(Mutex::new(None)),
            reader: Some(reader),
        };
        let started = std::time::Instant::now();
        stream.stop();
        assert!(
            started.elapsed() < std::time::Duration::from_secs(1),
            "FfmpegVideoStream::stop took {:?} (deadlocked?)",
            started.elapsed()
        );

        // Also exercise a real ffmpeg child if both ffmpeg and a movie file exist locally.
        if let (Some(ff), Some(movie)) = (
            find_ffmpeg(None),
            [Path::new("MASK/w32opn_1.avi"), Path::new("MASK/W32opn_1.dll")]
                .into_iter()
                .find(|p| p.is_file()),
        ) {
            let mut real = FfmpegVideoStream::spawn(&ff, movie, 640, 480).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(120));
            let t0 = std::time::Instant::now();
            real.stop();
            assert!(
                t0.elapsed() < std::time::Duration::from_secs(2),
                "real FfmpegVideoStream::stop took {:?}",
                t0.elapsed()
            );
        }
    }
}
