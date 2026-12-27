//! Renderer and window-mode helpers for the KQ8R M7 Enhanced Options menus
//! (`docs/DESIGN.md`, "M7 Step 1").
//!
//! Draws any [`EnhancedPageView`] from `kq8_core::kq8r_menu` using the
//! original game's fonts (`45.pft`, `20.pft`, `27.pft`), background
//! (`blkbkgd.pbm`), sliders (`slider.pba`), spinning mask cursors
//! (`mskicng.pba`), and palette (`Menus.ppl`) on the `640×480` layout.

use bevy::prelude::*;
use kq8_core::gui_draw::{self, Piece};
use kq8_core::kq8r_menu::{EnhancedPageView, EnhancedRowKind, ENH_TITLE_RECT};
use kq8_core::kq8r_settings::{DisplayMode, DEFAULT_WINDOW_HEIGHT, DEFAULT_WINDOW_WIDTH};
use kq8_core::main_menu::{ITEM_FONT, TITLE_FONT};

use crate::menu_view::{MenuView, OPT_FONT, SUBMENU_BG_PICTURE};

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
