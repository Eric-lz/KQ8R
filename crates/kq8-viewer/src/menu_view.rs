//! Main menu view (`docs/behaviour/main-menu.md`, M4 step 4f-2).
//!
//! Loads `GAME/Resource/Mainmenu.gui`, `GAME/8Gui/Menus.ppl`, the menu
//! pictures (`main18.pbm`, `45-line.pbm`, `Mskcur.pba`, `gm_win2.pbm`,
//! `g_ybtn.pba`, `g_yhibtn.pba`, `Cursgui.pba`), fonts (`27.pft`, `45.pft`,
//! `consoleg.pft`), `GAME/ENGLISH/500.MSG`, and `starttxt.txt`.
//! Draws the 640 × 480 menu in the centred 4:3 screen frame, drives the
//! core [`MainMenuState`] rules, coordinates sound pause and `theme.aud`
//! with [`SoundSim`], and logs every menu event to `kq8-artifacts/logs/menu.log`.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;

use bevy::asset::RenderAssetUsages;
use bevy::image::ImageSampler;
use bevy::input::keyboard::KeyboardInput;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use kq8_core::gui_draw::{self, Pic, Piece};
use kq8_core::journey::{belongs_to_world, Journey};
use kq8_core::kq8r_menu::{
    EnhancedAction, EnhancedGraphicsState, EnhancedOptionsState, EnhancementsState,
    RayTracingState, ENH_BACK_ROW, ENH_GRA_ROW_RECTS, ENH_OPT_ROW_RECTS, ENH_PAGE_ROW_RECTS,
    FOG_BACK_ROW, GRA_FOG_ROW, RT_BACK_ROW,
};
use kq8_core::kq8r_settings::{GameMode, Kq8rSettings, KQ8R_CONFIG_FILE};
use kq8_core::magic_map::{ConnorMapMarks, START_VIEW};
use kq8_core::main_menu::{
    self, MainMenuState, MenuAction, MenuItem, MenuPopup, MenuTexts, SaveScan, BG_PICTURE,
    CURSOR_PICTURE, GUI_FILE, ITEM_FONT, LINE_PICTURE, PALETTE_FILE, POINTER_FILE,
    POPUP_BG_PICTURE, POPUP_BG_RECT, POPUP_BTN_PICTURE, POPUP_FONT, POPUP_HI_BTN_PICTURE,
    THUMBNAIL_HEIGHT, THUMBNAIL_WIDTH, TITLE_FONT, TITLE_LINE_RECT, TITLE_RECTS,
};
use kq8_core::save_game::{KeptWorldSnapshot, SavedWorldSnapshot};
use kq8_core::submenus::{
    brightness_factor, credits_total_score, decode_thumbnail_bin, encode_thumbnail_rgba,
    move_label_rect, move_value_rect, scan_save_entries, sl_hilite_rect, sl_list_row_rect,
    world_palette_filename, ButtonPress, CreditsState, GraphicsState, MenuScreen, MoveKeysFile,
    MoveKeysState, OptionsState, SaveLoadPopup, SaveLoadState, SubmenuAction, SubmenuTexts,
    UserOptions, CREDITS_PHOTO_FILE, CREDITS_PHOTO_RECT, GRA_BRIGHTNESS_SLIDER_RECT,
    GRA_LABEL_RECTS, GRA_MODE_LABEL_RECT, GRA_RES_LABEL_RECT, GRA_ROW_COUNT, GRA_SHADOW_BITS,
    GRA_TITLE_RECT, GRA_VALUE_RECTS, LOAD_NAME_RECT, MOVE_KEY_COUNT, MOVE_TITLE_RECT,
    OPT_LABEL_RECTS, OPT_ROW_COUNT, OPT_ROW_RECTS, OPT_SLIDER_RECTS, OPT_TITLE_RECT,
    OPT_VALUE_RECTS, SAVE_NAME_RECT, SL_BG_FALLBACK, SL_BG_PICTURE, SL_BTN_PICTURE,
    SL_BUTTON_RECTS, SL_DOWN_PICTURE, SL_HIBTN_PICTURE, SL_HILITE_PICTURE, SL_LIST_FONT,
    SL_LIST_ROWS, SL_NOTMB_PICTURE, SL_POPUP_BG, SL_POPUP_BTN, SL_POPUP_FONT, SL_POPUP_HIBTN,
    SL_SAVE_BAR, SL_SAVE_BAR_RECT, SL_SAVE_RED, SL_SAVE_RED_RECT, SL_SCROLL_DOWN_RECT,
    SL_SCROLL_UP_RECT, SL_TAB_PICTURE, SL_THUMB_RECT, SL_TITLE_FONT, SL_TITLE_RECT, SL_UP_PICTURE,
    THUMBNAIL_PAL_24BIT,
};
use kq8_data::font::Font;
use kq8_data::msg::MessageFile;
use kq8_data::palette::Rgb;
use kq8_data::pvol::Pvol;
use kq8_data::{Bitmap, GameDir};

use crate::gui_view::{KeyAt, ScreenFrame};
use crate::loading_screen::LoadingScreen;
use crate::log::Log;
use crate::sound_view::SoundSim;
use crate::world_build::{KeptWorld, Persistent, RestoreSave, WorldChange, WorldEntity};
use crate::Shared;

/// Mask cursor animation speed (`interface.md` rule 26a / Q108 d: 10 fps real time).
const CURSOR_FPS: f64 = 10.0;

pub(crate) const SUBMENU_BG_PICTURE: &str = "blkbkgd.pbm";
const BLACK_PICTURE: &str = "4black.pbm";
const SUBMENU_CURSOR_PICTURE: &str = "mskicng.pba";
const SLIDER_PICTURE: &str = "slider.pba";
const SAVELOAD_PALETTE_FILE: &str = "Saveload.ppl";
const SL_POINTER_FILE: &str = "slcurgui.pba";
pub(crate) const OPT_FONT: &str = "20.pft";
const CREDITS_SMALL_FONT: &str = "20sl.pft";
const CREDITS_LARGE_FONT: &str = "27sl.pft";

/// Path for user-written config files (`Options.cs`, `movekeys.kq`) under
/// `kq8r/` (standalone) or `kq8-artifacts/user/` (dev), isolated into
/// `original/` when launched with `--original` (`AGENTS.md` rule 4).
pub fn user_config_path(filename: &str) -> PathBuf {
    crate::paths::config_file(filename)
}

/// Reads `<filename>` from `kq8-artifacts/user/` first, falling back to `MASK/` read-only.
pub fn read_user_or_game(game: &GameDir, filename: &str) -> Option<Vec<u8>> {
    let user_path = user_config_path(filename);
    if let Ok(bytes) = std::fs::read(&user_path) {
        return Some(bytes);
    }
    game.find(filename).and_then(|p| std::fs::read(p).ok())
}

/// Writes `<filename>` into `kq8-artifacts/user/<filename>`, creating parent folders as needed.
pub fn write_user_config(filename: &str, contents: &str) -> std::io::Result<PathBuf> {
    let path = user_config_path(filename);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, contents.as_bytes())?;
    Ok(path)
}

/// Directory for user-written save archives (`kq8r/save/` or `kq8-artifacts/user/save/`).
pub fn user_save_dir() -> PathBuf {
    crate::paths::user_save_dir()
}

/// Request queued by the `save` / `load` console commands, executed by `menu_step`
/// through the exact same snapshot/export/import helpers as the Pause menu.
#[derive(Debug, Clone)]
pub enum ConsoleSaveRequest {
    Save { tag: String, name: String },
    Load { tag: String },
}

/// Queue of pending `save` / `load` console commands.
#[derive(Resource, Default)]
pub struct ConsoleSaveRequests(pub Vec<ConsoleSaveRequest>);

/// Maps a Windows virtual-key code (`movekeys.kq` `KeyChar<n>`) to a Bevy `KeyCode`.
pub fn vk_to_keycode(vk: u32) -> Option<KeyCode> {
    Some(match vk {
        0x08 => KeyCode::Backspace,
        0x09 => KeyCode::Tab,
        0x0D => KeyCode::Enter,
        0x10 => KeyCode::ShiftLeft,
        0x11 => KeyCode::ControlLeft,
        0x12 => KeyCode::AltLeft,
        0x1B => KeyCode::Escape,
        0x20 => KeyCode::Space,
        0x21 => KeyCode::PageUp,
        0x22 => KeyCode::PageDown,
        0x23 => KeyCode::End,
        0x24 => KeyCode::Home,
        0x25 => KeyCode::ArrowLeft,
        0x26 => KeyCode::ArrowUp,
        0x27 => KeyCode::ArrowRight,
        0x28 => KeyCode::ArrowDown,
        0x2D => KeyCode::Insert,
        0x2E => KeyCode::Delete,
        0x30 => KeyCode::Digit0,
        0x31 => KeyCode::Digit1,
        0x32 => KeyCode::Digit2,
        0x33 => KeyCode::Digit3,
        0x34 => KeyCode::Digit4,
        0x35 => KeyCode::Digit5,
        0x36 => KeyCode::Digit6,
        0x37 => KeyCode::Digit7,
        0x38 => KeyCode::Digit8,
        0x39 => KeyCode::Digit9,
        0x41 => KeyCode::KeyA,
        0x42 => KeyCode::KeyB,
        0x43 => KeyCode::KeyC,
        0x44 => KeyCode::KeyD,
        0x45 => KeyCode::KeyE,
        0x46 => KeyCode::KeyF,
        0x47 => KeyCode::KeyG,
        0x48 => KeyCode::KeyH,
        0x49 => KeyCode::KeyI,
        0x4A => KeyCode::KeyJ,
        0x4B => KeyCode::KeyK,
        0x4C => KeyCode::KeyL,
        0x4D => KeyCode::KeyM,
        0x4E => KeyCode::KeyN,
        0x4F => KeyCode::KeyO,
        0x50 => KeyCode::KeyP,
        0x51 => KeyCode::KeyQ,
        0x52 => KeyCode::KeyR,
        0x53 => KeyCode::KeyS,
        0x54 => KeyCode::KeyT,
        0x55 => KeyCode::KeyU,
        0x56 => KeyCode::KeyV,
        0x57 => KeyCode::KeyW,
        0x58 => KeyCode::KeyX,
        0x59 => KeyCode::KeyY,
        0x5A => KeyCode::KeyZ,
        0x60 => KeyCode::Numpad0,
        0x61 => KeyCode::Numpad1,
        0x62 => KeyCode::Numpad2,
        0x63 => KeyCode::Numpad3,
        0x64 => KeyCode::Numpad4,
        0x65 => KeyCode::Numpad5,
        0x66 => KeyCode::Numpad6,
        0x67 => KeyCode::Numpad7,
        0x68 => KeyCode::Numpad8,
        0x69 => KeyCode::Numpad9,
        0x6A => KeyCode::NumpadMultiply,
        0x6B => KeyCode::NumpadAdd,
        0x6D => KeyCode::NumpadSubtract,
        0x6E => KeyCode::NumpadDecimal,
        0x6F => KeyCode::NumpadDivide,
        0x70 => KeyCode::F1,
        0x71 => KeyCode::F2,
        0x72 => KeyCode::F3,
        0x73 => KeyCode::F4,
        0x74 => KeyCode::F5,
        0x75 => KeyCode::F6,
        0x76 => KeyCode::F7,
        0x77 => KeyCode::F8,
        0x78 => KeyCode::F9,
        0x79 => KeyCode::F10,
        0x7A => KeyCode::F11,
        0x7B => KeyCode::F12,
        0xBA => KeyCode::Semicolon,
        0xBB => KeyCode::Equal,
        0xBC => KeyCode::Comma,
        0xBD => KeyCode::Minus,
        0xBE => KeyCode::Period,
        0xBF => KeyCode::Slash,
        0xC0 => KeyCode::Backquote,
        0xDB => KeyCode::BracketLeft,
        0xDC => KeyCode::Backslash,
        0xDD => KeyCode::BracketRight,
        0xDE => KeyCode::Quote,
        _ => return None,
    })
}

/// Maps a Bevy `KeyCode` back to a Windows virtual-key code for Remap Move Keys.
pub fn keycode_to_vk(key: KeyCode) -> Option<u32> {
    Some(match key {
        KeyCode::Backspace => 0x08,
        KeyCode::Tab => 0x09,
        KeyCode::Enter | KeyCode::NumpadEnter => 0x0D,
        KeyCode::ShiftLeft | KeyCode::ShiftRight => 0x10,
        KeyCode::ControlLeft | KeyCode::ControlRight => 0x11,
        KeyCode::AltLeft | KeyCode::AltRight => 0x12,
        KeyCode::Escape => 0x1B,
        KeyCode::Space => 0x20,
        KeyCode::PageUp => 0x21,
        KeyCode::PageDown => 0x22,
        KeyCode::End => 0x23,
        KeyCode::Home => 0x24,
        KeyCode::ArrowLeft => 0x25,
        KeyCode::ArrowUp => 0x26,
        KeyCode::ArrowRight => 0x27,
        KeyCode::ArrowDown => 0x28,
        KeyCode::Insert => 0x2D,
        KeyCode::Delete => 0x2E,
        KeyCode::Digit0 => 0x30,
        KeyCode::Digit1 => 0x31,
        KeyCode::Digit2 => 0x32,
        KeyCode::Digit3 => 0x33,
        KeyCode::Digit4 => 0x34,
        KeyCode::Digit5 => 0x35,
        KeyCode::Digit6 => 0x36,
        KeyCode::Digit7 => 0x37,
        KeyCode::Digit8 => 0x38,
        KeyCode::Digit9 => 0x39,
        KeyCode::KeyA => 0x41,
        KeyCode::KeyB => 0x42,
        KeyCode::KeyC => 0x43,
        KeyCode::KeyD => 0x44,
        KeyCode::KeyE => 0x45,
        KeyCode::KeyF => 0x46,
        KeyCode::KeyG => 0x47,
        KeyCode::KeyH => 0x48,
        KeyCode::KeyI => 0x49,
        KeyCode::KeyJ => 0x4A,
        KeyCode::KeyK => 0x4B,
        KeyCode::KeyL => 0x4C,
        KeyCode::KeyM => 0x4D,
        KeyCode::KeyN => 0x4E,
        KeyCode::KeyO => 0x4F,
        KeyCode::KeyP => 0x50,
        KeyCode::KeyQ => 0x51,
        KeyCode::KeyR => 0x52,
        KeyCode::KeyS => 0x53,
        KeyCode::KeyT => 0x54,
        KeyCode::KeyU => 0x55,
        KeyCode::KeyV => 0x56,
        KeyCode::KeyW => 0x57,
        KeyCode::KeyX => 0x58,
        KeyCode::KeyY => 0x59,
        KeyCode::KeyZ => 0x5A,
        KeyCode::Numpad0 => 0x60,
        KeyCode::Numpad1 => 0x61,
        KeyCode::Numpad2 => 0x62,
        KeyCode::Numpad3 => 0x63,
        KeyCode::Numpad4 => 0x64,
        KeyCode::Numpad5 => 0x65,
        KeyCode::Numpad6 => 0x66,
        KeyCode::Numpad7 => 0x67,
        KeyCode::Numpad8 => 0x68,
        KeyCode::Numpad9 => 0x69,
        KeyCode::NumpadMultiply => 0x6A,
        KeyCode::NumpadAdd => 0x6B,
        KeyCode::NumpadSubtract => 0x6D,
        KeyCode::NumpadDecimal => 0x6E,
        KeyCode::NumpadDivide => 0x6F,
        KeyCode::F1 => 0x70,
        KeyCode::F2 => 0x71,
        KeyCode::F3 => 0x72,
        KeyCode::F4 => 0x73,
        KeyCode::F5 => 0x74,
        KeyCode::F6 => 0x75,
        KeyCode::F7 => 0x76,
        KeyCode::F8 => 0x77,
        KeyCode::F9 => 0x78,
        KeyCode::F10 => 0x79,
        KeyCode::F11 => 0x7A,
        KeyCode::F12 => 0x7B,
        KeyCode::Semicolon => 0xBA,
        KeyCode::Equal => 0xBB,
        KeyCode::Comma => 0xBC,
        KeyCode::Minus => 0xBD,
        KeyCode::Period => 0xBE,
        KeyCode::Slash => 0xBF,
        KeyCode::Backquote => 0xC0,
        KeyCode::BracketLeft => 0xDB,
        KeyCode::Backslash => 0xDC,
        KeyCode::BracketRight => 0xDD,
        KeyCode::Quote => 0xDE,
        _ => return None,
    })
}

fn just_pressed_vk(keys: &ButtonInput<KeyCode>) -> Option<u32> {
    keys.get_just_pressed().find_map(|&k| keycode_to_vk(k))
}

#[derive(Component)]
pub struct MenuRoot;

#[derive(Component)]
pub struct MenuCanvasNode;

#[derive(Component)]
pub struct MenuCamera;

/// In-memory 160 × 120 thumbnail saved when Escape / the mask button opens
/// the menu from gameplay (`main-menu.md` rules 7.3, 22, "Do not reproduce" 3).
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct SavedThumbnail {
    pub width: u32,
    pub height: u32,
    pub world: String,
    pub pixels: Vec<u8>,
}

/// Pending Main Menu open while a 1-frame GPU screenshot capture completes.
#[derive(Debug, Clone)]
pub struct PendingMenuOpen {
    pub world: String,
    pub how: String,
    pub screenshot_spawned: bool,
    pub captured: bool,
    pub wait_frames: u32,
}

#[derive(Resource)]
pub struct MenuView {
    pub game: GameDir,
    pub game_mode: GameMode,
    pub kq8r_settings: Kq8rSettings,
    pub style_before_override: Option<kq8_core::kq8r_settings::CameraStyle>,
    pub state: MainMenuState,
    pub screen: MenuScreen,
    pub texts: MenuTexts,
    pub submenu_texts: SubmenuTexts,
    pub options: UserOptions,
    pub options_state: OptionsState,
    pub graphics_state: GraphicsState,
    pub enh_options_state: EnhancedOptionsState,
    pub enh_graphics_state: EnhancedGraphicsState,
    pub enhancements_state: EnhancementsState,
    pub ray_tracing_state: RayTracingState,
    pub movekeys_state: MoveKeysState,
    controls: controls_page::Controls,
    pub saveload_state: Option<SaveLoadState>,
    pub sl_preview_rgba: Option<Vec<u8>>,
    sl_preview_rev: u64,
    pub hidden_saveload_entries: BTreeSet<String>,
    pub credits_state: Option<CreditsState>,
    pub slider_drag: Option<usize>,
    pub gra_brightness_drag: bool,
    pub enh_slider_drag: Option<usize>,
    pub msg400: Option<MessageFile>,
    #[allow(dead_code)]
    pub msg500: Option<MessageFile>,
    pub palette: [Rgb; 256],
    pub saveload_palette: [Rgb; 256],
    files: HashMap<String, Vec<Bitmap>>,
    pub(crate) fonts: HashMap<String, Font>,
    pub now_ms: f64,
    pub total_frames: u64,
    pub pending_actions: Vec<MenuAction>,
    pub thumbnail: Option<SavedThumbnail>,
    pub pending_open: Option<PendingMenuOpen>,
    pub hidden_ui_before_capture: Vec<(Entity, Visibility)>,
    /// Countdown (seconds) after Connor enters `Mode::Dead` before the menu
    /// opens (`main-menu.md` rule 25: "in handsOff for a couple of seconds").
    pub death_timer: Option<f64>,
    pub death_handled: bool,
    /// Countdown (ms) after `Replay Intro` ends before restarting `theme.aud` (`submenus.md` rule 27).
    pub theme_restart_timer_ms: Option<f64>,
    /// Open Credits screen once the active `playAvi` film ends (`temple4/vortrap.cs` `doCredits`).
    pub pending_credits: bool,
    last_drawn_key: Option<MenuDrawKey>,
    pub log: Option<Log>,
}

#[derive(Debug, Clone, PartialEq)]
struct MenuDrawKey {
    screen: MenuScreen,
    selected: MenuItem,
    enabled_mask: u8,
    cursor_frame: usize,
    popup: Option<MenuPopup>,
    options_selected: usize,
    enh_options_selected: usize,
    options_sliders: [i32; 3],
    options_flags: (bool, u8, bool, u32, i32, bool),
    graphics_selected: usize,
    enh_graphics_selected: usize,
    display_list: Option<kq8_core::kq8r_menu::DisplayList>,
    enhancements_selected: usize,
    ray_tracing_selected: usize,
    ray_tracing_fog_page: bool,
    kq8r_settings: Kq8rSettings,
    movekeys_state: (usize, Option<usize>, Option<usize>, Vec<(u32, String)>),
    saveload_state: Option<(bool, usize, usize, usize, Option<ButtonPress>, String, bool, Option<SaveLoadPopup>, Option<ButtonPress>, usize, u64)>,
    credits_page: Option<usize>,
    target_px: [u32; 2],
}

fn find_bytes(game: &GameDir, candidates: &[&str]) -> Option<(String, Vec<u8>)> {
    candidates.iter().find_map(|&rel| {
        let p = game.find(rel)?;
        Some((rel.to_string(), std::fs::read(p).ok()?))
    })
}

/// Loads the Save/Load background picture: prefers `save4x6.pbm` (patched /
/// `kqmoefix` 640×480) and falls back to `saveload.pbm` (stock GOG/CD 640×480).
fn load_saveload_bg(game: &GameDir) -> Option<(String, Vec<Bitmap>)> {
    for name in [SL_BG_PICTURE, SL_BG_FALLBACK] {
        let rel1 = format!("GAME/8Gui/{name}");
        let rel2 = format!("GAME/Resource/{name}");
        if let Some((path, bytes)) = find_bytes(game, &[&rel1, &rel2]) {
            if let Ok(bmp) = Bitmap::parse(&bytes) {
                return Some((path, vec![bmp]));
            }
        }
    }
    None
}

