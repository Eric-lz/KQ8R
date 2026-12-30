//! Renderer and window-mode helpers for the KQ8R M7 Enhanced Options menus
//! (`docs/DESIGN.md`, "M7 Step 1").
//!
//! Draws any [`EnhancedPageView`] from `kq8_core::kq8r_menu` using the
//! original game's fonts (`45.pft`, `20.pft`, `27.pft`), background
//! (`blkbkgd.pbm`), sliders (`slider.pba`), spinning mask cursors
//! (`mskicng.pba`), and palette (`Menus.ppl`) on the `640×480` layout.

use std::time::{Duration, Instant};

use bevy::prelude::*;
use kq8_core::gui_draw::{self, Piece};
use kq8_core::kq8r_menu::{EnhancedPageView, EnhancedRowKind, ENH_TITLE_RECT};
use kq8_core::kq8r_settings::{DisplayMode, FpsLimit};
use kq8_core::main_menu::{ITEM_FONT, TITLE_FONT};

use crate::menu_view::{MenuView, OPT_FONT, SUBMENU_BG_PICTURE};

/// Optional frame-rate pacer (`--original` is always `FpsLimit::Cap15`).
#[derive(Resource)]
pub struct FpsLimiter {
    pub limit: FpsLimit,
    next_frame: Option<Instant>,
}

impl FpsLimiter {
    pub fn new(limit: FpsLimit) -> Self {
        FpsLimiter {
            limit,
            next_frame: None,
        }
    }

    pub fn set_limit(&mut self, limit: FpsLimit) {
        if self.limit != limit {
            self.limit = limit;
            self.next_frame = None;
        }
    }
}

/// Sleeps briefly at the end of each frame to enforce [`FpsLimiter::limit`].
/// Disabled in `--turbo` headless runs and during video playback.
pub fn fps_limit_step(
    mut limiter: ResMut<FpsLimiter>,
    turbo: Option<Res<crate::audit_view::TurboMode>>,
    movie: Option<Res<crate::movie_view::MoviePlayer>>,
) {
    if turbo.as_ref().is_some_and(|t| t.0) || movie.as_ref().is_some_and(|m| m.is_playing()) {
        limiter.next_frame = None;
        return;
    }
    let Some(fps) = limiter.limit.fps() else {
        limiter.next_frame = None;
        return;
    };
    let frame_dur = Duration::from_secs_f64(1.0 / fps as f64);
    let now = Instant::now();
    if let Some(target) = limiter.next_frame {
        if target > now {
            let rem = target - now;
            if rem > Duration::from_millis(2) {
                std::thread::sleep(rem - Duration::from_millis(2));
            }
            while Instant::now() < target {
                std::hint::spin_loop();
            }
        }
        limiter.next_frame = Some((target + frame_dur).max(Instant::now()));
    } else {
        limiter.next_frame = Some(now + frame_dur);
    }
}

/// Converts a [`DisplayMode`] to Bevy's [`bevy::window::WindowMode`].
pub fn to_bevy_window_mode(mode: DisplayMode) -> bevy::window::WindowMode {
    match mode {
        DisplayMode::Windowed => bevy::window::WindowMode::Windowed,
        DisplayMode::Borderless => {
            bevy::window::WindowMode::BorderlessFullscreen(bevy::window::MonitorSelection::Current)
        }
        DisplayMode::Fullscreen => bevy::window::WindowMode::Fullscreen(
            bevy::window::MonitorSelection::Current,
            bevy::window::VideoModeSelection::Current,
        ),
    }
}

