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
use kq8_core::kq8r_settings::{DisplayMode, FpsLimit, DEFAULT_WINDOW_HEIGHT, DEFAULT_WINDOW_WIDTH};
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
        FpsLimiter { limit, next_frame: None }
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

/// Applies `mode` to the primary game window. Skipped in `--turbo` headless
/// runs so automated tests never hijack the monitor or exit compact mode.
pub fn apply_window_mode(window: &mut Window, mode: DisplayMode, turbo: bool) {
    if turbo {
        return;
    }
    window.mode = to_bevy_window_mode(mode);
    if mode == DisplayMode::Windowed {
        window
            .resolution
            .set(DEFAULT_WINDOW_WIDTH as f32, DEFAULT_WINDOW_HEIGHT as f32);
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