#[path = "controls_page.rs"]
mod controls_page;

impl MenuView {
    pub fn load(
        game: &GameDir,
        skip_at_startup: bool,
        game_mode: GameMode,
        kq8r_settings: Kq8rSettings,
        main_log: &mut Log,
    ) -> Self {
        let mut log = match Log::create("menu") {
            Ok(l) => Some(l),
            Err(e) => {
                main_log.summary(format!("menu: cannot create menu.log: {e}"));
                None
            }
        };
        if let Some(l) = &mut log {
            l.detail("menu.log: main menu events, item selection, popups, save scan, combat level, pause and theme music (docs/behaviour/main-menu.md)");
        }

        let palette = match find_bytes(game, &[&format!("GAME/8Gui/{PALETTE_FILE}"), &format!("GAME/Resource/{PALETTE_FILE}")])
            .and_then(|(_, b)| kq8_data::Palette::parse(&b).ok())
        {
            Some(p) => kq8_data::palette::as_shown(p.colors),
            None => {
                main_log.summary(format!("menu: {PALETTE_FILE} not found; using greyscale fallback"));
                std::array::from_fn(|i| [i as u8, i as u8, i as u8])
            }
        };
        let saveload_palette = match find_bytes(game, &[&format!("GAME/Resource/{SAVELOAD_PALETTE_FILE}"), &format!("GAME/8Gui/{SAVELOAD_PALETTE_FILE}")])
            .and_then(|(_, b)| kq8_data::Palette::parse(&b).ok())
        {
            Some(p) => kq8_data::palette::as_shown(p.colors),
            None => {
                main_log.summary(format!("menu: {SAVELOAD_PALETTE_FILE} not found; falling back to {PALETTE_FILE}"));
                palette
            }
        };

        let gui_ok = find_bytes(game, &[&format!("GAME/Resource/{GUI_FILE}"), &format!("GAME/8Gui/{GUI_FILE}")])
            .and_then(|(_, b)| kq8_data::gui::parse(&b).ok())
            .map(|c| c.controls.len())
            .unwrap_or(0);

        let msg500 = find_bytes(game, &["GAME/ENGLISH/500.MSG"]).and_then(|(_, b)| MessageFile::parse(500, &b).ok());
        let msg400 = find_bytes(game, &["GAME/ENGLISH/400.MSG"]).and_then(|(_, b)| MessageFile::parse(400, &b).ok());
        let starttxt = find_bytes(game, &["starttxt.txt"]).map(|(_, b)| b);
        let texts = MenuTexts::from_msg_and_title(msg500.as_ref(), starttxt.as_deref());
        let submenu_texts = SubmenuTexts::from_msg(msg500.as_ref());
        let options = read_user_or_game(game, "Options.cs")
            .map(|b| UserOptions::parse(&b))
            .unwrap_or_default();
        let options_state = OptionsState::from_options(&options);
        let enh_options_state = EnhancedOptionsState::from_options(&options);
        let movekeys_file = read_user_or_game(game, "movekeys.kq")
            .map(|b| MoveKeysFile::parse(&b))
            .unwrap_or_default();
        let movekeys_state = MoveKeysState::new(movekeys_file);

        let mut files = HashMap::new();
        for name in [
            BG_PICTURE,
            LINE_PICTURE,
            CURSOR_PICTURE,
            POPUP_BG_PICTURE,
            POPUP_BTN_PICTURE,
            POPUP_HI_BTN_PICTURE,
            POINTER_FILE,
            SL_POINTER_FILE,
            SUBMENU_BG_PICTURE,
            BLACK_PICTURE,
            SUBMENU_CURSOR_PICTURE,
            SLIDER_PICTURE,
            CREDITS_PHOTO_FILE,
            SL_HILITE_PICTURE,
            SL_BTN_PICTURE,
            SL_HIBTN_PICTURE,
            SL_UP_PICTURE,
            SL_DOWN_PICTURE,
            SL_TAB_PICTURE,
            SL_NOTMB_PICTURE,
            SL_POPUP_BG,
            SL_POPUP_BTN,
            SL_POPUP_HIBTN,
            SL_SAVE_BAR,
            SL_SAVE_RED,
        ] {
            let rel1 = format!("GAME/8Gui/{name}");
            let rel2 = format!("GAME/Resource/{name}");
            if let Some((_, bytes)) = find_bytes(game, &[&rel1, &rel2]) {
                let parsed = if name.to_ascii_lowercase().ends_with(".pba") {
                    kq8_data::font::bitmap_array(&bytes)
                } else {
                    Bitmap::parse(&bytes).map(|b| vec![b])
                };
                if let Ok(bmps) = parsed {
                    files.insert(name.to_ascii_lowercase(), bmps);
                }
            }
        }
        let sl_bg_note = match load_saveload_bg(game) {
            Some((path, bmps)) => {
                let dims = bmps.first().map_or((0, 0), |b| (b.width, b.height));
                files.insert(SL_BG_PICTURE.to_ascii_lowercase(), bmps);
                format!("menu: save/load background {path} ({}x{})", dims.0, dims.1)
            }
            None => {
                let msg = format!(
                    "menu: save/load background missing ({SL_BG_PICTURE} and {SL_BG_FALLBACK} not found)"
                );
                main_log.summary(&msg);
                msg
            }
        };
        if let Some(l) = &mut log {
            l.detail(sl_bg_note);
        }

        let mut fonts = HashMap::new();
        for name in [
            ITEM_FONT,
            TITLE_FONT,
            POPUP_FONT,
            OPT_FONT,
            CREDITS_SMALL_FONT,
            CREDITS_LARGE_FONT,
            SL_TITLE_FONT,
            SL_POPUP_FONT,
        ] {
            let rel1 = format!("GAME/8Gui/{name}");
            let rel2 = format!("GAME/Resource/{name}");
            if let Some((_, bytes)) = find_bytes(game, &[&rel1, &rel2]) {
                if let Ok(f) = Font::parse(&bytes) {
                    fonts.insert(name.to_ascii_lowercase(), f);
                }
            }
        }

        let (state, pending_actions) = if skip_at_startup {
            (MainMenuState::new_skipped_at_startup(), Vec::new())
        } else {
            let scan = Self::scan_saves(game, &Default::default());
            MainMenuState::new_at_startup(scan, &texts)
        };

        let head = format!(
            "menu: mode={} (display={}, fps={}, smooth={}, widescreen_hud={}); {GUI_FILE} ({gui_ok} controls) in {PALETTE_FILE}; title {:?} / {:?}; {} pictures, {} fonts loaded; startup {}",
            game_mode.label(),
            kq8r_settings.display_mode.config_value(),
            kq8r_settings.fps_limit.config_value(),
            kq8r_settings.smooth_animations,
            kq8r_settings.widescreen_hud,
            texts.title[0],
            texts.title[1],
            files.len(),
            fonts.len(),
            if skip_at_startup { "skipped (--skip-menu / direct world launch)" } else { "shown (New selected)" }
        );
        main_log.summary(&head);
        if let Some(l) = &mut log {
            l.summary(&head);
        }

        MenuView {
            game: game.clone(),
            game_mode,
            kq8r_settings,
            state,
            screen: MenuScreen::MainMenu,
            texts,
            submenu_texts,
            options,
            options_state,
            graphics_state: GraphicsState::default(),
            enh_options_state,
            style_before_override: None,
            enh_graphics_state: EnhancedGraphicsState::default(),
            enhancements_state: EnhancementsState::default(),
            ray_tracing_state: RayTracingState::default(),
            movekeys_state,
            controls: Default::default(),
            saveload_state: None,
            sl_preview_rgba: None,
            sl_preview_rev: 0,
            hidden_saveload_entries: BTreeSet::new(),
            credits_state: None,
            slider_drag: None,
            gra_brightness_drag: false,
            enh_slider_drag: None,
            msg400,
            msg500,
            palette,
            saveload_palette,
            files,
            fonts,
            now_ms: 0.0,
            total_frames: 0,
            pending_actions,
            thumbnail: None,
            pending_open: None,
            hidden_ui_before_capture: Vec::new(),
            death_timer: None,
            death_handled: false,
            theme_restart_timer_ms: None,
            pending_credits: false,
            last_drawn_key: None,
            log,
        }
    }

    pub fn game_save_dir(game: &GameDir) -> PathBuf {
        game.find("save").unwrap_or_else(|| game.root().join("save"))
    }

    pub fn scan_saves(game: &GameDir, ignored: &BTreeSet<String>) -> SaveScan {
        let user_dir = user_save_dir();
        let game_dir = Self::game_save_dir(game);
        let entries = scan_save_entries(&user_dir, &game_dir, ignored);
        if !entries.is_empty() {
            let game_scan = if game_dir.exists() {
                main_menu::scan_save_folder(&game_dir, ignored)
            } else {
                SaveScan::default()
            };
            return SaveScan {
                total_files: entries.len().max(game_scan.total_files),
                valid_saves: entries.len(),
                first_corrupt: game_scan.first_corrupt,
            };
        }
        match game.find("save") {
            Some(dir) => main_menu::scan_save_folder(&dir, ignored),
            None => SaveScan::default(),
        }
    }

    pub fn is_capturing_thumbnail(&self) -> bool {
        self.pending_open.is_some()
    }

    fn current_thumbnail_bin(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(4 + (THUMBNAIL_WIDTH * THUMBNAIL_HEIGHT) as usize);
        out.extend_from_slice(&THUMBNAIL_PAL_24BIT.to_le_bytes());
        if let Some(t) = &self.thumbnail {
            let count = (THUMBNAIL_WIDTH * THUMBNAIL_HEIGHT) as usize;
            out.extend_from_slice(&t.pixels[..t.pixels.len().min(count)]);
            out.resize(4 + count, 0);
        } else {
            out.resize(4 + (THUMBNAIL_WIDTH * THUMBNAIL_HEIGHT) as usize, 0);
        }
        out
    }

    fn refresh_saveload_preview(&mut self) {
        let Some(sl) = self.saveload_state.as_ref() else {
            self.sl_preview_rgba = None;
            self.sl_preview_rev = self.sl_preview_rev.wrapping_add(1);
            return;
        };
        if sl.is_save {
            self.sl_preview_rgba = if self.thumbnail.is_some() {
                let bin = self.current_thumbnail_bin();
                decode_thumbnail_bin(&bin, &self.saveload_palette, None)
            } else {
                None
            };
            self.sl_preview_rev = self.sl_preview_rev.wrapping_add(1);
            return;
        }
        self.sl_preview_rgba = sl
            .selected_entry()
            .and_then(|e| self.load_thumbnail_from_path(&e.path));
        self.sl_preview_rev = self.sl_preview_rev.wrapping_add(1);
    }

    fn load_thumbnail_from_path(&self, path: &std::path::Path) -> Option<Vec<u8>> {
        let bytes = std::fs::read(path).ok()?;
        let pvol = Pvol::parse(bytes).ok()?;
        let chunk = pvol.find("current.bin")?;
        let raw = pvol.data(chunk).ok()?;
        let world_pal = if raw.len() >= 4
            && u32::from_le_bytes(raw[0..4].try_into().ok()?) != THUMBNAIL_PAL_24BIT
        {
            pvol.find("worldName")
                .and_then(|c| pvol.data(c).ok())
                .map(|b| {
                    let end = b.iter().position(|&ch| ch == 0).unwrap_or(b.len());
                    String::from_utf8_lossy(&b[..end]).trim().to_string()
                })
                .and_then(|name| world_palette_filename(&name))
                .and_then(|ppl| find_bytes(&self.game, &[&format!("GAME/Resource/{ppl}")]))
                .and_then(|(_, b)| kq8_data::Palette::parse(&b).ok())
                .map(|p| kq8_data::palette::as_shown(p.colors))
        } else {
            None
        };
        decode_thumbnail_bin(raw, &self.saveload_palette, world_pal.as_ref())
    }

    fn scan_saveload_entries(&self) -> Vec<kq8_core::submenus::SaveEntry> {
        let mut hidden = self.state.corrupt_saves_ignored.clone();
        hidden.extend(self.hidden_saveload_entries.iter().cloned());
        scan_save_entries(&user_save_dir(), &Self::game_save_dir(&self.game), &hidden)
    }

    pub fn note(&mut self, line: impl AsRef<str>) {
        if let Some(l) = &mut self.log {
            l.detail(format!("t {:8.3} s (frame {}): {}", self.now_ms / 1000.0, self.total_frames, line.as_ref()));
        }
    }

    pub fn mark_dirty(&mut self) {
        self.last_drawn_key = None;
    }

    pub fn summary(&mut self, main_log: &Shared, line: impl AsRef<str>) {
        let s = line.as_ref();
        self.note(s);
        main_log.log.lock().unwrap().summary(format!("menu: {s}"));
    }

    /// Queues opening the main menu from gameplay after a 1-frame 160 × 120
    /// screenshot capture (`main-menu.md` rules 7, 22, "Do not reproduce" 3).
    pub fn request_open_from_gameplay(
        &mut self,
        world_name: &str,
        how: &str,
        sound: Option<&mut SoundSim>,
        _shared: &Shared,
    ) {
        if self.state.open || self.pending_open.is_some() {
            return;
        }
        if let Some(snd) = sound {
            snd.set_game_paused(true);
        }
        self.thumbnail = None;
        self.pending_open = Some(PendingMenuOpen {
            world: world_name.to_string(),
            how: how.to_string(),
            screenshot_spawned: false,
            captured: false,
            wait_frames: 0,
        });
        self.note(format!(
            "queued 160x120 thumbnail capture before opening main menu ({how}) in {world_name}"
        ));
    }

    /// Finishes opening the main menu from gameplay after thumbnail capture
    /// (`main-menu.md` rules 7, 8), preserving `self.thumbnail`.
    fn finish_open_from_gameplay(
        &mut self,
        world_name: &str,
        how: &str,
        sound: Option<&mut SoundSim>,
        shared: &Shared,
    ) {
        self.screen = MenuScreen::MainMenu;
        self.credits_state = None;
        self.saveload_state = None;
        self.sl_preview_rgba = None;
        self.slider_drag = None;
        if let Some(snd) = sound {
            snd.set_game_paused(true);
        }
        let captured = self.thumbnail.is_some();
        let scan = Self::scan_saves(&self.game, &self.state.corrupt_saves_ignored);
        let texts = self.texts.clone();
        let actions = self.state.open_from_gameplay(scan, &texts, how);
        self.last_drawn_key = None;
        self.summary(
            shared,
            format!(
                "opened from gameplay ({how}) in {world_name}: 160x120 thumbnail captured={captured} (rule 22), game & world sounds paused (rule 7.2), chosen={:?}",
                self.state.selected
            ),
        );
        self.pending_actions.extend(actions);
    }

    /// Opens the main menu after Connor's death (`main-menu.md` rule 25).
    pub fn open_on_death(&mut self, world_name: &str, sound: Option<&mut SoundSim>, shared: &Shared) {
        self.screen = MenuScreen::MainMenu;
        self.credits_state = None;
        self.saveload_state = None;
        self.sl_preview_rgba = None;
        self.slider_drag = None;
        if let Some(snd) = sound {
            snd.set_game_paused(true);
        }
        let scan = Self::scan_saves(&self.game, &self.state.corrupt_saves_ignored);
        let texts = self.texts.clone();
        let actions = self.state.open_on_death(scan, &texts);
        self.last_drawn_key = None;
        self.summary(
            shared,
            format!("opened after Connor's death in {world_name} (rule 25): Save & Back to Game off, New chosen"),
        );
        self.pending_actions.extend(actions);
    }

    /// `killGame` (`script-commands.md` rule 12l, Batch 7): clears active game flag.
    pub fn kill_game(&mut self, shared: &Shared) {
        self.state.kill_game();
        self.last_drawn_key = None;
        self.summary(shared, "killGame: active game ended; Save & Back to Game disabled on Main Menu");
    }

    /// `doCredits` (`script-commands.md` rule 12l, Batch 7): switches straight to Credits (`screen 8`).
    pub fn open_credits(
        &mut self,
        stats: Option<kq8_core::stats::ConnorStats>,
        sound: Option<&mut SoundSim>,
        shared: &Shared,
    ) {
        let (level, xp, score) = stats
            .map(|c| (c.level, c.stats.0[4], credits_total_score(c.level, c.stats.0[4])))
            .unwrap_or((0, 0, 0));
        if let Some(snd) = sound {
            snd.set_game_paused(true);
        }
        let cs = CreditsState::from_msg(self.msg400.as_ref(), score);
        let count = cs.pages.len();
        self.credits_state = Some(cs);
        self.saveload_state = None;
        self.sl_preview_rgba = None;
        self.slider_drag = None;
        self.state.open = true;
        self.screen = MenuScreen::Credits;
        self.last_drawn_key = None;
        self.pending_actions.push(MenuAction::StartTheme);
        self.summary(
            shared,
            format!("doCredits: opened Credits screen ({count} pages from 400.MSG, level={level}, xp={xp}, score={score}; script-commands.md rule 12l)"),
        );
    }

    fn cursor_frame_count(&self) -> usize {
        self.files.get(&CURSOR_PICTURE.to_ascii_lowercase()).map_or(1, |v| v.len().max(1))
    }

    fn cursor_frame(&self) -> usize {
        let n = self.cursor_frame_count();
        ((self.now_ms / (1000.0 / CURSOR_FPS)) as usize) % n
    }

    fn submenu_cursor_frame(&self) -> usize {
        let n = self.files.get(&SUBMENU_CURSOR_PICTURE.to_ascii_lowercase()).map_or(1, |v| v.len().max(1));
        ((self.now_ms / (1000.0 / CURSOR_FPS)) as usize) % n
    }

    fn draw_key(&self, target_px: [u32; 2]) -> MenuDrawKey {
        let mut mask = 0u8;
        for item in MenuItem::ALL {
            if self.state.is_enabled(item) {
                mask |= 1 << item.index();
            }
        }
        let cursor_frame = if self.screen == MenuScreen::MainMenu {
            self.cursor_frame()
        } else {
            self.submenu_cursor_frame()
        };
        MenuDrawKey {
            screen: self.screen,
            selected: self.state.selected,
            enabled_mask: mask,
            cursor_frame,
            popup: self.state.popup.clone(),
            options_selected: self.options_state.selected,
            enh_options_selected: self.enh_options_state.selected,
            options_sliders: if self.game_mode.is_enhanced() {
                [
                    self.enh_options_state.music_slider,
                    self.enh_options_state.sfx_slider,
                    self.enh_options_state.speech_slider,
                ]
            } else {
                [
                    self.options_state.music_slider,
                    self.options_state.sfx_slider,
                    self.options_state.speech_slider,
                ]
            },
            options_flags: (
                self.options.captions,
                self.options.not_starting_help,
                self.options.dynamic_lighting,
                self.options.shadow_mask,
                self.options.brightness,
                self.options.mode_800,
            ),
            graphics_selected: self.graphics_state.selected,
            enh_graphics_selected: self.enh_graphics_state.selected,
            display_list: self.enh_graphics_state.list.clone(),
            enhancements_selected: self.enhancements_state.selected,
            ray_tracing_selected: self.ray_tracing_state.selected,
            ray_tracing_fog_page: self.ray_tracing_state.fog_page,
            kq8r_settings: self.kq8r_settings.clone(),
            movekeys_state: (
                self.movekeys_state.selected,
                self.movekeys_state.capturing,
                self.movekeys_state.invalid_key_row,
                self.movekeys_state
                    .file
                    .bindings
                    .iter()
                    .map(|b| (b.vk, b.name_tag.clone()))
                    .collect(),
            ),
            saveload_state: self.saveload_state.as_ref().map(|s| {
                (
                    s.is_save,
                    s.top_index,
                    s.selected_row,
                    s.active_button,
                    s.button_pressed,
                    s.typed_name.clone(),
                    s.caret_visible,
                    s.popup.clone(),
                    s.popup_pressed,
                    s.entries.len(),
                    self.sl_preview_rev,
                )
            }),
            credits_page: self.credits_state.as_ref().map(|c| c.page),
            target_px,
        }
    }