/// Resolve saved preferences against the actual monitor once Bevy has
/// enumerated it. Never switch video modes during a scripted turbo run.
pub fn sync_display(
    menu: Option<ResMut<MenuView>>,
    mut windows: Query<
        (&mut Window, Option<&bevy::window::OnMonitor>),
        With<bevy::window::PrimaryWindow>,
    >,
    monitors: Query<(
        Entity,
        &bevy::window::Monitor,
        Has<bevy::window::PrimaryMonitor>,
    )>,
    turbo: Option<Res<crate::audit_view::TurboMode>>,
    mut previous: Local<Option<(Entity, DisplayMode, Option<[u32; 2]>)>>,
) {
    use bevy::window::{MonitorSelection, VideoModeSelection, WindowMode};
    let Some(mut menu) = menu else { return };
    let Ok((mut window, current)) = windows.single_mut() else {
        return;
    };
    let Some((id, monitor, _)) = current
        .and_then(|m| monitors.get(m.0).ok())
        .or_else(|| monitors.iter().find(|(_, _, primary)| *primary))
    else {
        return;
    };
    let mode = menu.kq8r_settings.display_mode;
    let requested = menu.kq8r_settings.resolution;
    let key = (id, mode, requested);
    if *previous == Some(key) {
        return;
    }
    let host = &mut menu.enh_graphics_state.host;
    if previous.as_ref().map(|p| p.0) != Some(id) {
        host.native = [monitor.physical_width, monitor.physical_height];
        host.modes = monitor
            .video_modes
            .iter()
            .map(|m| m.physical_size.to_array())
            .collect();
    }
    let pixels = host.effective(mode, requested);
    let simulate = turbo.as_ref().is_some_and(|t| t.0);
    if !simulate {
        let mut next = to_bevy_window_mode(mode);
        if mode == DisplayMode::Fullscreen && requested.is_some() {
            let mut candidates: Vec<_> = monitor.video_modes.iter().copied()
                .filter(|m| m.physical_size.to_array() == pixels).collect();
            candidates.sort_by_key(|m| std::cmp::Reverse((m.refresh_rate_millihertz, m.bit_depth)));
            let name = monitor.name.as_deref().unwrap_or_default();
            let (accepted, refusals) = crate::fullscreen_switch::first_accepted(&candidates,
                |video| crate::fullscreen_switch::change(name, video));
            if accepted.is_none() {
                host.modes.retain(|size| *size != pixels);
            }
            for reason in refusals {
                menu.note(format!("Fullscreen refused {reason}"));
            }
            let Some(video) = accepted else {
                *previous = Some(key);
                menu.note(format!("No accepted fullscreen mode for {pixels:?}, keeping the current display"));
                return;
            };
            next = WindowMode::Fullscreen(MonitorSelection::Entity(id), VideoModeSelection::Specific(video));
        }
        window.mode = next;
        if mode == DisplayMode::Windowed {
            window
                .resolution
                .set_physical_resolution(pixels[0], pixels[1]);
        }
    }
    *previous = Some(key);
    menu.note(format!(
        "Graphics {mode:?} requested {requested:?}, effective {pixels:?}, simulated={simulate}"
    ));
}

/// Use the same value column for all Enhanced sliders, including Controls.
/// The percentage can differ from the thumb position (camera sensitivity).
pub fn slider_percent<'a>(
    view: &'a MenuView,
    pieces: &mut Vec<Piece<'a>>,
    row: [i32; 4],
    percent: i32,
    enabled: bool,
) {
    if let Some(font) = view.fonts.get(&OPT_FONT.to_ascii_lowercase()) {
        let rect = [535, row[1], 600, row[3]];
        let text = format!("{percent}%");
        pieces.push(if enabled {
            Piece::Text {
                rect,
                font,
                justification: 0x9,
                text,
            }
        } else {
            Piece::TextDithered {
                rect,
                font,
                justification: 0x9,
                text,
            }
        });
    }
}

/// Renders an [`EnhancedPageView`] into a `640×480` [`gui_draw::Canvas`]
/// styled identically to the original KQ8 Options screens.
pub fn render_enhanced_page(page: &EnhancedPageView, view: &MenuView) -> gui_draw::Canvas {
    let mut pieces: Vec<Piece> = Vec::new();
    view.push_submenu_bg(&mut pieces, SUBMENU_BG_PICTURE);

    if let Some(font) = view.fonts.get(&TITLE_FONT.to_ascii_lowercase()) {
        pieces.push(Piece::Text {
            rect: ENH_TITLE_RECT,
            font,
            justification: 0xC,
            text: page.title.clone(),
        });
    }

    let font20 = view.fonts.get(&OPT_FONT.to_ascii_lowercase());
    let font27 = view.fonts.get(&ITEM_FONT.to_ascii_lowercase());

    for row in &page.rows {
        let (font, just) = match &row.kind {
            EnhancedRowKind::Link => (font20, 0xC),
            EnhancedRowKind::Back => (font27, 0xC),
            EnhancedRowKind::Slider { .. } | EnhancedRowKind::Value { .. } => (font20, 0xA),
        };
        if let Some(font) = font {
            let text = row.label.clone();
            if row.enabled {
                pieces.push(Piece::Text {
                    rect: row.label_rect,
                    font,
                    justification: just,
                    text,
                });
            } else {
                pieces.push(Piece::TextDithered {
                    rect: row.label_rect,
                    font,
                    justification: just,
                    text,
                });
            }
        }
        match &row.kind {
            EnhancedRowKind::Slider { value, track_rect } => {
                view.push_slider(&mut pieces, *track_rect, *value);
                slider_percent(view, &mut pieces, row.row_rect, *value, row.enabled);
            }
            EnhancedRowKind::Value { value } => {
                if let (Some(font), Some(rect)) = (font20, row.value_rect) {
                    if row.enabled {
                        pieces.push(Piece::Text {
                            rect,
                            font,
                            justification: 0x9,
                            text: value.clone(),
                        });
                    } else {
                        pieces.push(Piece::TextDithered {
                            rect,
                            font,
                            justification: 0x9,
                            text: value.clone(),
                        });
                    }
                }
            }
            EnhancedRowKind::Link | EnhancedRowKind::Back => {}
        }
    }

    view.push_submenu_cursors(&mut pieces, page.cursor_rects);

    pieces.reverse();
    gui_draw::draw([0, 0], [640, 480], 1.0, &pieces, &view.palette)
}