    pub(crate) fn push_slider<'a>(&'a self, pieces: &mut Vec<Piece<'a>>, rect: [i32; 4], val: i32) {
        let Some(frames) = self.files.get(&SLIDER_PICTURE.to_ascii_lowercase()) else {
            return;
        };
        if let Some(track) = frames.first().and_then(Pic::of) {
            pieces.push(Piece::Picture {
                rect,
                pic: track,
                stretch: true,
            });
        }
        if let Some(knob) = frames.get(1).or_else(|| frames.first()).and_then(Pic::of) {
            let kw = knob.width as i32;
            let kh = knob.height as i32;
            let span = (rect[2] - rect[0] - kw).max(0);
            let kx = rect[0] + (span * val.clamp(0, 100)) / 100;
            pieces.push(Piece::Picture {
                rect: [kx, rect[1], kx + kw, rect[1] + kh],
                pic: knob,
                stretch: false,
            });
        }
    }

    pub(crate) fn push_submenu_cursors<'a>(&'a self, pieces: &mut Vec<Piece<'a>>, rects: [[i32; 4]; 2]) {
        if let Some(frames) = self.files.get(&SUBMENU_CURSOR_PICTURE.to_ascii_lowercase()) {
            let f = self.submenu_cursor_frame().min(frames.len().saturating_sub(1));
            if let Some(pic) = frames.get(f).and_then(Pic::of) {
                for rect in rects {
                    pieces.push(Piece::Picture { rect, pic, stretch: true });
                }
            }
        }
    }

    pub(crate) fn push_submenu_bg<'a>(&'a self, pieces: &mut Vec<Piece<'a>>, file: &str) {
        if let Some(bmp) = self.files.get(&file.to_ascii_lowercase()).and_then(|v| v.first()) {
            if let Some(mut pic) = Pic::of(bmp) {
                pic.see_through = false;
                pieces.push(Piece::Picture { rect: [0, 0, 640, 480], pic, stretch: true });
            }
        }
    }

    fn saveload_hilite_rgb(&self) -> [u8; 3] {
        let idx = self
            .files
            .get(&SL_HILITE_PICTURE.to_ascii_lowercase())
            .and_then(|v| v.first())
            .and_then(|b| b.pixels.iter().copied().find(|&p| p != 0))
            .unwrap_or(128);
        self.saveload_palette[idx as usize]
    }

    /// Renders the active menu screen into a [`gui_draw::Canvas`].
    pub fn render_canvas(&self, target_px: [u32; 2]) -> gui_draw::Canvas {
        match self.screen {
            MenuScreen::Options if self.game_mode.is_enhanced() => {
                let page = self.enh_options_state.view(&self.submenu_texts, &self.options);
                return crate::menu_enhanced::render_enhanced_page(&page, self);
            }
            MenuScreen::Graphics if self.game_mode.is_enhanced() => {
                let page = self
                    .enh_graphics_state
                    .view(&self.submenu_texts, &self.options, &self.kq8r_settings);
                let mut canvas = crate::menu_enhanced::render_enhanced_page(&page, self);
                if let (Some(list), Some(font)) = (&self.enh_graphics_state.list,self.fonts.get(&OPT_FONT.to_ascii_lowercase())) {
                    for (i,(label,_)) in list.entries.iter().enumerate() {
                        let rect = list.rect(i);
                        canvas.fill(rect, if list.cursor == i {[108,82,39]} else {[17,15,13]},1.0);
                        canvas.text(rect,font,0xC,label,1.0,&self.palette);
                    }
                }
                return canvas;
            }
            MenuScreen::Enhancements => {
                let page = self
                    .enhancements_state
                    .view(&self.submenu_texts, &self.kq8r_settings);
                return crate::menu_enhanced::render_enhanced_page(&page, self);
            }
            MenuScreen::RayTracing => {
                let page = self
                    .ray_tracing_state
                    .view(&self.submenu_texts, &self.kq8r_settings);
                return crate::menu_enhanced::render_enhanced_page(&page, self);
            }
            MenuScreen::Options => return self.render_options(),
            MenuScreen::Graphics => return self.render_graphics(),
            MenuScreen::MoveKeys => return self.render_movekeys(),
            MenuScreen::LoadGame | MenuScreen::SaveGame => return self.render_saveload(target_px),
            MenuScreen::Credits => return self.render_credits(),
            _ => {}
        }
        // `gui_draw::draw` draws `pieces` in reverse order (first element on top),
        // so we build `pieces` from bottom layer to top layer and reverse at the end.
        let mut pieces: Vec<Piece> = Vec::new();

        // 1. Background `main18.pbm` (640 x 480, opaque colour 0).
        if let Some(bmp) = self.files.get(&BG_PICTURE.to_ascii_lowercase()).and_then(|v| v.first()) {
            if let Some(mut pic) = Pic::of(bmp) {
                pic.see_through = false;
                pieces.push(Piece::Picture { rect: [0, 0, 640, 480], pic, stretch: true });
            }
        }

        // 2. Title lines (`45.pft`) and separator (`45-line.pbm`).
        if let Some(font) = self.fonts.get(&TITLE_FONT.to_ascii_lowercase()) {
            pieces.push(Piece::Text {
                rect: TITLE_RECTS[0],
                font,
                justification: 0xC,
                text: self.texts.title[0].clone(),
            });
            pieces.push(Piece::Text {
                rect: TITLE_RECTS[1],
                font,
                justification: 0xC,
                text: self.texts.title[1].clone(),
            });
        }
        if let Some(bmp) = self.files.get(&LINE_PICTURE.to_ascii_lowercase()).and_then(|v| v.first()) {
            if let Some(pic) = Pic::of(bmp) {
                pieces.push(Piece::Picture { rect: TITLE_LINE_RECT, pic, stretch: true });
            }
        }

        // 3. The 7 menu items (`27.pft`), normal when enabled, dithered when disabled (rule 3).
        if let Some(font) = self.fonts.get(&ITEM_FONT.to_ascii_lowercase()) {
            for item in MenuItem::ALL {
                let text = self.texts.items[item.index()].clone();
                let rect = item.rect();
                if self.state.is_enabled(item) {
                    pieces.push(Piece::Text { rect, font, justification: 0x11, text });
                } else {
                    pieces.push(Piece::TextDithered { rect, font, justification: 0x11, text });
                }
            }
        }

        // 4. Mask cursor (`Mskcur.pba`, 40 x 40 at x 16, level with chosen item, rule 5).
        if let Some(frames) = self.files.get(&CURSOR_PICTURE.to_ascii_lowercase()) {
            let f = self.cursor_frame().min(frames.len().saturating_sub(1));
            if let Some(pic) = frames.get(f).and_then(Pic::of) {
                pieces.push(Piece::Picture {
                    rect: self.state.selected.cursor_rect(),
                    pic,
                    stretch: true,
                });
            }
        }

        // 5. Modal popup (`gm_win2.pbm`, `consoleg.pft`, `g_ybtn.pba` / `g_yhibtn.pba`, rules 14-16).
        if let Some(popup) = &self.state.popup {
            if let Some(bmp) = self.files.get(&POPUP_BG_PICTURE.to_ascii_lowercase()).and_then(|v| v.first()) {
                if let Some(mut pic) = Pic::of(bmp) {
                    pic.see_through = false;
                    pieces.push(Piece::Picture { rect: POPUP_BG_RECT, pic, stretch: false });
                }
            }
            if let Some(font) = self.fonts.get(&POPUP_FONT.to_ascii_lowercase()) {
                for (line, rect) in popup.lines.iter().zip(popup.text_rects()) {
                    pieces.push(Piece::Text {
                        rect,
                        font,
                        justification: 0xC,
                        text: line.clone(),
                    });
                }
            }
            let labels = popup.button_labels(&self.texts);
            for (idx, (rect, label)) in popup.button_rects().into_iter().zip(labels).enumerate() {
                let btn_file = if idx == popup.highlight { POPUP_HI_BTN_PICTURE } else { POPUP_BTN_PICTURE };
                let pressed = popup.pressed == Some(idx);
                if let Some(frames) = self.files.get(&btn_file.to_ascii_lowercase()) {
                    let f = usize::from(pressed).min(frames.len().saturating_sub(1));
                    if let Some(mut pic) = frames.get(f).and_then(Pic::of) {
                        pic.see_through = false;
                        pieces.push(Piece::Picture { rect, pic, stretch: true });
                    }
                }
                if let Some(font) = self.fonts.get(&POPUP_FONT.to_ascii_lowercase()) {
                    let shift = if pressed { 1 } else { 0 };
                    let text_rect = [rect[0] + shift, rect[1] + shift, rect[2] + shift, rect[3] + shift];
                    pieces.push(Piece::Text {
                        rect: text_rect,
                        font,
                        justification: 0xC,
                        text: label.to_string(),
                    });
                }
            }
        }

        pieces.reverse();
        gui_draw::draw([0, 0], [640, 480], 1.0, &pieces, &self.palette)
    }

    fn render_options(&self) -> gui_draw::Canvas {
        let mut pieces: Vec<Piece> = Vec::new();
        self.push_submenu_bg(&mut pieces, SUBMENU_BG_PICTURE);

        if let Some(font) = self.fonts.get(&TITLE_FONT.to_ascii_lowercase()) {
            pieces.push(Piece::Text {
                rect: OPT_TITLE_RECT,
                font,
                justification: 0xC,
                text: self.submenu_texts.options_title.clone(),
            });
        }

        let font20 = self.fonts.get(&OPT_FONT.to_ascii_lowercase());
        let font27 = self.fonts.get(&ITEM_FONT.to_ascii_lowercase());
        for row in 0..OPT_ROW_COUNT {
            let enabled = OptionsState::is_row_enabled(row, &self.options);
            let font = if row == 8 { font27 } else { font20 };
            if let Some(font) = font {
                let just = if matches!(row, 0 | 1 | 7 | 8) { 0xC } else { 0xA };
                let rect = OPT_LABEL_RECTS[row];
                let text = self.submenu_texts.opt_rows[row].clone();
                if enabled {
                    pieces.push(Piece::Text { rect, font, justification: just, text });
                } else {
                    pieces.push(Piece::TextDithered { rect, font, justification: just, text });
                }
            }
        }

        let slider_vals = [
            self.options_state.music_slider,
            self.options_state.sfx_slider,
            self.options_state.speech_slider,
        ];
        for (idx, &(_, rect)) in OPT_SLIDER_RECTS.iter().enumerate() {
            self.push_slider(&mut pieces, rect, slider_vals[idx]);
        }

        if let Some(font) = font20 {
            for &(row, rect) in &OPT_VALUE_RECTS {
                let is_yes = if row == 5 {
                    self.options.captions
                } else {
                    self.options.not_starting_help == 0
                };
                let text = if is_yes {
                    self.submenu_texts.yes.clone()
                } else {
                    self.submenu_texts.no.clone()
                };
                if OptionsState::is_row_enabled(row, &self.options) {
                    pieces.push(Piece::Text { rect, font, justification: 0x9, text });
                } else {
                    pieces.push(Piece::TextDithered { rect, font, justification: 0x9, text });
                }
            }
        }

        self.push_submenu_cursors(&mut pieces, self.options_state.cursor_rects());

        pieces.reverse();
        gui_draw::draw([0, 0], [640, 480], 1.0, &pieces, &self.palette)
    }

    fn render_credits(&self) -> gui_draw::Canvas {
        let mut pieces: Vec<Piece> = Vec::new();
        self.push_submenu_bg(&mut pieces, BLACK_PICTURE);

        if let Some(credits) = &self.credits_state {
            if let Some(page) = credits.current() {
                if page.show_photo {
                    if let Some(bmp) = self.files.get(&CREDITS_PHOTO_FILE.to_ascii_lowercase()).and_then(|v| v.first()) {
                        if let Some(mut pic) = Pic::of(bmp) {
                            pic.see_through = false;
                            pieces.push(Piece::Picture {
                                rect: CREDITS_PHOTO_RECT,
                                pic,
                                stretch: true,
                            });
                        }
                    }
                }
                let small_font = self.fonts.get(&CREDITS_SMALL_FONT.to_ascii_lowercase());
                let large_font = self.fonts.get(&CREDITS_LARGE_FONT.to_ascii_lowercase());
                for (rect, line) in page.line_rects() {
                    if line.text.trim().is_empty() {
                        continue;
                    }
                    let font = if line.small { small_font } else { large_font };
                    if let Some(font) = font {
                        pieces.push(Piece::Text {
                            rect,
                            font,
                            justification: 0xC,
                            text: line.text.clone(),
                        });
                    }
                }
            }
        }

        pieces.reverse();
        gui_draw::draw([0, 0], [640, 480], 1.0, &pieces, &self.saveload_palette)
    }

    fn render_graphics(&self) -> gui_draw::Canvas {
        let mut pieces: Vec<Piece> = Vec::new();
        self.push_submenu_bg(&mut pieces, SUBMENU_BG_PICTURE);

        if let Some(font) = self.fonts.get(&TITLE_FONT.to_ascii_lowercase()) {
            pieces.push(Piece::Text {
                rect: GRA_TITLE_RECT,
                font,
                justification: 0xC,
                text: self.submenu_texts.graphics_title.clone(),
            });
        }

        let font20 = self.fonts.get(&OPT_FONT.to_ascii_lowercase());
        let font27 = self.fonts.get(&ITEM_FONT.to_ascii_lowercase());
        if let Some(font) = font20 {
            pieces.push(Piece::Text {
                rect: GRA_MODE_LABEL_RECT,
                font,
                justification: 0xA,
                text: self.submenu_texts.gra_mode_label.clone(),
            });
            pieces.push(Piece::Text {
                rect: GRA_RES_LABEL_RECT,
                font,
                justification: 0xA,
                text: self.submenu_texts.gra_res_label.clone(),
            });
        }

        for row in 0..GRA_ROW_COUNT {
            let font = if row == 11 { font27 } else { font20 };
            let Some(font) = font else { continue };
            let just = if row <= 4 {
                0x9
            } else if row == 11 {
                0xC
            } else {
                0xA
            };
            let raw = &self.submenu_texts.gra_rows[row];
            let text = match row {
                1 => format!("> {raw} <"),
                3 if !self.options.mode_800 => format!("> {raw} <"),
                4 if self.options.mode_800 => format!("> {raw} <"),
                _ => raw.clone(),
            };
            let rect = GRA_LABEL_RECTS[row];
            if GraphicsState::is_row_enabled(row) {
                pieces.push(Piece::Text { rect, font, justification: just, text });
            } else {
                pieces.push(Piece::TextDithered { rect, font, justification: just, text });
            }
        }

        if let Some(font) = font20 {
            for &(row, rect) in &GRA_VALUE_RECTS {
                let on = match row {
                    5 => self.options.dynamic_lighting,
                    _ => GRA_SHADOW_BITS
                        .iter()
                        .find(|&&(r, _)| r == row)
                        .is_some_and(|&(_, bit)| self.options.shadow_mask & bit != 0),
                };
                let text = if on {
                    self.submenu_texts.on.clone()
                } else {
                    self.submenu_texts.off.clone()
                };
                pieces.push(Piece::Text { rect, font, justification: 0x9, text });
            }
        }

        self.push_slider(&mut pieces, GRA_BRIGHTNESS_SLIDER_RECT, self.options.brightness);
        self.push_submenu_cursors(&mut pieces, self.graphics_state.cursor_rects());

        pieces.reverse();
        gui_draw::draw([0, 0], [640, 480], 1.0, &pieces, &self.palette)
    }

    fn render_movekeys(&self) -> gui_draw::Canvas {
        let mut pieces: Vec<Piece> = Vec::new();
        self.push_submenu_bg(&mut pieces, SUBMENU_BG_PICTURE);

        if self.game_mode.is_enhanced() { return self.render_controls(); }
        if let Some(font) = self.fonts.get(&TITLE_FONT.to_ascii_lowercase()) {
            pieces.push(Piece::Text {
                rect: MOVE_TITLE_RECT,
                font,
                justification: 0xC,
                text: self.submenu_texts.movekeys_title.clone(),
            });
        }

        let font20 = self.fonts.get(&OPT_FONT.to_ascii_lowercase());
        let font27 = self.fonts.get(&ITEM_FONT.to_ascii_lowercase());
        if let Some(font) = font20 {
            for row in 0..MOVE_KEY_COUNT {
                pieces.push(Piece::Text {
                    rect: move_label_rect(row),
                    font,
                    justification: 0xA,
                    text: self.submenu_texts.move_rows[row].clone(),
                });
                let val_text = if self.movekeys_state.invalid_key_row == Some(row) {
                    self.submenu_texts.invalid_key.clone()
                } else if self.movekeys_state.capturing == Some(row) {
                    self.submenu_texts.press_desired_key.clone()
                } else if let Some(b) = self.movekeys_state.file.bindings.get(row) {
                    self.submenu_texts.resolve_tag(&b.name_tag).to_string()
                } else {
                    String::new()
                };
                pieces.push(Piece::Text {
                    rect: move_value_rect(row),
                    font,
                    justification: 0x9,
                    text: val_text,
                });
            }
        }
        if let Some(font) = font27 {
            let locked = self.movekeys_state.capturing.is_some();
            let rect = move_label_rect(MOVE_KEY_COUNT);
            let text = self.submenu_texts.back_to_options.clone();
            if locked {
                pieces.push(Piece::TextDithered { rect, font, justification: 0xC, text });
            } else {
                pieces.push(Piece::Text { rect, font, justification: 0xC, text });
            }
        }

        self.push_submenu_cursors(&mut pieces, self.movekeys_state.cursor_rects());

        pieces.reverse();
        gui_draw::draw([0, 0], [640, 480], 1.0, &pieces, &self.palette)
    }

    fn render_saveload(&self, target_px: [u32; 2]) -> gui_draw::Canvas {
        let mut bg_pieces: Vec<Piece> = Vec::new();
        self.push_submenu_bg(&mut bg_pieces, SL_BG_PICTURE);
        let bg_canvas = gui_draw::draw([0, 0], [640, 480], 1.0, &bg_pieces, &self.saveload_palette);

        let Some(st) = self.saveload_state.as_ref() else {
            return bg_canvas;
        };

        let mut pieces: Vec<Piece> = Vec::new();

        if let Some(font) = self.fonts.get(&SL_TITLE_FONT.to_ascii_lowercase()) {
            let title = if st.is_save {
                &self.submenu_texts.save_title
            } else {
                &self.submenu_texts.load_title
            };
            pieces.push(Piece::Text {
                rect: SL_TITLE_RECT,
                font,
                justification: 0xC,
                text: title.clone(),
            });
        }

        let font20 = self.fonts.get(&SL_LIST_FONT.to_ascii_lowercase());
        if let Some(font) = font20 {
            let name_rect = if st.is_save { SAVE_NAME_RECT } else { LOAD_NAME_RECT };
            let name_text = if st.is_save {
                let caret = if st.caret_visible { "|" } else { "" };
                format!("{}{}", st.typed_name, caret)
            } else {
                st.selected_entry().map_or_else(String::new, |e| e.name.clone())
            };
            pieces.push(Piece::Text {
                rect: name_rect,
                font,
                justification: 0x9,
                text: name_text,
            });
        }

        if let Some(font) = font20 {
            for row in 0..SL_LIST_ROWS {
                if let Some(entry) = st.entries.get(st.top_index + row) {
                    pieces.push(Piece::Text {
                        rect: sl_list_row_rect(row),
                        font,
                        justification: 0x9,
                        text: entry.name.clone(),
                    });
                }
            }
        }

        for (file, rect) in [
            (SL_UP_PICTURE, SL_SCROLL_UP_RECT),
            (SL_DOWN_PICTURE, SL_SCROLL_DOWN_RECT),
            (SL_TAB_PICTURE, st.thumb_rect()),
        ] {
            if let Some(pic) = self
                .files
                .get(&file.to_ascii_lowercase())
                .and_then(|v| v.first())
                .and_then(Pic::of)
            {
                pieces.push(Piece::Picture { rect, pic, stretch: true });
            }
        }

        let action_label = if st.is_save {
            &self.submenu_texts.save_btn
        } else {
            &self.submenu_texts.load_btn
        };
        let btn_labels = [
            action_label.as_str(),
            self.submenu_texts.delete_btn.as_str(),
            self.submenu_texts.cancel_btn.as_str(),
        ];
        for (idx, (&rect, label)) in SL_BUTTON_RECTS.iter().zip(btn_labels).enumerate() {
            let pic_name = if idx == st.active_button { SL_HIBTN_PICTURE } else { SL_BTN_PICTURE };
            let pressed = st.button_pressed.is_some_and(|p| p.index == idx);
            if let Some(frames) = self.files.get(&pic_name.to_ascii_lowercase()) {
                let f = usize::from(pressed).min(frames.len().saturating_sub(1));
                if let Some(mut pic) = frames.get(f).and_then(Pic::of) {
                    pic.see_through = false;
                    pieces.push(Piece::Picture { rect, pic, stretch: true });
                }
            }
            if let Some(font) = font20 {
                let shift = if pressed { 1 } else { 0 };
                let text_rect = [rect[0] + shift, rect[1] + shift, rect[2] + shift, rect[3] + shift];
                pieces.push(Piece::Text {
                    rect: text_rect,
                    font,
                    justification: 0xC,
                    text: label.to_string(),
                });
            }
        }

        if self.sl_preview_rgba.is_none() {
            if let Some(mut pic) = self
                .files
                .get(&SL_NOTMB_PICTURE.to_ascii_lowercase())
                .and_then(|v| v.first())
                .and_then(Pic::of)
            {
                pic.see_through = false;
                pieces.push(Piece::Picture {
                    rect: SL_THUMB_RECT,
                    pic,
                    stretch: true,
                });
            }
        }

        if st.is_save {
            if let Some(frac) = st.save_progress {
                if let Some(pic) = self
                    .files
                    .get(&SL_SAVE_BAR.to_ascii_lowercase())
                    .and_then(|v| v.first())
                    .and_then(Pic::of)
                {
                    pieces.push(Piece::Picture {
                        rect: SL_SAVE_BAR_RECT,
                        pic,
                        stretch: true,
                    });
                }
                if let Some(mut pic) = self
                    .files
                    .get(&SL_SAVE_RED.to_ascii_lowercase())
                    .and_then(|v| v.first())
                    .and_then(Pic::of)
                {
                    pic.see_through = false;
                    let fill_w = ((SL_SAVE_RED_RECT[2] - SL_SAVE_RED_RECT[0]) as f32 * frac.clamp(0.0, 1.0)) as i32;
                    pieces.push(Piece::Picture {
                        rect: [
                            SL_SAVE_RED_RECT[0],
                            SL_SAVE_RED_RECT[1],
                            SL_SAVE_RED_RECT[0] + fill_w.max(1),
                            SL_SAVE_RED_RECT[3],
                        ],
                        pic,
                        stretch: true,
                    });
                }
            }
        }

        if let Some(popup) = &st.popup {
            if let Some(mut pic) = self
                .files
                .get(&SL_POPUP_BG.to_ascii_lowercase())
                .and_then(|v| v.first())
                .and_then(Pic::of)
            {
                pic.see_through = false;
                pieces.push(Piece::Picture {
                    rect: SaveLoadPopup::bg_rect(st.is_save),
                    pic,
                    stretch: false,
                });
            }
            if let Some(font) = self.fonts.get(&SL_POPUP_FONT.to_ascii_lowercase()) {
                for (line, rect) in popup.lines().iter().zip(popup.text_rects(st.is_save)) {
                    pieces.push(Piece::Text {
                        rect,
                        font,
                        justification: 0xC,
                        text: line.clone(),
                    });
                }
            }
            let labels: Vec<&str> = if popup.is_two_button() {
                vec![self.submenu_texts.yes.as_str(), self.submenu_texts.cancel_btn.as_str()]
            } else {
                vec![self.submenu_texts.ok_btn.as_str()]
            };
            let hl = popup.highlight();
            for (idx, (rect, label)) in popup.button_rects(st.is_save).into_iter().zip(labels).enumerate() {
                let pic_name = if idx == hl { SL_POPUP_HIBTN } else { SL_POPUP_BTN };
                let pressed = st.popup_pressed.is_some_and(|p| p.index == idx);
                if let Some(frames) = self.files.get(&pic_name.to_ascii_lowercase()) {
                    let f = usize::from(pressed).min(frames.len().saturating_sub(1));
                    if let Some(mut pic) = frames.get(f).and_then(Pic::of) {
                        pic.see_through = false;
                        pieces.push(Piece::Picture { rect, pic, stretch: true });
                    }
                }
                if let Some(font) = self.fonts.get(&SL_POPUP_FONT.to_ascii_lowercase()) {
                    let shift = if pressed { 1 } else { 0 };
                    let text_rect = [rect[0] + shift, rect[1] + shift, rect[2] + shift, rect[3] + shift];
                    pieces.push(Piece::Text {
                        rect: text_rect,
                        font,
                        justification: 0xC,
                        text: label.to_string(),
                    });
                }
            }
        }

        pieces.reverse();
        let mut fg_canvas = gui_draw::draw([0, 0], [640, 480], 1.0, &pieces, &self.saveload_palette);
        if let Some(ref rgba) = self.sl_preview_rgba {
            let tw = THUMBNAIL_WIDTH as usize;
            let th = THUMBNAIL_HEIGHT as usize;
            if rgba.len() >= tw * th * 4 {
                let x0 = SL_THUMB_RECT[0] as usize;
                let y0 = SL_THUMB_RECT[1] as usize;
                let cw = fg_canvas.width as usize;
                for row in 0..th {
                    let src = row * tw * 4;
                    let dst = ((y0 + row) * cw + x0) * 4;
                    fg_canvas.rgba[dst..dst + tw * 4].copy_from_slice(&rgba[src..src + tw * 4]);
                }
            }
        }

        // Composite at native target pixels so the 1x1 checkerboard highlight has
        // zero doubled rows/columns when scaled to non-640x480 window sizes.
        let [tw, th] = [target_px[0].max(640), target_px[1].max(480)];
        let (twu, thu) = (tw as usize, th as usize);
        let mut out = gui_draw::Canvas::new(tw, th);
        for y in 0..thu {
            let sy = ((y * 480) / thu).min(479);
            for x in 0..twu {
                let sx = ((x * 640) / twu).min(639);
                let src = (sy * 640 + sx) * 4;
                let dst = (y * twu + x) * 4;
                out.rgba[dst..dst + 4].copy_from_slice(&bg_canvas.rgba[src..src + 4]);
            }
        }
        if st.selected_entry().is_some() {
            let [l, t, r, b] = sl_hilite_rect(st.selected_row);
            let pl = ((l as f32 * tw as f32) / 640.0).round() as usize;
            let pr = ((r as f32 * tw as f32) / 640.0).round() as usize;
            let pt = ((t as f32 * th as f32) / 480.0).round() as usize;
            let pb = ((b as f32 * th as f32) / 480.0).round() as usize;
            let hi = self.saveload_hilite_rgb();
            for y in pt..pb.min(thu) {
                for x in pl..pr.min(twu) {
                    if (x + y) % 2 == 0 {
                        let dst = (y * twu + x) * 4;
                        out.rgba[dst..dst + 4].copy_from_slice(&[hi[0], hi[1], hi[2], 255]);
                    }
                }
            }
        }
        for y in 0..thu {
            let sy = ((y * 480) / thu).min(479);
            for x in 0..twu {
                let sx = ((x * 640) / twu).min(639);
                let src = (sy * 640 + sx) * 4;
                if fg_canvas.rgba[src + 3] > 0 {
                    let dst = (y * twu + x) * 4;
                    out.rgba[dst..dst + 4].copy_from_slice(&fg_canvas.rgba[src..src + 4]);
                }
            }
        }
        out
    }
}

/// Spawns the persistent Main Menu UI nodes at startup.
pub fn setup_menu(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    let image = images.add(Image::new_fill(
        Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
        TextureDimension::D2,
        &[0, 0, 0, 255],
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    ));
    let root = commands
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
            Visibility::Hidden,
            ZIndex(100),
            Persistent,
            MenuRoot,
        ))
        .id();
    commands.spawn((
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
        MenuCanvasNode,
        ChildOf(root),
    ));
}

/// Manages the fallback 2D camera when the Main Menu or a movie is open and no
/// 3D world camera or loading screen camera exists yet.
pub fn menu_camera_step(
    mut commands: Commands,
    menu: Option<Res<MenuView>>,
    movie: Option<Res<crate::movie_view::MoviePlayer>>,
    cam3d: Query<Entity, With<Camera3d>>,
    loading_cam: Query<Entity, (With<Camera2d>, With<LoadingScreen>)>,
    menu_cam: Query<Entity, With<MenuCamera>>,
) {
    let want_cam = (menu.is_some_and(|m| m.state.open) || movie.is_some_and(|m| m.is_playing()))
        && cam3d.is_empty()
        && loading_cam.is_empty();
    if want_cam && menu_cam.is_empty() {
        commands.spawn((Camera2d, bevy::ui_render::UiAntiAlias::Off, Persistent, MenuCamera));
    } else if !want_cam {
        for e in &menu_cam {
            commands.entity(e).despawn();
        }
    }
}

/// Updates the Main Menu pointer (`Cursgui.pba`) while the menu is open.
pub fn menu_pointer_draw(
    menu: Option<ResMut<MenuView>>,
    window: Query<(Entity, &Window), With<bevy::window::PrimaryWindow>>,
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    frame: Res<ScreenFrame>,
    mut shown: Local<Option<(u32, bool)>>,
) {
    use bevy::window::{CursorIcon, CustomCursor, CustomCursorImage};
    let Some(mut menu) = menu else { return };
    if !menu.state.open {
        *shown = None;
        return;
    }
    let Ok((entity, _)) = window.single() else { return };
    let screen_h = if menu.options.mode_800 { 600.0 } else { 480.0 };
    let step = ((frame.0[3] / screen_h).round() as u32).max(1);
    let use_saveload_pal = matches!(
        menu.screen,
        MenuScreen::LoadGame | MenuScreen::SaveGame | MenuScreen::Credits
    );
    let key = (step, use_saveload_pal);
    if *shown == Some(key) {
        return;
    }
    let ptr_name = if use_saveload_pal { SL_POINTER_FILE } else { POINTER_FILE };
    let Some(frames) = menu
        .files
        .get(&ptr_name.to_ascii_lowercase())
        .or_else(|| menu.files.get(&POINTER_FILE.to_ascii_lowercase()))
    else {
        *shown = Some(key);
        return;
    };
    let Some(pic) = frames.first().and_then(Pic::of) else {
        *shown = Some(key);
        return;
    };
    let pal = if use_saveload_pal {
        &menu.saveload_palette
    } else {
        &menu.palette
    };
    let (pic_w, pic_h) = (pic.width, pic.height);
    let (pw, ph) = (pic_w * step, pic_h * step);
    let mut rgba = vec![0u8; (pw * ph * 4) as usize];
    for y in 0..ph {
        for x in 0..pw {
            let index = pic.pixels[((y / step) * pic_w + x / step) as usize];
            if pic.see_through && index == 0 {
                continue;
            }
            let [r, g, b] = pal[index as usize];
            let at = ((y * pw + x) * 4) as usize;
            rgba[at..at + 4].copy_from_slice(&[r, g, b, 255]);
        }
    }
    let image = Image::new(
        Extent3d { width: pw, height: ph, depth_or_array_layers: 1 },
        TextureDimension::D2,
        rgba,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    let handle = images.add(image);
    commands
        .entity(entity)
        .insert(CursorIcon::Custom(CustomCursor::Image(CustomCursorImage { handle, hotspot: (0, 0), ..default() })));
    menu.note(format!(
        "pointer: {ptr_name} ({pic_w}x{pic_h} drawn x{step}, frame_h={:.0}, screen_h={screen_h:.0})",
        frame.0[3]
    ));
    *shown = Some(key);
}

/// Writes a save archive `save<tag>.vol` into `user_save_dir()` using the live
/// game state (shared by `SubmenuAction::PerformSave` and the `save` console command).
#[allow(clippy::too_many_arguments)]
fn perform_save_to_tag(
    tag: &str,
    name: &str,
    menu: &MenuView,
    sound: Option<&SoundSim>,
    sim: Option<&mut crate::door_view::DoorSim>,
    connor: Option<&crate::connor_view::ConnorSim>,
    change: &WorldChange,
    game_cam: Option<&crate::game_camera::GameCam>,
) -> Result<(PathBuf, String), String> {
    let save_dir = user_save_dir();
    let world_base = change
        .current
        .trim()
        .trim_end_matches(".kq")
        .trim_end_matches(".KQ")
        .to_string();
    let world_kq = if world_base.is_empty() {
        "Daventry.kq".to_string()
    } else {
        format!("{world_base}.kq")
    };
    let thumb_bytes = menu.current_thumbnail_bin();
    let difficulty_factor = sim.as_ref().map_or(1.0, |s| s.active.world.combat_level);
    let next_no_name = sim.as_ref().map_or(1, |s| s.active.world.items.no_name_counter());

    let cur_world_vars: Vec<(String, String)> = sim
        .as_ref()
        .map(|s| {
            s.active
                .scripts
                .vars
                .iter()
                .filter(|(k, _)| belongs_to_world(k, &world_base))
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect()
        })
        .unwrap_or_default();

    let mut journey = sim
        .as_ref()
        .map(|s| {
            let mut j = Journey::take(&s.active.world, &s.active.scripts.vars, &world_base);
            if let Some(m) = &s.active.world.map {
                if let Some(i) = m.index {
                    j.other_maps.insert(
                        i,
                        (m.file.clone(), m.saved_keys(), format!("saved in {world_base}")),
                    );
                }
            }
            j
        })
        .unwrap_or_else(|| Journey {
            from: world_base.clone(),
            stats: None,
            items: Vec::new(),
            hand: None,
            weapon_ready: None,
            weapon_mode: kq8_core::weapons::WeaponMode::None,
            last_away_ranged: false,
            projectile: None,
            shoot_offset: [0.0; 3],
            potions: Vec::new(),
            pickup_experience: Vec::new(),
            flags: Default::default(),
            in_temple4: false,
            solved_tile3: false,
            saved_this_session: false,
            immunities: 0,
            raw_world_flags: None,
            map_marks: ConnorMapMarks::default(),
            map_view: START_VIEW,
            other_maps: Default::default(),
            combat_level: difficulty_factor,
            next_no_name,
            helps_asked: Default::default(),
            connor_tips: [false; 2],
            kill_tip: false,
            first_kill_remark: false,
            not_starting_help: menu.options.not_starting_help,
            tip_bits: 0,
            god_mode: false,
            ai_off: false,
            allow_shadows: true,
            vars: Vec::new(),
        });
    journey.next_no_name = next_no_name;

    let mut kept_worlds: std::collections::BTreeMap<String, KeptWorldSnapshot> = change
        .kept_worlds()
        .iter()
        .map(|(k, kw)| {
            (
                k.clone(),
                KeptWorldSnapshot {
                    vars: kw.vars.clone(),
                    gone: kw.gone.clone(),
                    came_in: kw.came_in.clone(),
                    states: kw.states.clone(),
                    doors: kw.doors.clone(),
                    chests: kw.chests.clone(),
                    world_items: kw.world_items.clone(),
                    music_stack: kw.music_stack.clone(),
                    current_time: kw.current_time,
                    pending_events: kw.pending_events.clone(),
                    present_objects: kw.present_objects.clone(),
                    rusted_rivers: kw.rusted_rivers.clone(),
                    alt_lightmaps: kw.alt_lightmaps.clone(),
                    corpses: kw.corpses.clone(),
                    lava_tiles: kw.lava_tiles.clone(),
                    dragon_heads: kw.dragon_heads.clone(),
                    dragon_cauterize_spoken: kw.dragon_cauterize_spoken,
                    dragon_regrow_spoken: kw.dragon_regrow_spoken,
                    trap_visitors: kw.trap_visitors.clone(),
                    trap_masks: kw.trap_masks.clone(),
                    collision_overrides: kw.collision_overrides.clone(),
                    custom_homes: kw.custom_homes.clone(),
                    plain_hidden: kw.plain_hidden.clone(),
                    pushed_places: kw.pushed_places.clone(),
                    accepts_overrides: kw.accepts_overrides.clone(),
                    saved_health: kw.saved_health.clone(),
                    bmp_swaps: kw.bmp_swaps.clone(),
                    dither_overrides: kw.dither_overrides.clone(),
                    translucency_overrides: kw.translucency_overrides.clone(),
                    gravity_overrides: kw.gravity_overrides.clone(),
                    no_turn_overrides: kw.no_turn_overrides.clone(),
                    alarm_spoken: kw.alarm_spoken.clone(),
                    must_flee: kw.must_flee.clone(),
                    swamp_tiles: kw.swamp_tiles.clone(),
                    saved_haze: kw.saved_haze,
                    end_loop_listeners: kw.end_loop_listeners.clone(),
                    notify_listeners: kw.notify_listeners.clone(),
                    make_active_overrides: kw.make_active_overrides.clone(),
                    groups_near_overrides: kw.groups_near_overrides.clone(),
                    groups_far_overrides: kw.groups_far_overrides.clone(),
                },
            )
        })
        .collect();
    let music_stack = sound.and_then(|s| s.music_stack());
    if let Some(s) = sim.as_deref() {
        if !world_base.is_empty() {
            kept_worlds.insert(
                world_base.to_ascii_lowercase(),
                KeptWorldSnapshot {
                    vars: cur_world_vars,
                    gone: s.active.world.gone_names().into_iter().collect(),
                    came_in: s.active.world.came_in_files(),
                    states: s.active.world.kept_states(),
                    doors: s.active.world.kept_doors(),
                    chests: s.active.world.kept_chests(),
                    world_items: Some(s.active.world.world_items()),
                    music_stack,
                    current_time: Some(s.active.world.now()),
                    pending_events: s.active.world.pending_event_strings(),
                    present_objects: None,
                    rusted_rivers: s.active.world.rusted_rivers(),
                    alt_lightmaps: s.active.world.alt_lightmaps.clone(),
                    corpses: s.active.world.corpses.clone(),
                    lava_tiles: s.active.world.kept_lava_tiles(),
                    dragon_heads: s.active.world.kept_dragon_heads(),
                    dragon_cauterize_spoken: s.active.world.dragon_cauterize_spoken,
                    dragon_regrow_spoken: s.active.world.dragon_regrow_spoken,
                    trap_visitors: s.active.world.kept_trap_visitors(),
                    trap_masks: s.active.world.kept_trap_masks(),
                    collision_overrides: s.active.world.collision_overrides.clone(),
                    custom_homes: s.active.world.custom_homes.clone(),
                    plain_hidden: s.active.world.plain_hidden.clone(),
                    pushed_places: s.active.world.pushed_places.clone(),
                    accepts_overrides: s.active.world.accepts_overrides.clone(),
                    saved_health: s.active.world.kept_health(),
                    bmp_swaps: s.active.world.bmp_swaps.clone(),
                    dither_overrides: s.active.world.dither_overrides.clone(),
                    translucency_overrides: s.active.world.kept_translucency(),
                    gravity_overrides: s.active.world.gravity_overrides.clone(),
                    no_turn_overrides: s.active.world.no_turn_overrides.clone(),
                    alarm_spoken: s.active.world.alarm_spoken.clone(),
                    must_flee: s.active.world.kept_must_flee(),
                    swamp_tiles: s.active.world.kept_swamp_tiles(),
                    saved_haze: s.active.world.kept_haze(),
                    end_loop_listeners: s.active.world.end_loop_listeners.clone(),
                    notify_listeners: s.active.world.notify.clone(),
                    make_active_overrides: s.active.world.make_active_overrides.clone(),
                    groups_near_overrides: s.active.world.groups_near_overrides.clone(),
                    groups_far_overrides: s.active.world.groups_far_overrides.clone(),
                },
            );
        }
    }
    let connor_at = connor.map(|c| [c.mover.position[0], c.mover.position[1], c.walker.heading]);
    let connor_pos = connor.map(|c| (c.mover.position, c.walker.heading));
    let connor_anim = connor.map(|c| c.snapshot_anim());
    let camera = game_cam.map(|c| {
        let can_change_fp = sim.as_deref().is_none_or(|s| !s.active.world.is_first_person_locked());
        c.snapshot(can_change_fp)
    });
    let rope = sim.as_deref().map(|s| s.active.world.rope.clone());
    let rope_climb = connor.and_then(|c| c.rope.clone());
    let active_talk = sim
        .as_deref()
        .map_or_else(Vec::new, |s| s.active.world.talk.snapshot_active());
    let snap = SavedWorldSnapshot {
        world: if world_base.is_empty() {
            "Daventry".to_string()
        } else {
            world_base.clone()
        },
        connor_at,
        connor_pos,
        connor_anim,
        camera,
        rope,
        rope_climb,
        active_talk,
        tile3: connor.and_then(|c| c.snapshot_tile3()),
        journey,
        kept_worlds,
    };
    let itl = menu
        .game
        .find("GAME/Kq/Invinfo.itl")
        .and_then(|p| std::fs::read(p).ok())
        .map(|b| kq8_data::items::ItemTypes::parse(&b).0);
    let archive = kq8_core::save_export::export_save_vol(&snap, name, &thumb_bytes, itl.as_ref());
    let dest = save_dir.join(format!("save{tag}.vol"));
    std::fs::create_dir_all(&save_dir)
        .and_then(|()| std::fs::write(&dest, archive))
        .map_err(|e| format!("failed to write {}: {e}", dest.display()))?;
    if let Some(s) = sim {
        s.active.world.saved_this_session = true;
    }
    let summary = format!(
        "saved slot {tag} \"{name}\" to {} ({world_kq}, connor_at={connor_at:?})",
        dest.display()
    );
    Ok((dest, summary))
}

/// Parses a `save<tag>.vol` archive and queues `WorldChange::restore_save`
/// (shared by `SubmenuAction::PerformLoad` and the `load` console command).
fn perform_load_from_path(
    tag: &str,
    path: &std::path::Path,
    name: &str,
    menu: &mut MenuView,
    sound: Option<&mut SoundSim>,
    change: &mut WorldChange,
) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    let pvol = Pvol::parse(bytes).map_err(|e| format!("corrupt PVOL {}: {e}", path.display()))?;
    let chunk_bytes = |k: &str| -> Option<Vec<u8>> {
        let e = pvol.find(k)?;
        pvol.data(e).ok().map(|s| s.to_vec())
    };
    let chunk_str = |k: &str| -> String {
        chunk_bytes(k)
            .map(|d| {
                let end = d.iter().position(|&b| b == 0).unwrap_or(d.len());
                String::from_utf8_lossy(&d[..end]).trim().to_string()
            })
            .unwrap_or_default()
    };

    let version = chunk_str("savedGameVersion");
    if !version.is_empty() && version != "1.000000" {
        return Err(format!("save{tag}.vol version mismatch '{version}' != '1.000000'"));
    }

    let meta_bytes = chunk_bytes("kq8r_meta.txt");
    let legacy_state = chunk_bytes("kq8r_state.txt");
    let snapshot_res = if let Some(state_bytes) = legacy_state.as_deref() {
        SavedWorldSnapshot::parse_kq8r_state(state_bytes)
    } else {
        let itl = menu
            .game
            .find("GAME/Kq/Invinfo.itl")
            .and_then(|p| std::fs::read(p).ok())
            .map(|b| kq8_data::items::ItemTypes::parse(&b).0);
        let raw = std::fs::read(path).map_err(|e| e.to_string());
        raw.and_then(|b| kq8_core::save_import::import_original_save(&b, itl.as_ref()))
            .and_then(|mut s| {
                if let Some(meta) = meta_bytes.as_deref() {
                    kq8_core::save_export::apply_kq8r_meta(&mut s, meta)?;
                }
                Ok(s)
            })
    };
    let is_original = legacy_state.is_none() && meta_bytes.is_none();
    let snap = snapshot_res.map_err(|e| format!("failed to load {}: {e}", path.display()))?;
    let kept: std::collections::BTreeMap<String, KeptWorld> = snap
        .kept_worlds
        .into_iter()
        .map(|(k, kw)| {
            (
                k,
                KeptWorld {
                    vars: kw.vars,
                    gone: kw.gone,
                    came_in: kw.came_in,
                    states: kw.states,
                    doors: kw.doors,
                    chests: kw.chests,
                    world_items: kw.world_items,
                    music_stack: kw.music_stack,
                    current_time: kw.current_time,
                    pending_events: kw.pending_events,
                    present_objects: kw.present_objects,
                    rusted_rivers: kw.rusted_rivers,
                    alt_lightmaps: kw.alt_lightmaps,
                    corpses: kw.corpses,
                    lava_tiles: kw.lava_tiles,
                    dragon_heads: kw.dragon_heads,
                    dragon_cauterize_spoken: kw.dragon_cauterize_spoken,
                    dragon_regrow_spoken: kw.dragon_regrow_spoken,
                    trap_visitors: kw.trap_visitors,
                    trap_masks: kw.trap_masks,
                    collision_overrides: kw.collision_overrides,
                    custom_homes: kw.custom_homes,
                    plain_hidden: kw.plain_hidden,
                    pushed_places: kw.pushed_places,
                    accepts_overrides: kw.accepts_overrides,
                    saved_health: kw.saved_health,
                    bmp_swaps: kw.bmp_swaps,
                    dither_overrides: kw.dither_overrides,
                    translucency_overrides: kw.translucency_overrides,
                    gravity_overrides: kw.gravity_overrides,
                    no_turn_overrides: kw.no_turn_overrides,
                    alarm_spoken: kw.alarm_spoken,
                    must_flee: kw.must_flee,
                    swamp_tiles: kw.swamp_tiles,
                    saved_haze: kw.saved_haze,
                    end_loop_listeners: kw.end_loop_listeners,
                    notify_listeners: kw.notify_listeners,
                    make_active_overrides: kw.make_active_overrides,
                    groups_near_overrides: kw.groups_near_overrides,
                    groups_far_overrides: kw.groups_far_overrides,
                },
            )
        })
        .collect();
    let world = snap.world.clone();
    let connor_at = snap.connor_at;
    let connor_pos = snap.connor_pos;
    let items_n = snap.journey.items.len();
    let maps_n = snap.journey.other_maps.len();
    let kept_n = kept.len();
    let kind_label = if is_original { "original" } else { "KQ8R" };
    change.restore_save(
        world.clone(),
        connor_at,
        RestoreSave {
            journey: Some(Box::new(snap.journey)),
            kept,
            combat_level: None,
            connor_pos,
            connor_anim: snap.connor_anim,
            camera: snap.camera,
            rope: snap.rope,
            rope_climb: snap.rope_climb,
            active_talk: snap.active_talk,
            tile3: snap.tile3,
        },
        format!("Load Game {kind_label} slot {tag} '{name}'"),
    );
    if let Some(snd) = sound {
        snd.fade_menu_theme();
        snd.set_game_paused(false);
    }
    menu.state.open = false;
    menu.state.has_started_or_loaded = true;
    menu.state.connor_died = false;
    menu.saveload_state = None;
    menu.sl_preview_rgba = None;
    menu.screen = MenuScreen::MainMenu;
    menu.last_drawn_key = None;
    Ok(format!(
        "loading {kind_label} slot {tag} \"{name}\" -> {world} (connor_pos={connor_pos:?}, {items_n} items, {maps_n} maps, {kept_n} kept world(s); submenus.md rule 11, savefile.md)"
    ))
}

/// Every frame: handles Main Menu input, death timer, opening via Escape,
/// and redraws the menu canvas when needed.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn menu_step(
    menu: Option<ResMut<MenuView>>,
    mut sound: Option<ResMut<SoundSim>>,
    mut sim: Option<ResMut<crate::door_view::DoorSim>>,
    mut connor: Option<ResMut<crate::connor_view::ConnorSim>>,
    mut change: ResMut<WorldChange>,
    (time, mut keys, mut buttons, window, frame, mut key_at, mut char_events, mut movie, scroll, mut fps_limiter): (
        Res<Time<Real>>,
        ResMut<ButtonInput<KeyCode>>,
        ResMut<ButtonInput<MouseButton>>,
        Query<&mut Window, With<bevy::window::PrimaryWindow>>,
        Res<ScreenFrame>,
        Option<ResMut<KeyAt>>,
        MessageReader<KeyboardInput>,
        Option<ResMut<crate::movie_view::MoviePlayer>>,
        Res<bevy::input::mouse::AccumulatedMouseScroll>,
        Option<ResMut<crate::menu_enhanced::FpsLimiter>>,
    ),
    mut root_vis: Query<&mut Visibility, With<MenuRoot>>,
    canvas_node: Query<&ImageNode, With<MenuCanvasNode>>,
    mut images: ResMut<Assets<Image>>,
    mut commands: Commands,
    shared: Res<Shared>,
    (mut gui, mut caption_style, mut ground_light, mut ground_materials, mut light_label, mut shadow_world, mut game_cam, mut console_saves, mut object_light, mut shader_buffers, mut world_ui_vis): (
        Option<ResMut<crate::gui_view::Gui>>,
        Option<ResMut<crate::talk_view::CaptionStyle>>,
        Option<ResMut<crate::light_view::GroundLight>>,
        ResMut<Assets<crate::ground_haze::GroundMaterial>>,
        Query<&mut Text, With<crate::light_view::LightLabel>>,
        Option<ResMut<crate::shadow_view::ShadowWorld>>,
        Option<ResMut<crate::game_camera::GameCam>>,
        Option<ResMut<ConsoleSaveRequests>>,
        Option<ResMut<crate::object_light::ObjectLight>>,
        ResMut<Assets<bevy::render::storage::ShaderBuffer>>,
        Query<(Entity, &mut Visibility), (With<Node>, With<WorldEntity>, Without<MenuRoot>, Without<MenuCanvasNode>)>,
    ),
) {
    let Some(mut menu) = menu else { return };
    let dt = time.delta_secs_f64();
    menu.now_ms += dt * 1000.0;
    menu.total_frames += 1;

    let mut typed_chars: Vec<char> = Vec::new();
    for ev in char_events.read() {
        if ev.state.is_pressed() {
            if let Some(txt) = &ev.text {
                typed_chars.extend(txt.chars());
            }
        }
    }

    // Process `save` / `load` console commands whether the menu is open or closed.
    if let Some(reqs) = console_saves.as_mut() {
        let pending = std::mem::take(&mut reqs.0);
        for req in pending {
            match req {
                ConsoleSaveRequest::Save { tag, name } => {
                    match perform_save_to_tag(
                        &tag,
                        &name,
                        &menu,
                        sound.as_deref(),
                        sim.as_deref_mut(),
                        connor.as_deref(),
                        &change,
                        game_cam.as_deref(),
                    ) {
                        Ok((_, msg)) => {
                            if tag.parse::<u32>().is_ok() {
                                menu.state.has_saves = true;
                            }
                            println!("console save: {msg}");
                            menu.summary(&shared, format!("console {msg}"));
                        }
                        Err(e) => {
                            println!("console save: {e}");
                            menu.summary(&shared, format!("console save: {e}"));
                        }
                    }
                }
                ConsoleSaveRequest::Load { tag } => {
                    let user_path = user_save_dir().join(format!("save{tag}.vol"));
                    let path = if user_path.exists() {
                        user_path
                    } else {
                        MenuView::game_save_dir(&menu.game).join(format!("save{tag}.vol"))
                    };
                    let title = format!("Console load {tag}");
                    match perform_load_from_path(
                        &tag,
                        &path,
                        &title,
                        &mut menu,
                        sound.as_deref_mut(),
                        &mut change,
                    ) {
                        Ok(msg) => {
                            println!("console load: {msg}");
                            menu.summary(&shared, format!("console {msg}"));
                        }
                        Err(e) => {
                            println!("console load: {e}");
                            menu.summary(&shared, format!("console load: {e}"));
                        }
                    }
                }
            }
        }
    }

    // 1. Check Connor's death -> 2.0 s handsOff timer -> Main Menu (`main-menu.md` rule 25).
    let connor_dead = connor.as_ref().is_some_and(|c| c.walker.mode == kq8_core::connor::Mode::Dead);
    if !connor_dead {
        menu.death_timer = None;
        menu.death_handled = false;
    } else if !menu.state.open && !menu.death_handled {
        if menu.death_timer.is_none() {
            if let Some(s) = sim.as_mut() {
                s.active.world.connor_hands_off = true;
            }
            menu.note("Connor entered Mode::Dead: waiting 2.0 s in handsOff before opening main menu (main-menu.md rule 25)");
            menu.death_timer = Some(main_menu::DEATH_HANDS_OFF_SECONDS);
        }
        let rem = menu.death_timer.as_mut().unwrap();
        *rem -= dt;
        if *rem <= 0.0 {
            menu.death_timer = None;
            menu.death_handled = true;
            let world_name = change.current.clone();
            menu.open_on_death(&world_name, sound.as_deref_mut(), &shared);
        }
    }

    // 2. If the menu is closed, check for Escape or `--key menu:open` during play (`main-menu.md` rule 7).
    let movie_playing = movie.as_ref().is_some_and(|m| m.is_playing());
    if !menu.state.open {
        for mut v in &mut root_vis {
            if *v != Visibility::Hidden {
                *v = Visibility::Hidden;
            }
        }
        let playing_now = change.is_playing();
        if !playing_now || movie_playing {
            return;
        }
        let portal_or_help = sim.as_ref().is_some_and(|s| s.active.world.portal_asking() || s.active.world.help_open());
        let hands_off = connor.as_ref().is_some_and(|c| c.hands_off)
            || sim.as_ref().is_some_and(|s| s.active.world.connor_hands_off);
        let updates = sim.as_ref().map_or(menu.total_frames, |s| s.active.world.updates);

        let mut open_how: Option<String> = None;
        if let Some(ka) = key_at.as_mut() {
            if let Some(pos) = ka.0.iter().position(|(name, n)| {
                let lower = name.to_ascii_lowercase();
                (lower == "menu:open" || lower == "menu:escape" || lower == "escape") && updates >= *n
            }) {
                let (name, _) = ka.0.remove(pos);
                open_how = Some(format!("test --key {name}"));
            }
        }
        if open_how.is_none() && !portal_or_help && keys.just_pressed(KeyCode::Escape) {
            keys.clear_just_pressed(KeyCode::Escape);
            open_how = Some("Escape key".into());
        }
        if let Some(how) = open_how {
            if hands_off {
                menu.note(format!("{how} ignored during handsOff (main-menu.md rule 7)"));
            } else {
                let world_name = change.current.clone();
                menu.request_open_from_gameplay(&world_name, &how, sound.as_deref_mut(), &shared);
            }
        }
        if let Some(pending) = menu.pending_open.as_ref() {
            if !pending.screenshot_spawned {
                let mut hidden = Vec::new();
                for (entity, mut vis) in &mut world_ui_vis {
                    if *vis != Visibility::Hidden {
                        hidden.push((entity, *vis));
                        *vis = Visibility::Hidden;
                    }
                }
                menu.hidden_ui_before_capture = hidden;
                if let Some(pending) = menu.pending_open.as_mut() {
                    pending.screenshot_spawned = true;
                }
                commands
                    .spawn(Screenshot::primary_window())
                    .observe(on_thumbnail_captured);
                return;
            }
        }
        if let Some(pending) = menu.pending_open.as_mut() {
            pending.wait_frames += 1;
            if pending.captured || pending.wait_frames >= 10 {
                let pending = menu.pending_open.take().unwrap();
                if !pending.captured {
                    menu.note(format!(
                        "thumbnail capture timed out after {} frame(s); opening menu without thumbnail",
                        pending.wait_frames
                    ));
                }
                for (entity, prev) in std::mem::take(&mut menu.hidden_ui_before_capture) {
                    if let Ok((_, mut vis)) = world_ui_vis.get_mut(entity) {
                        *vis = prev;
                    }
                }
                menu.finish_open_from_gameplay(&pending.world, &pending.how, sound.as_deref_mut(), &shared);
            } else {
                return;
            }
        }
        if !menu.state.open {
            return;
        }
    }

    // 3. The menu is open: show `MenuRoot`, tick the 0.2 s input block, and process input.
    for mut v in &mut root_vis {
        if *v != Visibility::Inherited {
            *v = Visibility::Inherited;
        }
    }
    menu.state.tick(dt.max(1.0 / 60.0));

    let [fl, ft, fw, fh] = frame.0;
    let to_layout = |p: Vec2| -> [f32; 2] {
        [
            (p.x - fl) * (640.0 / fw.max(1.0)),
            (p.y - ft) * (480.0 / fh.max(1.0)),
        ]
    };
    let cursor_layout = window.single().ok().and_then(|w| w.cursor_position()).map(to_layout);

    let mut actions = std::mem::take(&mut menu.pending_actions);
    let mut sub_actions: Vec<SubmenuAction> = Vec::new();
    let style_before_input = menu.kq8r_settings.camera_style;
    let mut enh_actions: Vec<EnhancedAction> = Vec::new();
    let was_open = menu.state.open;

    if menu.screen == MenuScreen::Credits {
        let mut finish_credits = false;
        if let Some(credits) = menu.credits_state.as_mut() {
            if credits.tick(dt * 1000.0) {
                finish_credits = true;
            }
        }
        if finish_credits {
            sub_actions.push(SubmenuAction::Note("credits finished final page timer (submenus.md rule 25)".into()));
            sub_actions.push(SubmenuAction::ExitCreditsToMain);
        }
    } else if matches!(menu.screen, MenuScreen::LoadGame | MenuScreen::SaveGame) {
        let bs = keys.pressed(KeyCode::Backspace);
        if let Some(sl) = menu.saveload_state.as_mut() {
            sub_actions.extend(sl.tick(dt * 1000.0, bs));
        }
    }

    if let Some(rem) = menu.theme_restart_timer_ms.as_mut() {
        *rem -= dt * 1000.0;
        if *rem <= 0.0 {
            menu.theme_restart_timer_ms = None;
            if menu.state.open && menu.screen == MenuScreen::MainMenu && !movie_playing {
                if let Some(snd) = sound.as_mut() {
                    snd.start_menu_theme();
                }
                menu.summary(
                    &shared,
                    "theme.aud restarted 200 ms after Replay Intro (submenus.md rule 27)",
                );
            }
        }
    }

    if !menu.state.input_blocked() && !movie_playing {
        // Test keys (`--key menu:...`, processed one per frame once the 0.2 s block expires).
        let mut test_cmd: Option<String> = None;
        if let Some(ka) = key_at.as_mut() {
            let updates = sim.as_ref().map_or(menu.total_frames, |s| s.active.world.updates);
            if let Some(pos) = ka.0.iter().position(|(name, n)| {
                name.to_ascii_lowercase().starts_with("menu:") && (menu.total_frames >= *n || updates >= *n)
            }) {
                test_cmd = Some(ka.0.remove(pos).0);
            }
        }
        if let Some(cmd) = test_cmd {
            let sub = cmd[5..].to_ascii_lowercase();
            menu.note(format!("test --key {cmd}"));
            match menu.screen {
                MenuScreen::MainMenu => {
                    let texts = menu.texts.clone();
                    match sub.as_str() {
                        "up" => actions.extend(menu.state.move_selection(-1)),
                        "down" => actions.extend(menu.state.move_selection(1)),
                        "left" => actions.extend(menu.state.move_popup_highlight(-1)),
                        "right" => actions.extend(menu.state.move_popup_highlight(1)),
                        "escape" | "close" => actions.extend(menu.state.press_escape()),
                        "enter_down" => actions.extend(menu.state.press_enter(&texts)),
                        "enter_up" => actions.extend(menu.state.release_enter(&texts)),
                        "enter" => {
                            if menu.state.popup.is_some() {
                                actions.extend(menu.state.press_enter(&texts));
                                actions.extend(menu.state.release_enter(&texts));
                            } else {
                                actions.extend(menu.state.press_enter(&texts));
                            }
                        }
                        click if click.starts_with("click:") => {
                            let target = &click[6..];
                            let pos = match target {
                                "new" => Some(MenuItem::New.rect()),
                                "load" => Some(MenuItem::Load.rect()),
                                "save" => Some(MenuItem::Save.rect()),
                                "options" => Some(MenuItem::Options.rect()),
                                "intro" | "replay" => Some(MenuItem::ReplayIntro.rect()),
                                "quit" => Some(MenuItem::Quit.rect()),
                                "back" => Some(MenuItem::BackToGame.rect()),
                                "btn0" | "yes" | "easy" => menu.state.popup.as_ref().and_then(|p| p.button_rects().first().copied()),
                                "btn1" | "no" | "normal" => menu.state.popup.as_ref().and_then(|p| p.button_rects().get(1).copied()),
                                "btn2" | "hard" => menu.state.popup.as_ref().and_then(|p| p.button_rects().get(2).copied()),
                                _ => None,
                            };
                            if let Some(r) = pos {
                                let mid = [0.5 * (r[0] + r[2]) as f32, 0.5 * (r[1] + r[3]) as f32];
                                let popup_was_open = menu.state.popup.is_some();
                                actions.extend(menu.state.press_mouse(mid, &texts));
                                if popup_was_open {
                                    actions.extend(menu.state.release_mouse(Some(mid), &texts));
                                }
                            }
                        }
                        click if click.starts_with("click_down:") => {
                            let target = &click[11..];
                            let pos = match target {
                                "btn0" | "yes" | "easy" => menu.state.popup.as_ref().and_then(|p| p.button_rects().first().copied()),
                                "btn1" | "no" | "normal" => menu.state.popup.as_ref().and_then(|p| p.button_rects().get(1).copied()),
                                "btn2" | "hard" => menu.state.popup.as_ref().and_then(|p| p.button_rects().get(2).copied()),
                                _ => None,
                            };
                            if let Some(r) = pos {
                                let mid = [0.5 * (r[0] + r[2]) as f32, 0.5 * (r[1] + r[3]) as f32];
                                actions.extend(menu.state.press_mouse(mid, &texts));
                            }
                        }
                        click if click.starts_with("click_up:") => {
                            let target = &click[9..];
                            let pos = match target {
                                "btn0" | "yes" | "easy" => menu.state.popup.as_ref().and_then(|p| p.button_rects().first().copied()),
                                "btn1" | "no" | "normal" => menu.state.popup.as_ref().and_then(|p| p.button_rects().get(1).copied()),
                                "btn2" | "hard" => menu.state.popup.as_ref().and_then(|p| p.button_rects().get(2).copied()),
                                "off" => Some([0, 0, 10, 10]),
                                _ => None,
                            };
                            let mid = pos.map(|r| [0.5 * (r[0] + r[2]) as f32, 0.5 * (r[1] + r[3]) as f32]);
                            actions.extend(menu.state.release_mouse(mid, &texts));
                        }
                        _ => {}
                    }
                }
                MenuScreen::Options if menu.game_mode.is_enhanced() => {
                    let mv = &mut *menu;
                    match sub.as_str() {
                        "up" | "opt:up" => enh_actions.extend(mv.enh_options_state.move_selection(-1, &mv.options)),
                        "down" | "opt:down" => enh_actions.extend(mv.enh_options_state.move_selection(1, &mv.options)),
                        "left" | "opt:left" => enh_actions.extend(mv.enh_options_state.adjust_left_right(-1, &mut mv.options)),
                        "right" | "opt:right" => enh_actions.extend(mv.enh_options_state.adjust_left_right(1, &mut mv.options)),
                        "enter" | "opt:enter" => enh_actions.extend(mv.enh_options_state.activate(&mut mv.options)),
                        "escape" | "close" | "opt:escape" => enh_actions.extend(mv.enh_options_state.press_escape()),
                        click if click.starts_with("click:") => {
                            let target = &click[6..];
                            let row_idx = match target {
                                "graphics" | "row0" => Some(0),
                                "enhancements" | "row1" => Some(1),
                                "movekeys" | "keys" | "row2" => Some(2),
                                "music" | "row3" => Some(3),
                                "sfx" | "row4" => Some(4),
                                "speech" | "row5" => Some(5),
                                "subtitles" | "row6" => Some(6),
                                "help" | "row7" => Some(7),
                                "credits" | "row8" => Some(8),
                                "back" | "row9" => Some(9),
                                _ => None,
                            };
                            if let Some(row) = row_idx {
                                let r = ENH_OPT_ROW_RECTS[row];
                                let mid = [0.5 * (r[0] + r[2]) as f32, 0.5 * (r[1] + r[3]) as f32];
                                let (acts, _) = mv.enh_options_state.click_at(mid, &mut mv.options);
                                enh_actions.extend(acts);
                            }
                        }
                        _ => {}
                    }
                }
                MenuScreen::Options => {
                    let mv = &mut *menu;
                    match sub.as_str() {
                        "up" | "opt:up" => sub_actions.extend(mv.options_state.move_selection(-1, &mv.options)),
                        "down" | "opt:down" => sub_actions.extend(mv.options_state.move_selection(1, &mv.options)),
                        "left" | "opt:left" => sub_actions.extend(mv.options_state.adjust_left_right(-1, &mut mv.options)),
                        "right" | "opt:right" => sub_actions.extend(mv.options_state.adjust_left_right(1, &mut mv.options)),
                        "enter" | "opt:enter" => sub_actions.extend(mv.options_state.activate(&mut mv.options)),
                        "escape" | "close" | "opt:escape" => sub_actions.extend(mv.options_state.press_escape()),
                        click if click.starts_with("click:") => {
                            let target = &click[6..];
                            let row_idx = match target {
                                "graphics" | "row0" => Some(0),
                                "movekeys" | "keys" | "row1" => Some(1),
                                "music" | "row2" => Some(2),
                                "sfx" | "row3" => Some(3),
                                "speech" | "row4" => Some(4),
                                "subtitles" | "row5" => Some(5),
                                "help" | "row6" => Some(6),
                                "credits" | "row7" => Some(7),
                                "back" | "row8" => Some(8),
                                _ => None,
                            };
                            if let Some(row) = row_idx {
                                let r = OPT_ROW_RECTS[row];
                                let mid = [0.5 * (r[0] + r[2]) as f32, 0.5 * (r[1] + r[3]) as f32];
                                let (acts, _) = mv.options_state.click_at(mid, &mut mv.options);
                                sub_actions.extend(acts);
                            }
                        }
                        _ => {}
                    }
                }
                MenuScreen::Graphics if menu.game_mode.is_enhanced() => {
                    let mv = &mut *menu;
                    match sub.as_str() {
                        "up" | "gra:up" => enh_actions.extend(mv.enh_graphics_state.move_selection(-1, &mv.kq8r_settings)),
                        "down" | "gra:down" => enh_actions.extend(mv.enh_graphics_state.move_selection(1, &mv.kq8r_settings)),
                        "left" | "gra:left" => enh_actions.extend(mv.enh_graphics_state.adjust_left_right(-1, &mut mv.options, &mut mv.kq8r_settings)),
                        "right" | "gra:right" => enh_actions.extend(mv.enh_graphics_state.adjust_left_right(1, &mut mv.options, &mut mv.kq8r_settings)),
                        "enter" | "gra:enter" => enh_actions.extend(mv.enh_graphics_state.activate(&mut mv.options, &mut mv.kq8r_settings)),
                        "escape" | "close" | "gra:escape" => enh_actions.extend(mv.enh_graphics_state.press_escape()),
                        click if click.starts_with("click:") => {
                            let target = &click[6..];
                            let row_idx = match target {
                                "display" | "row0" => Some(0),
                                "ratio" | "row1" => Some(1),
                                "resolution" | "row2" => Some(2),
                                "fps" | "row3" => Some(3),
                                "aa" | "row4" => Some(4),
                                "anisotropic" | "row5" => Some(5),
                                "dynamic" | "row6" => Some(6),
                                "shadows" | "connor_shadow" | "row7" => Some(7),
                                "brightness" | "row8" => Some(8),
                                "ray_tracing" | "rt" | "row9" => Some(9),
                                "fog" | "volumetric_fog" | "row10" => Some(GRA_FOG_ROW),
                                "back" | "row11" => Some(11),
                                _ => None,
                            };
                            if let Some(row) = row_idx {
                                let r = ENH_GRA_ROW_RECTS[row];
                                let mid = [0.5 * (r[0] + r[2]) as f32, 0.5 * (r[1] + r[3]) as f32];
                                let (acts, _) = mv.enh_graphics_state.click_at(mid, &mut mv.options, &mut mv.kq8r_settings);
                                enh_actions.extend(acts);
                            }
                        }
                        _ => {}
                    }
                }
                MenuScreen::Graphics => {
                    let mv = &mut *menu;
                    match sub.as_str() {
                        "up" | "gra:up" => sub_actions.extend(mv.graphics_state.move_selection(-1)),
                        "down" | "gra:down" => sub_actions.extend(mv.graphics_state.move_selection(1)),
                        "left" | "gra:left" => sub_actions.extend(mv.graphics_state.adjust_left_right(-1, &mut mv.options)),
                        "right" | "gra:right" => sub_actions.extend(mv.graphics_state.adjust_left_right(1, &mut mv.options)),
                        "enter" | "gra:enter" => sub_actions.extend(mv.graphics_state.activate(&mut mv.options)),
                        "escape" | "close" | "gra:escape" => sub_actions.extend(mv.graphics_state.press_escape()),
                        _ => {}
                    }
                }
                MenuScreen::Enhancements => {
                    let mv = &mut *menu;
                    match sub.as_str() {
                        "up" | "enh:up" => enh_actions.extend(mv.enhancements_state.move_selection(-1, &mv.kq8r_settings)),
                        "down" | "enh:down" => enh_actions.extend(mv.enhancements_state.move_selection(1, &mv.kq8r_settings)),
                        "left" | "enh:left" => enh_actions.extend(mv.enhancements_state.adjust_left_right(-1, &mut mv.kq8r_settings)),
                        "right" | "enh:right" => enh_actions.extend(mv.enhancements_state.adjust_left_right(1, &mut mv.kq8r_settings)),
                        "enter" | "enh:enter" => enh_actions.extend(mv.enhancements_state.activate(&mut mv.kq8r_settings)),
                        "escape" | "close" | "enh:escape" => enh_actions.extend(mv.enhancements_state.press_escape()),
                        click if click.starts_with("click:") => {
                            let target = &click[6..];
                            let row_idx = match target {
                                "smooth" | "row0" => Some(0),
                                "join" | "row1" => Some(1),
                                "hud" | "corners" | "row2" => Some(2),
                                "cam3p" | "row3" => Some(3),
                                "cam1p" | "row4" => Some(4),
                                "improved_shadows" | "row5" => Some(5),
                                "atmospheric_fog" | "row6" => Some(6),
                                "draw_distance" | "row7" => Some(7),
                                "height_fog" | "row8" => Some(8),
                                "back" | "row9" => Some(ENH_BACK_ROW),
                                _ => None,
                            };
                            if let Some(row) = row_idx {
                                let r = ENH_PAGE_ROW_RECTS[row];
                                let mid = [0.5 * (r[0] + r[2]) as f32, 0.5 * (r[1] + r[3]) as f32];
                                let (acts, _) = mv.enhancements_state.click_at(mid, &mut mv.kq8r_settings);
                                enh_actions.extend(acts);
                            }
                        }
                        _ => {}
                    }
                }
                MenuScreen::RayTracing => {
                    let mv = &mut *menu;
                    match sub.as_str() {
                        "up" | "rt:up" => enh_actions.extend(mv.ray_tracing_state.move_selection(-1, &mv.kq8r_settings)),
                        "down" | "rt:down" => enh_actions.extend(mv.ray_tracing_state.move_selection(1, &mv.kq8r_settings)),
                        "left" | "rt:left" => enh_actions.extend(mv.ray_tracing_state.adjust_left_right(-1, &mut mv.kq8r_settings)),
                        "right" | "rt:right" => enh_actions.extend(mv.ray_tracing_state.adjust_left_right(1, &mut mv.kq8r_settings)),
                        "enter" | "rt:enter" => enh_actions.extend(mv.ray_tracing_state.activate(&mut mv.kq8r_settings)),
                        "escape" | "close" | "rt:escape" => enh_actions.extend(mv.ray_tracing_state.press_escape()),
                        click if click.starts_with("click:") => {
                            let target = &click[6..];
                            let row_idx = if mv.ray_tracing_state.fog_page {
                                match target {
                                    "quality" | "fog_quality" | "row0" => Some(0),
                                    "density" | "fog_density" | "row1" => Some(1),
                                    "ground_mist" | "row2" => Some(2),
                                    "fog_sunlight" | "row3" => Some(3),
                                    "fog_local_lights" | "row4" => Some(4),
                                    "interactive_mist" | "row5" => Some(5),
                                    "back" | "row6" => Some(FOG_BACK_ROW),
                                    _ => None,
                                }
                            } else {
                                match target {
                                    "mode" | "ray_tracing" | "row0" => Some(0),
                                    "bounces" | "row1" => Some(1),
                                    "material" | "row2" => Some(2),
                                    "filter" | "indirect_filter" | "row3" => Some(3),
                                    "lights" | "local_lights" | "row4" => Some(4),
                                    "reach" | "light_reach" | "row5" => Some(5),
                                    "power" | "light_power" | "row6" => Some(6),
                                    "fill" | "shadow_fill" | "row7" => Some(7),
                                    "fill_level" | "row8" => Some(8),
                                    "water" | "water_reflections" | "row9" => Some(9),
                                    "metal" | "metal_highlights" | "row10" => Some(10),
                                    "plate" | "plate_scales" | "row11" => Some(11),
                                    "overlay" | "stats_overlay" | "row12" => Some(12),
                                    "back" | "row13" => Some(RT_BACK_ROW),
                                    _ => None,
                                }
                            };
                            if let Some(row) = row_idx {
                                let r = mv.ray_tracing_state.row_rects()[row];
                                let mid = [0.5 * (r[0] + r[2]) as f32, 0.5 * (r[1] + r[3]) as f32];
                                enh_actions.extend(mv.ray_tracing_state.click_at(mid, &mut mv.kq8r_settings));
                            }
                        }
                        _ => {}
                    }
                }
                MenuScreen::MoveKeys if menu.game_mode.is_enhanced() => {
                    menu.controls_command(sub.strip_prefix("mk:").unwrap_or(&sub), &mut sub_actions, &mut enh_actions);
                }
                MenuScreen::MoveKeys => {
                    let mv = &mut *menu;
                    match sub.as_str() {
                        "up" | "mk:up" => sub_actions.extend(mv.movekeys_state.move_selection(-1)),
                        "down" | "mk:down" => sub_actions.extend(mv.movekeys_state.move_selection(1)),
                        "enter" | "mk:enter" => sub_actions.extend(mv.movekeys_state.activate()),
                        "escape" | "close" | "mk:escape" => sub_actions.extend(mv.movekeys_state.press_escape()),
                        vk if vk.starts_with("vk:") => {
                            if let Ok(code) = vk[3..].parse::<u32>() {
                                sub_actions.extend(mv.movekeys_state.press_vk(code));
                            }
                        }
                        _ => {}
                    }
                }
                MenuScreen::LoadGame | MenuScreen::SaveGame => {
                    let texts = menu.submenu_texts.clone();
                    if let Some(sl) = menu.saveload_state.as_mut() {
                        if let Some(raw_text) = cmd[5..].strip_prefix("sl:type:") {
                            for ch in raw_text.chars() {
                                sl.type_char(ch);
                            }
                        } else {
                            match sub.as_str() {
                                "up" | "sl:up" | "load:up" | "save:up" => sub_actions.extend(sl.move_list(-1)),
                                "down" | "sl:down" | "load:down" | "save:down" => sub_actions.extend(sl.move_list(1)),
                                "left" | "sl:left" => sub_actions.extend(sl.move_button(-1)),
                                "right" | "sl:right" => sub_actions.extend(sl.move_button(1)),
                                "enter_down" | "sl:enter_down" => sub_actions.extend(sl.press_enter()),
                                "enter_up" | "sl:enter_up" => sub_actions.extend(sl.release_enter(&texts)),
                                "enter" | "sl:enter" => {
                                    sub_actions.extend(sl.press_enter());
                                    sub_actions.extend(sl.release_enter(&texts));
                                }
                                "escape" | "close" | "sl:escape" => sub_actions.extend(sl.press_escape()),
                                "backspace" | "sl:backspace" => {
                                    sl.press_backspace();
                                }
                                click if click.starts_with("sl:click:") || click.starts_with("click:") => {
                                    let target = click.strip_prefix("sl:click:").unwrap_or_else(|| &click[6..]);
                                    match target {
                                        "ok" | "load" | "save" => {
                                            let r = SL_BUTTON_RECTS[0];
                                            let mid = [0.5 * (r[0] + r[2]) as f32, 0.5 * (r[1] + r[3]) as f32];
                                            sub_actions.extend(sl.press_mouse(mid));
                                            sub_actions.extend(sl.release_mouse(Some(mid), &texts));
                                        }
                                        "delete" => {
                                            let r = SL_BUTTON_RECTS[1];
                                            let mid = [0.5 * (r[0] + r[2]) as f32, 0.5 * (r[1] + r[3]) as f32];
                                            sub_actions.extend(sl.press_mouse(mid));
                                            sub_actions.extend(sl.release_mouse(Some(mid), &texts));
                                        }
                                        "cancel" => {
                                            let r = SL_BUTTON_RECTS[2];
                                            let mid = [0.5 * (r[0] + r[2]) as f32, 0.5 * (r[1] + r[3]) as f32];
                                            sub_actions.extend(sl.press_mouse(mid));
                                            sub_actions.extend(sl.release_mouse(Some(mid), &texts));
                                        }
                                        "up" => sub_actions.extend(sl.scroll_step(-1)),
                                        "down" => sub_actions.extend(sl.scroll_step(1)),
                                        "yes" | "btn0" => {
                                            if let Some(r) = sl.popup.as_ref().and_then(|p| p.button_rects(sl.is_save).into_iter().next()) {
                                                let mid = [0.5 * (r[0] + r[2]) as f32, 0.5 * (r[1] + r[3]) as f32];
                                                sub_actions.extend(sl.press_mouse(mid));
                                                sub_actions.extend(sl.release_mouse(Some(mid), &texts));
                                            }
                                        }
                                        "no" | "btn1" => {
                                            if let Some(r) = sl.popup.as_ref().and_then(|p| p.button_rects(sl.is_save).into_iter().nth(1)) {
                                                let mid = [0.5 * (r[0] + r[2]) as f32, 0.5 * (r[1] + r[3]) as f32];
                                                sub_actions.extend(sl.press_mouse(mid));
                                                sub_actions.extend(sl.release_mouse(Some(mid), &texts));
                                            }
                                        }
                                        r if r.starts_with("row") => {
                                            if let Ok(idx) = r[3..].parse::<usize>() {
                                                if idx < SL_LIST_ROWS {
                                                    let rect = sl_list_row_rect(idx);
                                                    let mid = [0.5 * (rect[0] + rect[2]) as f32, 0.5 * (rect[1] + rect[3]) as f32];
                                                    sub_actions.extend(sl.press_mouse(mid));
                                                }
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                }
                MenuScreen::Credits => {
                    if matches!(sub.as_str(), "escape" | "close" | "credits:escape") {
                        sub_actions.push(SubmenuAction::ExitCreditsToMain);
                    }
                }
            }
        }

        // Physical keyboard and mouse input.
        match menu.screen {
            MenuScreen::MainMenu => {
                let texts = menu.texts.clone();
                if keys.just_pressed(KeyCode::ArrowUp) {
                    actions.extend(menu.state.move_selection(-1));
                }
                if keys.just_pressed(KeyCode::ArrowDown) {
                    actions.extend(menu.state.move_selection(1));
                }
                if keys.just_pressed(KeyCode::ArrowLeft) {
                    actions.extend(menu.state.move_popup_highlight(-1));
                }
                if keys.just_pressed(KeyCode::ArrowRight) {
                    actions.extend(menu.state.move_popup_highlight(1));
                }
                let enter = [KeyCode::Enter, KeyCode::NumpadEnter];
                if keys.any_just_pressed(enter) {
                    actions.extend(menu.state.press_enter(&texts));
                }
                if keys.any_just_released(enter) {
                    actions.extend(menu.state.release_enter(&texts));
                }
                if keys.just_pressed(KeyCode::Escape) {
                    keys.clear_just_pressed(KeyCode::Escape);
                    actions.extend(menu.state.press_escape());
                }
                if buttons.just_pressed(MouseButton::Left) {
                    if let Some(pos) = cursor_layout {
                        actions.extend(menu.state.press_mouse(pos, &texts));
                    }
                }
                if buttons.just_released(MouseButton::Left) {
                    actions.extend(menu.state.release_mouse(cursor_layout, &texts));
                }
            }
            MenuScreen::Options if menu.game_mode.is_enhanced() => {
                let mv = &mut *menu;
                if keys.just_pressed(KeyCode::ArrowUp) {
                    enh_actions.extend(mv.enh_options_state.move_selection(-1, &mv.options));
                }
                if keys.just_pressed(KeyCode::ArrowDown) {
                    enh_actions.extend(mv.enh_options_state.move_selection(1, &mv.options));
                }
                if keys.just_pressed(KeyCode::ArrowLeft) {
                    enh_actions.extend(mv.enh_options_state.adjust_left_right(-1, &mut mv.options));
                }
                if keys.just_pressed(KeyCode::ArrowRight) {
                    enh_actions.extend(mv.enh_options_state.adjust_left_right(1, &mut mv.options));
                }
                if keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter]) {
                    enh_actions.extend(mv.enh_options_state.activate(&mut mv.options));
                }
                if keys.just_pressed(KeyCode::Escape) {
                    keys.clear_just_pressed(KeyCode::Escape);
                    enh_actions.extend(mv.enh_options_state.press_escape());
                }
                if buttons.just_pressed(MouseButton::Left) {
                    if let Some(pos) = cursor_layout {
                        let (acts, drag) = mv.enh_options_state.click_at(pos, &mut mv.options);
                        mv.slider_drag = drag;
                        enh_actions.extend(acts);
                    }
                } else if buttons.pressed(MouseButton::Left) {
                    if let (Some(row), Some(pos)) = (mv.slider_drag, cursor_layout) {
                        enh_actions.extend(mv.enh_options_state.set_slider_from_x(row, pos[0], &mut mv.options));
                    }
                } else {
                    mv.slider_drag = None;
                }
                if buttons.just_released(MouseButton::Left) {
                    mv.slider_drag = None;
                }
            }
            MenuScreen::Options => {
                let mv = &mut *menu;
                if keys.just_pressed(KeyCode::ArrowUp) {
                    sub_actions.extend(mv.options_state.move_selection(-1, &mv.options));
                }
                if keys.just_pressed(KeyCode::ArrowDown) {
                    sub_actions.extend(mv.options_state.move_selection(1, &mv.options));
                }
                if keys.just_pressed(KeyCode::ArrowLeft) {
                    sub_actions.extend(mv.options_state.adjust_left_right(-1, &mut mv.options));
                }
                if keys.just_pressed(KeyCode::ArrowRight) {
                    sub_actions.extend(mv.options_state.adjust_left_right(1, &mut mv.options));
                }
                if keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter]) {
                    sub_actions.extend(mv.options_state.activate(&mut mv.options));
                }
                if keys.just_pressed(KeyCode::Escape) {
                    keys.clear_just_pressed(KeyCode::Escape);
                    sub_actions.extend(mv.options_state.press_escape());
                }
                if buttons.just_pressed(MouseButton::Left) {
                    if let Some(pos) = cursor_layout {
                        let (acts, drag) = mv.options_state.click_at(pos, &mut mv.options);
                        mv.slider_drag = drag;
                        sub_actions.extend(acts);
                    }
                } else if buttons.pressed(MouseButton::Left) {
                    if let (Some(row), Some(pos)) = (mv.slider_drag, cursor_layout) {
                        sub_actions.extend(mv.options_state.set_slider_from_x(row, pos[0], &mut mv.options));
                    }
                } else {
                    mv.slider_drag = None;
                }
                if buttons.just_released(MouseButton::Left) {
                    mv.slider_drag = None;
                }
            }
            MenuScreen::Graphics if menu.game_mode.is_enhanced() => {
                let mv = &mut *menu;
                if keys.just_pressed(KeyCode::ArrowUp) {
                    enh_actions.extend(mv.enh_graphics_state.move_selection(-1, &mv.kq8r_settings));
                }
                if keys.just_pressed(KeyCode::ArrowDown) {
                    enh_actions.extend(mv.enh_graphics_state.move_selection(1, &mv.kq8r_settings));
                }
                if keys.just_pressed(KeyCode::ArrowLeft) {
                    enh_actions.extend(mv.enh_graphics_state.adjust_left_right(-1, &mut mv.options, &mut mv.kq8r_settings));
                }
                if keys.just_pressed(KeyCode::ArrowRight) {
                    enh_actions.extend(mv.enh_graphics_state.adjust_left_right(1, &mut mv.options, &mut mv.kq8r_settings));
                }
                if keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter]) {
                    enh_actions.extend(mv.enh_graphics_state.activate(&mut mv.options, &mut mv.kq8r_settings));
                }
                if keys.just_pressed(KeyCode::Escape) {
                    keys.clear_just_pressed(KeyCode::Escape);
                    enh_actions.extend(mv.enh_graphics_state.press_escape());
                }
                if buttons.just_pressed(MouseButton::Left) {
                    if let Some(pos) = cursor_layout {
                        let (acts, drag) = mv.enh_graphics_state.click_at(pos, &mut mv.options, &mut mv.kq8r_settings);
                        mv.gra_brightness_drag = drag;
                        enh_actions.extend(acts);
                    }
                } else if buttons.pressed(MouseButton::Left) && mv.gra_brightness_drag {
                    if let Some(pos) = cursor_layout {
                        enh_actions.extend(mv.enh_graphics_state.set_brightness_from_x(pos[0], &mut mv.options));
                    }
                } else {
                    mv.gra_brightness_drag = false;
                }
                if buttons.just_released(MouseButton::Left) {
                    mv.gra_brightness_drag = false;
                }
            }
            MenuScreen::Graphics => {
                let mv = &mut *menu;
                if keys.just_pressed(KeyCode::ArrowUp) {
                    sub_actions.extend(mv.graphics_state.move_selection(-1));
                }
                if keys.just_pressed(KeyCode::ArrowDown) {
                    sub_actions.extend(mv.graphics_state.move_selection(1));
                }
                if keys.just_pressed(KeyCode::ArrowLeft) {
                    sub_actions.extend(mv.graphics_state.adjust_left_right(-1, &mut mv.options));
                }
                if keys.just_pressed(KeyCode::ArrowRight) {
                    sub_actions.extend(mv.graphics_state.adjust_left_right(1, &mut mv.options));
                }
                if keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter]) {
                    sub_actions.extend(mv.graphics_state.activate(&mut mv.options));
                }
                if keys.just_pressed(KeyCode::Escape) {
                    keys.clear_just_pressed(KeyCode::Escape);
                    sub_actions.extend(mv.graphics_state.press_escape());
                }
                if buttons.just_pressed(MouseButton::Left) {
                    if let Some(pos) = cursor_layout {
                        let (acts, drag) = mv.graphics_state.click_at(pos, &mut mv.options);
                        mv.gra_brightness_drag = drag;
                        sub_actions.extend(acts);
                    }
                } else if buttons.pressed(MouseButton::Left) && mv.gra_brightness_drag {
                    if let Some(pos) = cursor_layout {
                        sub_actions.extend(mv.graphics_state.set_brightness_from_x(pos[0], &mut mv.options));
                    }
                } else {
                    mv.gra_brightness_drag = false;
                }
                if buttons.just_released(MouseButton::Left) {
                    mv.gra_brightness_drag = false;
                }
            }
            MenuScreen::Enhancements => {
                let mv = &mut *menu;
                if keys.just_pressed(KeyCode::ArrowUp) {
                    enh_actions.extend(mv.enhancements_state.move_selection(-1, &mv.kq8r_settings));
                }
                if keys.just_pressed(KeyCode::ArrowDown) {
                    enh_actions.extend(mv.enhancements_state.move_selection(1, &mv.kq8r_settings));
                }
                if keys.just_pressed(KeyCode::ArrowLeft) {
                    enh_actions.extend(mv.enhancements_state.adjust_left_right(-1, &mut mv.kq8r_settings));
                }
                if keys.just_pressed(KeyCode::ArrowRight) {
                    enh_actions.extend(mv.enhancements_state.adjust_left_right(1, &mut mv.kq8r_settings));
                }
                if keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter]) {
                    enh_actions.extend(mv.enhancements_state.activate(&mut mv.kq8r_settings));
                }
                if keys.just_pressed(KeyCode::Escape) {
                    keys.clear_just_pressed(KeyCode::Escape);
                    enh_actions.extend(mv.enhancements_state.press_escape());
                }
                if buttons.just_pressed(MouseButton::Left) {
                    if let Some(pos) = cursor_layout {
                        let (acts, drag) = mv.enhancements_state.click_at(pos, &mut mv.kq8r_settings);
                        mv.enh_slider_drag = drag;
                        enh_actions.extend(acts);
                    }
                } else if buttons.pressed(MouseButton::Left) {
                    if let (Some(row), Some(pos)) = (mv.enh_slider_drag, cursor_layout) {
                        enh_actions.extend(mv.enhancements_state.set_slider_from_x(row, pos[0], &mut mv.kq8r_settings));
                    }
                } else {
                    mv.enh_slider_drag = None;
                }
            }
            MenuScreen::RayTracing => {
                let mv = &mut *menu;
                if keys.just_pressed(KeyCode::ArrowUp) {
                    enh_actions.extend(mv.ray_tracing_state.move_selection(-1, &mv.kq8r_settings));
                }
                if keys.just_pressed(KeyCode::ArrowDown) {
                    enh_actions.extend(mv.ray_tracing_state.move_selection(1, &mv.kq8r_settings));
                }
                if keys.just_pressed(KeyCode::ArrowLeft) {
                    enh_actions.extend(mv.ray_tracing_state.adjust_left_right(-1, &mut mv.kq8r_settings));
                }
                if keys.just_pressed(KeyCode::ArrowRight) {
                    enh_actions.extend(mv.ray_tracing_state.adjust_left_right(1, &mut mv.kq8r_settings));
                }
                if keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter]) {
                    enh_actions.extend(mv.ray_tracing_state.activate(&mut mv.kq8r_settings));
                }
                if keys.just_pressed(KeyCode::Escape) {
                    keys.clear_just_pressed(KeyCode::Escape);
                    enh_actions.extend(mv.ray_tracing_state.press_escape());
                }
                if buttons.just_pressed(MouseButton::Left) {
                    if let Some(pos) = cursor_layout {
                        enh_actions.extend(mv.ray_tracing_state.click_at(pos, &mut mv.kq8r_settings));
                    }
                }
            }
            MenuScreen::MoveKeys if menu.game_mode.is_enhanced() => {
                menu.controls_input(&mut keys, &buttons, cursor_layout, &scroll, &mut sub_actions, &mut enh_actions);
            }
            MenuScreen::MoveKeys => {
                let mv = &mut *menu;
                if mv.movekeys_state.capturing.is_some() {
                    if let Some(vk) = just_pressed_vk(&keys) {
                        keys.clear_just_pressed(KeyCode::Escape);
                        sub_actions.extend(mv.movekeys_state.press_vk(vk));
                    }
                } else {
                    if keys.just_pressed(KeyCode::ArrowUp) {
                        sub_actions.extend(mv.movekeys_state.move_selection(-1));
                    }
                    if keys.just_pressed(KeyCode::ArrowDown) {
                        sub_actions.extend(mv.movekeys_state.move_selection(1));
                    }
                    if keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter]) {
                        sub_actions.extend(mv.movekeys_state.activate());
                    }
                    if keys.just_pressed(KeyCode::Escape) {
                        keys.clear_just_pressed(KeyCode::Escape);
                        sub_actions.extend(mv.movekeys_state.press_escape());
                    }
                    if buttons.just_pressed(MouseButton::Left) {
                        if let Some(pos) = cursor_layout {
                            sub_actions.extend(mv.movekeys_state.click_at(pos));
                        }
                    }
                }
            }
            MenuScreen::LoadGame | MenuScreen::SaveGame => {
                let texts = menu.submenu_texts.clone();
                if let Some(sl) = menu.saveload_state.as_mut() {
                    if keys.just_pressed(KeyCode::ArrowUp) {
                        sub_actions.extend(sl.move_list(-1));
                    }
                    if keys.just_pressed(KeyCode::ArrowDown) {
                        sub_actions.extend(sl.move_list(1));
                    }
                    if keys.just_pressed(KeyCode::ArrowLeft) {
                        sub_actions.extend(sl.move_button(-1));
                    }
                    if keys.just_pressed(KeyCode::ArrowRight) {
                        sub_actions.extend(sl.move_button(1));
                    }
                    let enter = [KeyCode::Enter, KeyCode::NumpadEnter];
                    if keys.any_just_pressed(enter) {
                        sub_actions.extend(sl.press_enter());
                    }
                    if keys.any_just_released(enter) {
                        sub_actions.extend(sl.release_enter(&texts));
                    }
                    if keys.just_pressed(KeyCode::Escape) {
                        keys.clear_just_pressed(KeyCode::Escape);
                        sub_actions.extend(sl.press_escape());
                    }
                    if keys.just_pressed(KeyCode::Backspace) {
                        sl.press_backspace();
                    }
                    if sl.is_save
                        && !keys.any_pressed([
                            KeyCode::ControlLeft,
                            KeyCode::ControlRight,
                            KeyCode::AltLeft,
                            KeyCode::AltRight,
                        ])
                    {
                        for ch in typed_chars {
                            sl.type_char(ch);
                        }
                    }
                    if buttons.just_pressed(MouseButton::Left) {
                        if let Some(pos) = cursor_layout {
                            sub_actions.extend(sl.press_mouse(pos));
                        }
                    } else if buttons.pressed(MouseButton::Left) && sl.scroll_drag {
                        if let Some(pos) = cursor_layout {
                            sub_actions.extend(sl.drag_thumb(pos[1]));
                        }
                    } else if !buttons.pressed(MouseButton::Left) {
                        sl.scroll_drag = false;
                    }
                    if buttons.just_released(MouseButton::Left) {
                        sub_actions.extend(sl.release_mouse(cursor_layout, &texts));
                    }
                }
            }
            MenuScreen::Credits => {
                if keys.just_pressed(KeyCode::Escape) {
                    keys.clear_just_pressed(KeyCode::Escape);
                    sub_actions.push(SubmenuAction::ExitCreditsToMain);
                }
            }
        }
    }

    // 4. Execute emitted MenuActions.
    for action in actions {
        match action {
            MenuAction::PlayMenuSound { file, why } => {
                menu.note(format!("sound: {file} ({why})"));
                if let Some(snd) = sound.as_mut() {
                    snd.play_menu_sound(file, why);
                }
            }
            MenuAction::StartTheme => {
                menu.note("theme: start theme.aud in group 4, full loudness, no fade-in (rule 8)");
                if let Some(snd) = sound.as_mut() {
                    snd.start_menu_theme();
                }
            }
            MenuAction::FadeTheme => {
                menu.note("theme: fade theme.aud 1.0 -> 0.0 at 1.0/s over 1 s (rule 9)");
                if let Some(snd) = sound.as_mut() {
                    snd.fade_menu_theme();
                }
            }
            MenuAction::ResumeGame => {
                if let Some(snd) = sound.as_mut() {
                    snd.set_game_paused(false);
                }
                menu.summary(&shared, "resumed gameplay (rule 9): theme fading out over 1 s, world clock & sounds resumed");
            }
            MenuAction::StartNewGame { combat_level_number, factor } => {
                menu.summary(
                    &shared,
                    format!("starting New game in Daventry: combat level {combat_level_number} ({factor}), kept worlds cleared, conStart.cs skipped, BeginNow queued (rules 10, 24)"),
                );
                change.start_new_game(combat_level_number);
            }
            MenuAction::OpenSubScreen(MenuItem::Options) => {
                if let Some(s) = sim.as_ref() {
                    menu.options.not_starting_help = s.active.world.help.not_starting_help;
                    if let Some(v) = s.active.scripts.vars.get("Options::Captions") {
                        menu.options.captions = !matches!(v.to_ascii_lowercase().as_str(), "0" | "false");
                    }
                }
                let opts_snapshot = menu.options.clone();
                menu.slider_drag = None;
                menu.screen = MenuScreen::Options;
                menu.last_drawn_key = None;
                if menu.game_mode.is_enhanced() {
                    menu.kq8r_settings.smooth_animations = crate::smooth_view::on();
                    menu.kq8r_settings.smooth_join_ms = (crate::smooth_view::join_length() * 1000.0).round() as u32;
                    if let Some(g) = gui.as_ref() {
                        menu.kq8r_settings.widescreen_hud = g.corners;
                    }
                    if let Some(cam) = game_cam.as_ref() {
                        menu.kq8r_settings.camera_style = cam.camera_style();
                        menu.kq8r_settings.enhanced_1p_camera = cam.is_enhanced_1p();
                    }
                    menu.enh_options_state.reset_on_open(&opts_snapshot);
                    let msg = format!(
                        "opened Enhanced Options screen: music={}%, sfx={}%, speech={}%, captions={}, notStartingHelp={}, display={}, smooth={}, widescreen_hud={}, enhanced_3p={}, enhanced_1p={}",
                        menu.enh_options_state.music_slider,
                        menu.enh_options_state.sfx_slider,
                        menu.enh_options_state.speech_slider,
                        menu.options.captions,
                        menu.options.not_starting_help,
                        menu.kq8r_settings.display_mode.config_value(),
                        menu.kq8r_settings.smooth_animations,
                        menu.kq8r_settings.widescreen_hud,
                        menu.kq8r_settings.camera_style,
                        menu.kq8r_settings.enhanced_1p_camera,
                    );
                    menu.summary(&shared, msg);
                } else {
                    menu.options_state.reset_on_open(&opts_snapshot);
                    let msg = format!(
                        "opened Options screen (submenus.md rules 12-16): music={}%, sfx={}%, speech={}%, captions={}, notStartingHelp={}",
                        menu.options_state.music_slider,
                        menu.options_state.sfx_slider,
                        menu.options_state.speech_slider,
                        menu.options.captions,
                        menu.options.not_starting_help
                    );
                    menu.summary(&shared, msg);
                }
            }
            MenuAction::OpenSubScreen(item @ (MenuItem::Load | MenuItem::Save)) => {
                let is_save = item == MenuItem::Save;
                let entries = menu.scan_saveload_entries();
                let count = entries.len();
                menu.saveload_state = Some(SaveLoadState::new(is_save, entries));
                menu.refresh_saveload_preview();
                menu.screen = if is_save { MenuScreen::SaveGame } else { MenuScreen::LoadGame };
                menu.last_drawn_key = None;
                let preview = menu.sl_preview_rgba.is_some();
                menu.summary(
                    &shared,
                    format!(
                        "opened {} screen (submenus.md rules 3-9): {count} saved game(s), preview_loaded={preview}",
                        if is_save { "Save Game" } else { "Load Game" }
                    ),
                );
            }
            MenuAction::OpenSubScreen(item) => {
                menu.summary(
                    &shared,
                    format!(
                        "{} screen chosen (rule 11): sub-screen not built yet; staying on main menu with theme.aud playing unchanged",
                        item.default_label()
                    ),
                );
            }
            MenuAction::ReplayIntro => {
                menu.theme_restart_timer_ms = None;
                if let Some(snd) = sound.as_mut() {
                    snd.fade_menu_theme();
                }
                let sound_off = sound.as_ref().is_some_and(|snd| snd.output_off());
                if let Some(path) = crate::movie_view::resolve_movie_path(&menu.game, "w32opn_1.dll") {
                    if let Some(mp) = movie.as_deref_mut() {
                        mp.queue_start(path, true, true, sound_off);
                    }
                } else {
                    menu.summary(&shared, "Replay Intro: w32opn_1.dll / .avi not found; returning to menu (submenus.md rule 28)");
                    let more = menu.state.finish_replay_intro();
                    for a in more {
                        if let MenuAction::Note(n) = a {
                            menu.note(n);
                        }
                    }
                    menu.theme_restart_timer_ms = Some(200.0);
                }
            }
            MenuAction::Quit => {
                menu.summary(&shared, "Quit confirmed (rule 13): exiting program");
                commands.write_message(AppExit::Success);
            }
            MenuAction::DeleteCorruptSave { file } => {
                // AGENTS.md Hard Rule 4 & main-menu.md "Do not reproduce" 3: never write/delete in MASK/.
                menu.summary(
                    &shared,
                    format!("corrupt save {file}: user chose Yes; file in read-only game install MASK/ left untouched on disk and skipped for this session (AGENTS.md rule 4)"),
                );
            }
            MenuAction::Note(line) => {
                menu.note(line);
            }
        }
    }

    // 4b. Execute emitted SubmenuActions (Options & Credits).
    for action in sub_actions {
        match action {
            SubmenuAction::PlaySound(file) => {
                menu.note(format!("sound: {file} (submenu)"));
                if let Some(snd) = sound.as_mut() {
                    snd.play_menu_sound(file, format!("submenu {:?}", menu.screen));
                }
            }
            SubmenuAction::UpdateVolumes { music, sfx, speech } => {
                if let Some(snd) = sound.as_mut() {
                    snd.set_group_volumes(music, sfx, speech);
                }
            }
            SubmenuAction::ApplyGraphics { dynamic_lighting, shadow_mask, brightness, mode_800 } => {
                if let Some(sw) = shadow_world.as_deref_mut() {
                    sw.mask = shadow_mask;
                }
                if let Some(gl) = ground_light.as_deref_mut() {
                    crate::light_view::set_dynamic_lighting(
                        dynamic_lighting,
                        "Graphics menu",
                        &shared,
                        gl,
                        &mut images,
                        &mut ground_materials,
                        &mut light_label,
                    );
                }
                let factor = brightness_factor(brightness);
                if let Some(ol) = object_light.as_deref_mut() {
                    ol.brightness = factor;
                    crate::object_light::write_haze_buffer(
                        &mut shader_buffers,
                        &ol.haze_buffer,
                        &ol.haze,
                        ol.haze_on,
                        factor,
                    );
                }
                if !menu.game_mode.is_enhanced() {
                    if let Some(g) = gui.as_deref_mut() {
                        g.set_wide_mode(mode_800);
                    }
                    if let Some(cs) = caption_style.as_deref_mut() {
                        cs.set_wide_mode(mode_800);
                    }
                }
                menu.note(format!(
                    "applied Graphics: dynamic_lighting={dynamic_lighting}, shadow_mask={shadow_mask} ({shadow_mask:#x}), brightness={brightness} ({factor:.2}), mode_800={mode_800}"
                ));
            }
            SubmenuAction::SwitchScreen(MenuScreen::Options) => {
                menu.gra_brightness_drag = false;
                menu.screen = MenuScreen::Options;
                menu.last_drawn_key = None;
                menu.summary(&shared, "returned to Options screen");
            }
            SubmenuAction::SwitchScreen(MenuScreen::Graphics) => {
                if let Some(gl) = ground_light.as_ref() {
                    menu.options.dynamic_lighting = gl.dynamic;
                }
                if let Some(sw) = shadow_world.as_ref() {
                    menu.options.shadow_mask = sw.mask;
                }
                menu.graphics_state.reset_on_open();
                menu.gra_brightness_drag = false;
                menu.screen = MenuScreen::Graphics;
                menu.last_drawn_key = None;
                let msg = format!(
                    "opened Graphics screen (submenus.md rules 17-19): dynamic={}, shadow_mask={}, brightness={} ({:.2})",
                    menu.options.dynamic_lighting,
                    menu.options.shadow_mask,
                    menu.options.brightness,
                    brightness_factor(menu.options.brightness)
                );
                menu.summary(&shared, msg);
            }
            SubmenuAction::SwitchScreen(MenuScreen::MoveKeys) => {
                menu.movekeys_state.reset_on_open();
                menu.screen = MenuScreen::MoveKeys;
                menu.last_drawn_key = None;
                menu.summary(&shared, "opened Remap Move Keys screen (submenus.md rules 20-22)");
            }
            SubmenuAction::SwitchScreen(MenuScreen::Credits) => {
                let (level, xp, score) = sim
                    .as_ref()
                    .and_then(|s| {
                        s.active.world.connor_stats.map(|c| {
                            (
                                c.level,
                                c.stats.0[4],
                                credits_total_score(c.level, c.stats.0[4]),
                            )
                        })
                    })
                    .unwrap_or((0, 0, 0));
                let cs = CreditsState::from_msg(menu.msg400.as_ref(), score);
                let count = cs.pages.len();
                menu.credits_state = Some(cs);
                menu.screen = MenuScreen::Credits;
                menu.last_drawn_key = None;
                menu.summary(
                    &shared,
                    format!("opened Credits screen ({count} pages from 400.MSG, level={level}, xp={xp}, score={score}; submenus.md rules 23-25, Q206)"),
                );
            }
            SubmenuAction::SwitchScreen(target) => {
                menu.summary(
                    &shared,
                    format!("{target:?} screen selected: coming in next step"),
                );
            }
            SubmenuAction::LoadThumbnail { path } => {
                menu.sl_preview_rgba = menu.load_thumbnail_from_path(&path);
                menu.sl_preview_rev = menu.sl_preview_rev.wrapping_add(1);
                menu.last_drawn_key = None;
                let ok = menu.sl_preview_rgba.is_some();
                menu.note(format!(
                    "loadgame thumbnail decoded after 1.0 s debounce from {} (ok={ok})",
                    path.display(),
                ));
            }
            SubmenuAction::DeleteSave { slot, path, read_only } => {
                if read_only {
                    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                        menu.hidden_saveload_entries.insert(name.to_ascii_lowercase());
                    }
                    menu.summary(
                        &shared,
                        format!(
                            "delete save{slot}.vol: read-only MASK/save file kept untouched on disk and hidden for session (AGENTS.md rule 4)"
                        ),
                    );
                } else {
                    match std::fs::remove_file(&path) {
                        Ok(()) => menu.summary(&shared, format!("deleted user save {}", path.display())),
                        Err(e) => menu.summary(&shared, format!("failed to delete {}: {e}", path.display())),
                    }
                }
                let entries = menu.scan_saveload_entries();
                menu.state.has_saves = !entries.is_empty();
                if let Some(sl) = menu.saveload_state.as_mut() {
                    sl.set_entries(entries);
                }
                menu.refresh_saveload_preview();
                menu.last_drawn_key = None;
            }
            SubmenuAction::PerformSave { slot, name } => {
                let tag = slot.to_string();
                match perform_save_to_tag(
                    &tag,
                    &name,
                    &menu,
                    sound.as_deref(),
                    sim.as_deref_mut(),
                    connor.as_deref(),
                    &change,
                    game_cam.as_deref(),
                ) {
                    Ok((_, msg)) => menu.summary(&shared, format!("{msg}; returned to Main Menu (submenus.md rule 10)")),
                    Err(e) => menu.summary(&shared, e),
                }
                menu.state.has_saves = true;
                menu.saveload_state = None;
                menu.sl_preview_rgba = None;
                menu.screen = MenuScreen::MainMenu;
                menu.last_drawn_key = None;
            }
            SubmenuAction::PerformLoad { slot, path, name } => {
                let tag = slot.to_string();
                match perform_load_from_path(
                    &tag,
                    &path,
                    &name,
                    &mut menu,
                    sound.as_deref_mut(),
                    &mut change,
                ) {
                    Ok(msg) => menu.summary(&shared, msg),
                    Err(e) => menu.summary(&shared, e),
                }
            }
            SubmenuAction::ReturnToMainMenu => {
                menu.saveload_state = None;
                menu.sl_preview_rgba = None;
                menu.screen = MenuScreen::MainMenu;
                menu.last_drawn_key = None;
                menu.note("returned to Main Menu from Save/Load");
            }
            SubmenuAction::SaveMoveKeysAndReturnToOptions => {
                let text = menu.movekeys_state.file.format();
                match write_user_config("movekeys.kq", &text) {
                    Ok(path) => menu.summary(
                        &shared,
                        format!("saved {} and returned to Options", path.display()),
                    ),
                    Err(e) => menu.summary(&shared, format!("failed to write movekeys.kq: {e}")),
                }
                if let Some(g) = gui.as_deref_mut() {
                    g.reload_movekeys();
                }
                if let Some(c) = connor.as_deref_mut() {
                    c.controls.apply_movekeys(text.as_bytes());
                }
                if let Some(cam) = game_cam.as_deref_mut() {
                    cam.apply_movekeys(text.as_bytes());
                }
                menu.screen = MenuScreen::Options;
                menu.last_drawn_key = None;
            }
            SubmenuAction::SaveOptionsAndReturnToMain => {
                let text = menu.options.format();
                match write_user_config("Options.cs", &text) {
                    Ok(path) => {
                        let msg = format!(
                            "saved {} (music={:.2}, sfx={:.2}, speech={:.2}, captions={}, notStartingHelp={}) and returned to Main Menu (theme.aud unchanged)",
                            path.display(),
                            menu.options.music_vol,
                            menu.options.sfx_vol,
                            menu.options.speech_vol,
                            menu.options.captions,
                            menu.options.not_starting_help
                        );
                        menu.summary(&shared, msg);
                    }
                    Err(e) => menu.summary(&shared, format!("failed to write Options.cs: {e}")),
                }
                if let Some(s) = sim.as_deref_mut() {
                    s.active.world.help.set_not_starting_help(menu.options.not_starting_help);
                    s.active.scripts.vars.set(
                        "Options::Captions",
                        if menu.options.captions { "true".into() } else { "false".into() },
                    );
                }
                menu.slider_drag = None;
                menu.screen = MenuScreen::MainMenu;
                menu.last_drawn_key = None;
            }
            SubmenuAction::ExitCreditsToMain => {
                menu.credits_state = None;
                menu.screen = MenuScreen::MainMenu;
                menu.last_drawn_key = None;
                if let Some(snd) = sound.as_mut() {
                    snd.fade_menu_theme();
                    snd.start_menu_theme();
                }
                menu.summary(
                    &shared,
                    "exited Credits -> Main Menu (submenus.md rule 25: theme.aud faded out and restarted)",
                );
            }
            SubmenuAction::Note(line) => {
                menu.note(line);
            }
        }
    }

    // 4c. Execute emitted EnhancedActions (M7 Enhanced Options / Graphics / Enhancements).
    // Only a deliberate camera selection replaces a one-run override.
    if menu.kq8r_settings.camera_style != style_before_input && menu.screen == MenuScreen::Enhancements {
        menu.style_before_override = None;
    }
    for action in enh_actions {
        match action {
            EnhancedAction::PlaySound(file) => {
                menu.note(format!("sound: {file} (enhanced menu)"));
                if let Some(snd) = sound.as_mut() {
                    snd.play_menu_sound(file, format!("enhanced menu {:?}", menu.screen));
                }
            }
            EnhancedAction::UpdateVolumes { music, sfx, speech } => {
                if let Some(snd) = sound.as_mut() {
                    snd.set_group_volumes(music, sfx, speech);
                }
            }
            EnhancedAction::ApplyGraphics { dynamic_lighting, shadow_mask, brightness } => {
                if let Some(sw) = shadow_world.as_deref_mut() {
                    sw.mask = shadow_mask;
                }
                if let Some(gl) = ground_light.as_deref_mut() {
                    crate::light_view::set_dynamic_lighting(
                        dynamic_lighting,
                        "Enhanced Graphics menu",
                        &shared,
                        gl,
                        &mut images,
                        &mut ground_materials,
                        &mut light_label,
                    );
                }
                let factor = brightness_factor(brightness);
                if let Some(ol) = object_light.as_deref_mut() {
                    ol.brightness = factor;
                    crate::object_light::write_haze_buffer(
                        &mut shader_buffers,
                        &ol.haze_buffer,
                        &ol.haze,
                        ol.haze_on,
                        factor,
                    );
                }
                menu.note(format!(
                    "applied Enhanced Graphics: dynamic_lighting={dynamic_lighting}, shadow_mask={shadow_mask} ({shadow_mask:#x}), brightness={brightness} ({factor:.2})"
                ));
            }
            EnhancedAction::ApplyKq8rSettings { display_mode, fps_limit, smooth_animations, smooth_join_ms, widescreen_hud, camera_style, enhanced_1p_camera } => {
                if let Some(limiter) = fps_limiter.as_deref_mut() {
                    limiter.set_limit(fps_limit);
                }
                let smooth_msg = crate::smooth_view::set(smooth_animations);
                let join_msg = crate::smooth_view::set_join(smooth_join_ms as f32 / 1000.0);
                if let Some(g) = gui.as_deref_mut() {
                    g.corners = widescreen_hud;
                }
                if let Some(cam) = game_cam.as_deref_mut() {
                    cam.set_camera_style(camera_style);
                    cam.set_enhanced_1p(enhanced_1p_camera);
                }
                if let Some(o) = change.options.as_mut() {
                    o.corners = widescreen_hud;
                    o.camera_style = camera_style;
                    o.enhanced_1p_camera = enhanced_1p_camera;
                }
                menu.note(format!(
                    "applied KQ8R settings: display={}, fps={}, smooth={smooth_animations}, join_ms={smooth_join_ms}, widescreen_hud={widescreen_hud}, enhanced_3p={camera_style}, enhanced_1p={enhanced_1p_camera} ({smooth_msg}; {join_msg})",
                    display_mode.config_value(),
                    fps_limit.config_value(),
                ));
            }
            EnhancedAction::SwitchScreen(MenuScreen::Options) => {
                menu.gra_brightness_drag = false;
                menu.enh_slider_drag = None;
                menu.screen = MenuScreen::Options;
                menu.last_drawn_key = None;
                menu.summary(&shared, "returned to Enhanced Options screen");
            }
            EnhancedAction::SwitchScreen(MenuScreen::Graphics) => {
                if menu.screen == MenuScreen::RayTracing {
                    let page = if menu.ray_tracing_state.fog_page { "Volumetric Fog" } else { "Ray Tracing" };
                    let mut saved = menu.kq8r_settings.clone();
                    if let Some(style) = menu.style_before_override {
                        saved.camera_style = style;
                    }
                    let cfg_text = saved.format();
                    match write_user_config(KQ8R_CONFIG_FILE, &cfg_text) {
                        Ok(path) => menu.note(format!("saved {} on leaving {page} screen", path.display())),
                        Err(e) => menu.summary(&shared, format!("failed to write {KQ8R_CONFIG_FILE}: {e}")),
                    }
                }
                if let Some(gl) = ground_light.as_ref() {
                    menu.options.dynamic_lighting = gl.dynamic;
                }
                if let Some(sw) = shadow_world.as_ref() {
                    menu.options.shadow_mask = sw.mask;
                }
                menu.enh_graphics_state.reset_on_open();
                menu.gra_brightness_drag = false;
                menu.screen = MenuScreen::Graphics;
                menu.last_drawn_key = None;
                let msg = format!(
                    "opened Enhanced Graphics screen: display={}, fps={}, dynamic={}, shadow_mask={}, brightness={} ({:.2})",
                    menu.kq8r_settings.display_mode.config_value(),
                    menu.kq8r_settings.fps_limit.config_value(),
                    menu.options.dynamic_lighting,
                    menu.options.shadow_mask,
                    menu.options.brightness,
                    brightness_factor(menu.options.brightness),
                );
                menu.summary(&shared, msg);
            }
            EnhancedAction::SwitchScreen(MenuScreen::Enhancements) => {
                menu.kq8r_settings.smooth_animations = crate::smooth_view::on();
                menu.kq8r_settings.smooth_join_ms = (crate::smooth_view::join_length() * 1000.0).round() as u32;
                if let Some(g) = gui.as_ref() {
                    menu.kq8r_settings.widescreen_hud = g.corners;
                }
                if let Some(cam) = game_cam.as_ref() {
                    menu.kq8r_settings.camera_style = cam.camera_style();
                    menu.kq8r_settings.enhanced_1p_camera = cam.is_enhanced_1p();
                }
                menu.enhancements_state.reset_on_open();
                menu.enh_slider_drag = None;
                menu.screen = MenuScreen::Enhancements;
                menu.last_drawn_key = None;
                let msg = format!(
                    "opened Enhancements screen: smooth={}, join_ms={}, widescreen_hud={}, enhanced_3p={}, enhanced_1p={}, first_person_sensitivity={}%",
                    menu.kq8r_settings.smooth_animations,
                    menu.kq8r_settings.smooth_join_ms,
                    menu.kq8r_settings.widescreen_hud,
                    menu.kq8r_settings.camera_style,
                    menu.kq8r_settings.enhanced_1p_camera,
                    menu.kq8r_settings.first_person_sensitivity,
                );
                menu.summary(&shared, msg);
            }
            EnhancedAction::OpenVolumetricFog => {
                menu.ray_tracing_state.reset_on_open();
                menu.ray_tracing_state.fog_page = true;
                menu.screen = MenuScreen::RayTracing;
                menu.last_drawn_key = None;
                let msg = format!(
                    "opened Volumetric Fog screen: quality={}, density={}%, ground_mist={}, sunlight={}, local_lights={}, interactive_mist={}",
                    menu.kq8r_settings.rt_fog.label(),
                    menu.kq8r_settings.rt_fog_density,
                    menu.kq8r_settings.rt_fog_ground,
                    menu.kq8r_settings.rt_fog_sun,
                    menu.kq8r_settings.rt_fog_local,
                    menu.kq8r_settings.rt_fog_interactive,
                );
                menu.summary(&shared, msg);
            }
            EnhancedAction::SwitchScreen(MenuScreen::RayTracing) => {
                menu.ray_tracing_state.reset_on_open();
                menu.screen = MenuScreen::RayTracing;
                menu.last_drawn_key = None;
                let msg = format!(
                    "opened Ray Tracing screen: mode={}, bounces={}, material={}, filter={}, lights={}, reach={}, power={}, fill={} {}, water={}, metal={}, plate={}, overlay={}",
                    menu.kq8r_settings.rt_mode.label(),
                    menu.kq8r_settings.rt_bounces,
                    menu.kq8r_settings.rt_material.label(),
                    if menu.kq8r_settings.rt_indirect_filter { "4 rays + 5x5" } else { "8 rays" },
                    menu.kq8r_settings.rt_local_lights,
                    menu.kq8r_settings.rt_light_reach.label(),
                    menu.kq8r_settings.rt_light_power.label(),
                    menu.kq8r_settings.rt_shadow_fill.label(),
                    menu.kq8r_settings.rt_shadow_fill_level.label(),
                    menu.kq8r_settings.rt_water_reflections,
                    menu.kq8r_settings.rt_metal_highlights,
                    menu.kq8r_settings.rt_plate_scales,
                    menu.kq8r_settings.rt_stats_overlay,
                );
                menu.summary(&shared, msg);
            }
            EnhancedAction::SwitchScreen(MenuScreen::MoveKeys) => {
                menu.movekeys_state.reset_on_open();
                menu.controls = Default::default();
                menu.note("Controls tab: Keyboard");
                menu.screen = MenuScreen::MoveKeys;
                menu.last_drawn_key = None;
                menu.summary(&shared, "opened Remap Move Keys screen (submenus.md rules 20-22)");
            }
            EnhancedAction::SwitchScreen(MenuScreen::Credits) => {
                let (level, xp, score) = sim
                    .as_ref()
                    .and_then(|s| {
                        s.active.world.connor_stats.map(|c| {
                            (
                                c.level,
                                c.stats.0[4],
                                credits_total_score(c.level, c.stats.0[4]),
                            )
                        })
                    })
                    .unwrap_or((0, 0, 0));
                let cs = CreditsState::from_msg(menu.msg400.as_ref(), score);
                let count = cs.pages.len();
                menu.credits_state = Some(cs);
                menu.screen = MenuScreen::Credits;
                menu.last_drawn_key = None;
                menu.summary(
                    &shared,
                    format!("opened Credits screen ({count} pages from 400.MSG, level={level}, xp={xp}, score={score}; submenus.md rules 23-25, Q206)"),
                );
            }
            EnhancedAction::SwitchScreen(target) => {
                menu.summary(&shared, format!("{target:?} screen selected: not wired"));
            }
            EnhancedAction::SaveAndReturnToMain => {
                let opt_text = menu.options.format();
                match write_user_config("Options.cs", &opt_text) {
                    Ok(path) => {
                        let msg = format!(
                            "saved {} (music={:.2}, sfx={:.2}, speech={:.2}, captions={}, notStartingHelp={})",
                            path.display(),
                            menu.options.music_vol,
                            menu.options.sfx_vol,
                            menu.options.speech_vol,
                            menu.options.captions,
                            menu.options.not_starting_help,
                        );
                        menu.summary(&shared, msg);
                    }
                    Err(e) => menu.summary(&shared, format!("failed to write Options.cs: {e}")),
                }
                let mut saved = menu.kq8r_settings.clone();
                if let Some(style) = menu.style_before_override { saved.camera_style = style; }
                let cfg_text = saved.format();
                match write_user_config(KQ8R_CONFIG_FILE, &cfg_text) {
                    Ok(path) => {
                        let msg = format!(
                            "saved {} (display={}, fps={}, smooth={}, join_ms={}, widescreen_hud={}, enhanced_3p={}, enhanced_1p={}, first_person_sensitivity={}%) and returned to Main Menu",
                            path.display(),
                            menu.kq8r_settings.display_mode.config_value(),
                            menu.kq8r_settings.fps_limit.config_value(),
                            menu.kq8r_settings.smooth_animations,
                            menu.kq8r_settings.smooth_join_ms,
                            menu.kq8r_settings.widescreen_hud,
                            saved.camera_style,
                            menu.kq8r_settings.enhanced_1p_camera,
                            menu.kq8r_settings.first_person_sensitivity,
                        );
                        menu.summary(&shared, msg);
                    }
                    Err(e) => menu.summary(&shared, format!("failed to write {KQ8R_CONFIG_FILE}: {e}")),
                }
                if let Some(s) = sim.as_deref_mut() {
                    s.active.world.help.set_not_starting_help(menu.options.not_starting_help);
                    s.active.scripts.vars.set(
                        "Options::Captions",
                        if menu.options.captions { "true".into() } else { "false".into() },
                    );
                }
                menu.slider_drag = None;
                menu.gra_brightness_drag = false;
                menu.enh_slider_drag = None;
                menu.screen = MenuScreen::MainMenu;
                menu.last_drawn_key = None;
            }
            EnhancedAction::SetFirstPersonSensitivity(percent) => {
                if let Some(cam) = game_cam.as_deref_mut() {
                    cam.set_first_person_sensitivity(percent);
                }
                if let Some(options) = change.options.as_mut() {
                    options.first_person_sensitivity = percent;
                }
                menu.note(format!("Controls Camera Sensitivity -> {percent}%"));
            }
            EnhancedAction::Note(line) => {
                menu.note(line);
            }
        }
    }

    // Clear the closing click so HUD slots and world clicks do not see it on the same frame.
    if was_open && !menu.state.open {
        buttons.clear_just_pressed(MouseButton::Left);
        buttons.clear_just_pressed(MouseButton::Right);
        buttons.clear_just_released(MouseButton::Left);
        buttons.clear_just_released(MouseButton::Right);
    }

    // 5. Redraw the 640 x 480 menu image if state or cursor animation frame changed.
    if !menu.state.open {
        for mut v in &mut root_vis {
            *v = Visibility::Hidden;
        }
        return;
    }
    let target_px = if matches!(menu.screen, MenuScreen::LoadGame | MenuScreen::SaveGame) {
        let scale = window.single().ok().map_or(1.0, |w| w.scale_factor());
        [
            ((frame.0[2] * scale).round() as u32).clamp(640, 3840),
            ((frame.0[3] * scale).round() as u32).clamp(480, 2880),
        ]
    } else {
        [640, 480]
    };
    let key = menu.draw_key(target_px);
    if menu.last_drawn_key.as_ref() != Some(&key) {
        let canvas = menu.render_canvas(target_px);
        let mut picture = Image::new(
            Extent3d { width: canvas.width, height: canvas.height, depth_or_array_layers: 1 },
            TextureDimension::D2,
            canvas.rgba,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        );
        picture.sampler = ImageSampler::nearest();
        if let Ok(node) = canvas_node.single() {
            if let Some(mut slot) = images.get_mut(&node.image) {
                *slot = picture;
            }
        }
        menu.last_drawn_key = Some(key);
    }
}

/// Extracts tightly packed RGBA8 sRGB pixels from a captured Bevy [`Image`],
/// handling both `RGBA` and `BGRA` swapchain formats.
fn extract_image_rgba(image: &Image) -> Option<(u32, u32, Vec<u8>)> {
    let w = image.width();
    let h = image.height();
    let count = (w as usize).checked_mul(h as usize)?;
    let byte_len = count.checked_mul(4)?;
    if w == 0 || h == 0 {
        return None;
    }
    let data = image.data.as_deref()?;
    let rgba = match image.texture_descriptor.format {
        TextureFormat::Rgba8UnormSrgb | TextureFormat::Rgba8Unorm => {
            if data.len() < byte_len {
                return None;
            }
            data[..byte_len].to_vec()
        }
        TextureFormat::Bgra8UnormSrgb | TextureFormat::Bgra8Unorm => {
            if data.len() < byte_len {
                return None;
            }
            let mut out = Vec::with_capacity(byte_len);
            for chunk in data[..byte_len].chunks_exact(4) {
                out.extend_from_slice(&[chunk[2], chunk[1], chunk[0], chunk[3]]);
            }
            out
        }
        _ => {
            let mut out = Vec::with_capacity(byte_len);
            for y in 0..h {
                for x in 0..w {
                    let c = image.get_color_at(x, y).ok()?.to_srgba().to_u8_array();
                    out.extend_from_slice(&c);
                }
            }
            out
        }
    };
    Some((w, h, rgba))
}

fn on_thumbnail_captured(
    ev: On<ScreenshotCaptured>,
    menu: Option<ResMut<MenuView>>,
) {
    let Some(mut menu) = menu else { return };
    let fmt = ev.image.texture_descriptor.format;
    let Some((w, h, rgba)) = extract_image_rgba(&ev.image) else {
        menu.note(format!("thumbnail capture failed to extract pixels (format={fmt:?})"));
        return;
    };
    let Some(pixels) = encode_thumbnail_rgba(&rgba, w, h, &menu.saveload_palette) else {
        menu.note(format!("thumbnail capture failed to downsample {w}x{h} (format={fmt:?})"));
        return;
    };
    let mut seen = [false; 256];
    let mut non_zero = 0usize;
    for &p in &pixels {
        seen[p as usize] = true;
        if p != 0 {
            non_zero += 1;
        }
    }
    let distinct = seen.iter().filter(|&&b| b).count();
    let world = menu
        .pending_open
        .as_ref()
        .map(|p| p.world.clone())
        .unwrap_or_default();
    menu.thumbnail = Some(SavedThumbnail {
        width: THUMBNAIL_WIDTH,
        height: THUMBNAIL_HEIGHT,
        world,
        pixels,
    });
    if let Some(pending) = menu.pending_open.as_mut() {
        pending.captured = true;
    }
    menu.note(format!(
        "thumbnail captured: source={w}x{h} format={fmt:?} -> 160x120 distinct_indices={distinct} non_zero_pixels={non_zero}"
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_image_rgba_handles_rgba_and_bgra_without_swapping_channels() {
        let rgba_img = Image::new(
            Extent3d { width: 2, height: 1, depth_or_array_layers: 1 },
            TextureDimension::D2,
            vec![200, 50, 10, 255, 1, 2, 3, 255],
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        );
        let (w, h, out) = extract_image_rgba(&rgba_img).unwrap();
        assert_eq!((w, h), (2, 1));
        assert_eq!(out, vec![200, 50, 10, 255, 1, 2, 3, 255]);

        let bgra_img = Image::new(
            Extent3d { width: 2, height: 1, depth_or_array_layers: 1 },
            TextureDimension::D2,
            vec![10, 50, 200, 255, 3, 2, 1, 255],
            TextureFormat::Bgra8UnormSrgb,
            RenderAssetUsages::default(),
        );
        let (w, h, out) = extract_image_rgba(&bgra_img).unwrap();
        assert_eq!((w, h), (2, 1));
        assert_eq!(out, vec![200, 50, 10, 255, 1, 2, 3, 255]);
    }

    fn tiny_pbm(width: u32, height: u32) -> Vec<u8> {
        let stride = (width as usize).next_multiple_of(4);
        let data_len = stride * height as usize;
        let mut b = Vec::new();
        b.extend_from_slice(b"PBMP");
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(b"head");
        b.extend_from_slice(&20u32.to_le_bytes());
        b.extend_from_slice(&2u32.to_le_bytes());
        b.extend_from_slice(&width.to_le_bytes());
        b.extend_from_slice(&height.to_le_bytes());
        b.extend_from_slice(&8u32.to_le_bytes());
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&(data_len as u32).to_le_bytes());
        b.resize(b.len() + data_len, 0);
        b
    }

    #[test]
    fn saveload_bg_falls_back_to_stock_saveload_pbm_and_prefers_save4x6() {
        let root = std::env::temp_dir().join(format!("kq8_saveload_bg_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("data")).unwrap();
        std::fs::create_dir_all(root.join("GAME/8Gui")).unwrap();
        std::fs::write(root.join("Mask.exe"), b"").unwrap();
        std::fs::write(root.join("GAME/8Gui/saveload.pbm"), tiny_pbm(4, 4)).unwrap();

        let game = GameDir::open(&root).unwrap();
        let (path, bmps) = load_saveload_bg(&game).expect("stock saveload.pbm fallback");
        assert_eq!(path, "GAME/8Gui/saveload.pbm");
        assert_eq!((bmps[0].width, bmps[0].height), (4, 4));

        std::fs::write(root.join("GAME/8Gui/save4x6.pbm"), tiny_pbm(8, 8)).unwrap();
        let (path, bmps) = load_saveload_bg(&game).expect("patched save4x6.pbm preferred");
        assert_eq!(path, "GAME/8Gui/save4x6.pbm");
        assert_eq!((bmps[0].width, bmps[0].height), (8, 8));

        let _ = std::fs::remove_dir_all(&root);
    }
}
