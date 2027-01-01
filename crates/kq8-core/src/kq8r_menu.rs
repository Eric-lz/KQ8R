//! Data-driven state machines for the KQ8R M7 Enhanced Options menus
//! (`docs/DESIGN.md`, "M7 Step 1").
//!
//! Pure Rust (no Bevy): the original 1998 [`crate::submenus::OptionsState`]
//! and [`crate::submenus::GraphicsState`] remain untouched for `--original`
//! mode. All three Enhanced screens emit a [`EnhancedPageView`] so one
//! renderer (`menu_enhanced.rs`) draws them with KQ8's native fonts, palette,
//! background, sliders, and mask cursors on the `640×480` layout.

use crate::kq8r_settings::CameraStyle;
use crate::kq8r_settings::{
    slider_to_smooth_join_ms, smooth_join_to_slider, DisplayMode, FpsLimit, Kq8rSettings,
};
use crate::submenus::{
    brightness_factor, point_in_rect, slider_from_x, slider_to_volume, step_slider_5,
    volume_to_slider, MenuScreen, SubmenuTexts, UserOptions,
};

/// Shared `640×480` layout constants matching `Options.gui` / `Graphics.gui`.
pub const ENH_TITLE_RECT: [i32; 4] = [10, 10, 630, 55];
pub const ENH_CURSOR_SIZE: i32 = 30;
pub const ENH_CURSOR1_X: i32 = 10;
pub const ENH_CURSOR2_X: i32 = 600;
pub const ENH_SLIDER_LEFT: i32 = 330;
pub const ENH_SLIDER_RIGHT: i32 = 530;
pub const ENH_BACK_RECT: [i32; 4] = [40, 430, 600, 470];

/// Left/right spinning mask cursor rectangles centred vertically on `row_rect`.
pub fn cursor_rects_for_row(row_rect: [i32; 4]) -> [[i32; 4]; 2] {
    let top = row_rect[1] + ((row_rect[3] - row_rect[1]) - ENH_CURSOR_SIZE) / 2;
    [
        [ENH_CURSOR1_X, top, ENH_CURSOR1_X + ENH_CURSOR_SIZE, top + ENH_CURSOR_SIZE],
        [ENH_CURSOR2_X, top, ENH_CURSOR2_X + ENH_CURSOR_SIZE, top + ENH_CURSOR_SIZE],
    ]
}

fn slider_track_for_row(row_rect: [i32; 4]) -> [i32; 4] {
    let top = row_rect[1] + ((row_rect[3] - row_rect[1]) - 10) / 2;
    [ENH_SLIDER_LEFT, top, ENH_SLIDER_RIGHT, top + 10]
}

/// Visual kind for a single row in an Enhanced menu page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnhancedRowKind {
    Link,
    Back,
    Slider { value: i32, track_rect: [i32; 4] },
    Value { value: String },
}

/// Renderable description of one row on an Enhanced menu page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnhancedRow {
    pub row_rect: [i32; 4],
    pub label_rect: [i32; 4],
    pub value_rect: Option<[i32; 4]>,
    pub label: String,
    pub kind: EnhancedRowKind,
    pub enabled: bool,
}

/// Renderable description of a full Enhanced menu page (`640×480` layout).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnhancedPageView {
    pub title: String,
    pub rows: Vec<EnhancedRow>,
    pub cursor_rects: [[i32; 4]; 2],
}

/// Actions emitted by the Enhanced menu state machines.
#[derive(Debug, Clone, PartialEq)]
pub enum EnhancedAction {
    PlaySound(&'static str),
    UpdateVolumes { music: f32, sfx: f32, speech: f32 },
    ApplyGraphics { dynamic_lighting: bool, shadow_mask: u32, brightness: i32 },
    ApplyKq8rSettings { display_mode: DisplayMode, fps_limit: FpsLimit, smooth_animations: bool, smooth_join_ms: u32, widescreen_hud: bool, camera_style: CameraStyle, enhanced_1p_camera: bool },
    SetFirstPersonSensitivity(i32),
    SwitchScreen(MenuScreen),
    OpenVolumetricFog,
    SaveAndReturnToMain,
    Note(String),
}

fn apply_kq8r_action(kq8r: &Kq8rSettings) -> EnhancedAction {
    EnhancedAction::ApplyKq8rSettings {
        display_mode: kq8r.display_mode,
        fps_limit: kq8r.fps_limit,
        smooth_animations: kq8r.smooth_animations,
        smooth_join_ms: kq8r.smooth_join_ms,
        widescreen_hud: kq8r.widescreen_hud,
        camera_style: kq8r.camera_style,
        enhanced_1p_camera: kq8r.enhanced_1p_camera,
    }
}

fn apply_graphics_action(opts: &UserOptions) -> EnhancedAction {
    EnhancedAction::ApplyGraphics {
        dynamic_lighting: opts.dynamic_lighting,
        shadow_mask: opts.shadow_mask,
        brightness: opts.brightness,
    }
}

fn on_off<'a>(on: bool, texts: &'a SubmenuTexts) -> &'a str {
    if on { &texts.on } else { &texts.off }
}

fn yes_no<'a>(yes: bool, texts: &'a SubmenuTexts) -> &'a str {
    if yes { &texts.yes } else { &texts.no }
}

fn step_enabled(
    selected: usize,
    count: usize,
    delta: i32,
    is_enabled: impl Fn(usize) -> bool,
) -> Option<usize> {
    if delta == 0 || count == 0 {
        return None;
    }
    let step = if delta > 0 { 1isize } else { -1isize };
    let mut idx = selected as isize;
    for _ in 0..count {
        idx = (idx + step).rem_euclid(count as isize);
        let cand = idx as usize;
        if is_enabled(cand) {
            return Some(cand);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// 1. Enhanced Options screen (`MenuScreen::Options` in Enhanced mode)
// ---------------------------------------------------------------------------

pub const ENH_OPT_ROW_COUNT: usize = 10;

pub const ENH_OPT_ROW_RECTS: [[i32; 4]; ENH_OPT_ROW_COUNT] = [
    [40, 70, 600, 100],  // 0: Graphics
    [40, 105, 600, 135], // 1: Enhancements
    [40, 140, 600, 170], // 2: Keyboard
    [40, 185, 600, 215], // 3: Music Volume
    [40, 215, 600, 245], // 4: Sound Effects Volume
    [40, 245, 600, 275], // 5: Speech Volume
    [40, 280, 600, 310], // 6: Subtitles
    [40, 310, 600, 340], // 7: Help Getting Started
    [40, 355, 600, 385], // 8: Credits
    ENH_BACK_RECT,       // 9: Back to Main Menu
];

pub const ENH_OPT_SLIDER_RECTS: [(usize, [i32; 4]); 3] = [
    (3, [ENH_SLIDER_LEFT, 198, ENH_SLIDER_RIGHT, 208]),
    (4, [ENH_SLIDER_LEFT, 228, ENH_SLIDER_RIGHT, 238]),
    (5, [ENH_SLIDER_LEFT, 258, ENH_SLIDER_RIGHT, 268]),
];

/// State machine for the M7 Enhanced Options screen.
#[derive(Debug, Clone)]
pub struct EnhancedOptionsState {
    pub selected: usize,
    pub music_slider: i32,
    pub sfx_slider: i32,
    pub speech_slider: i32,
}

impl Default for EnhancedOptionsState {
    fn default() -> Self {
        Self::from_options(&UserOptions::default())
    }
}

impl EnhancedOptionsState {
    pub fn from_options(opts: &UserOptions) -> Self {
        EnhancedOptionsState {
            selected: 0,
            music_slider: volume_to_slider(opts.music_vol),
            sfx_slider: volume_to_slider(opts.sfx_vol),
            speech_slider: volume_to_slider(opts.speech_vol),
        }
    }

    pub fn reset_on_open(&mut self, opts: &UserOptions) {
        self.selected = 0;
        self.music_slider = volume_to_slider(opts.music_vol);
        self.sfx_slider = volume_to_slider(opts.sfx_vol);
        self.speech_slider = volume_to_slider(opts.speech_vol);
    }

    pub fn is_row_enabled(row: usize, opts: &UserOptions) -> bool {
        row < ENH_OPT_ROW_COUNT && !(row == 7 && opts.not_starting_help == 2)
    }

    pub fn move_selection(&mut self, delta: i32, opts: &UserOptions) -> Vec<EnhancedAction> {
        let Some(cand) = step_enabled(self.selected, ENH_OPT_ROW_COUNT, delta, |r| Self::is_row_enabled(r, opts)) else {
            return Vec::new();
        };
        self.selected = cand;
        vec![
            EnhancedAction::PlaySound("click.aud"),
            EnhancedAction::Note(format!("enhanced options cursor -> row {cand}")),
        ]
    }

    pub fn adjust_left_right(&mut self, delta: i32, opts: &mut UserOptions) -> Vec<EnhancedAction> {
        if delta == 0 {
            return Vec::new();
        }
        match self.selected {
            3..=5 => self.step_slider(self.selected, delta, opts),
            6 => self.toggle_subtitles(opts),
            7 => self.toggle_starting_help(opts),
            _ => Vec::new(),
        }
    }

    fn step_slider(&mut self, row: usize, delta: i32, opts: &mut UserOptions) -> Vec<EnhancedAction> {
        let val = match row {
            3 => {
                self.music_slider = step_slider_5(self.music_slider, delta);
                opts.music_vol = slider_to_volume(self.music_slider);
                self.music_slider
            }
            4 => {
                self.sfx_slider = step_slider_5(self.sfx_slider, delta);
                opts.sfx_vol = slider_to_volume(self.sfx_slider);
                self.sfx_slider
            }
            5 => {
                self.speech_slider = step_slider_5(self.speech_slider, delta);
                opts.speech_vol = slider_to_volume(self.speech_slider);
                self.speech_slider
            }
            _ => return Vec::new(),
        };
        vec![
            EnhancedAction::UpdateVolumes {
                music: opts.music_vol,
                sfx: opts.sfx_vol,
                speech: opts.speech_vol,
            },
            EnhancedAction::Note(format!(
                "enhanced options slider row {row} -> {val}% (vols m={:.2} s={:.2} v={:.2})",
                opts.music_vol, opts.sfx_vol, opts.speech_vol
            )),
        ]
    }

    pub fn set_slider_from_x(&mut self, row: usize, x: f32, opts: &mut UserOptions) -> Vec<EnhancedAction> {
        let val = slider_from_x(x);
        self.selected = row;
        match row {
            3 => {
                if self.music_slider == val {
                    return Vec::new();
                }
                self.music_slider = val;
                opts.music_vol = slider_to_volume(val);
            }
            4 => {
                if self.sfx_slider == val {
                    return Vec::new();
                }
                self.sfx_slider = val;
                opts.sfx_vol = slider_to_volume(val);
            }
            5 => {
                if self.speech_slider == val {
                    return Vec::new();
                }
                self.speech_slider = val;
                opts.speech_vol = slider_to_volume(val);
            }
            _ => return Vec::new(),
        }
        vec![
            EnhancedAction::UpdateVolumes {
                music: opts.music_vol,
                sfx: opts.sfx_vol,
                speech: opts.speech_vol,
            },
            EnhancedAction::Note(format!("enhanced options slider drag row {row} -> {val}%")),
        ]
    }

    fn toggle_subtitles(&self, opts: &mut UserOptions) -> Vec<EnhancedAction> {
        opts.captions = !opts.captions;
        vec![
            EnhancedAction::PlaySound("intrface.aud"),
            EnhancedAction::Note(format!(
                "enhanced options Subtitles -> {}",
                if opts.captions { "Yes" } else { "No" }
            )),
        ]
    }

    fn toggle_starting_help(&self, opts: &mut UserOptions) -> Vec<EnhancedAction> {
        if opts.not_starting_help == 2 {
            return Vec::new();
        }
        opts.not_starting_help = if opts.not_starting_help == 0 { 1 } else { 0 };
        vec![
            EnhancedAction::PlaySound("intrface.aud"),
            EnhancedAction::Note(format!(
                "enhanced options Starting Help -> {} (notStartingHelp={})",
                if opts.not_starting_help == 0 { "Yes" } else { "No" },
                opts.not_starting_help
            )),
        ]
    }

    pub fn activate(&mut self, opts: &mut UserOptions) -> Vec<EnhancedAction> {
        match self.selected {
            0 => vec![
                EnhancedAction::PlaySound("intrface.aud"),
                EnhancedAction::SwitchScreen(MenuScreen::Graphics),
            ],
            1 => vec![
                EnhancedAction::PlaySound("intrface.aud"),
                EnhancedAction::SwitchScreen(MenuScreen::Enhancements),
            ],
            2 => vec![
                EnhancedAction::PlaySound("intrface.aud"),
                EnhancedAction::SwitchScreen(MenuScreen::MoveKeys),
            ],
            6 => self.toggle_subtitles(opts),
            7 => self.toggle_starting_help(opts),
            8 => vec![
                EnhancedAction::PlaySound("intrface.aud"),
                EnhancedAction::SwitchScreen(MenuScreen::Credits),
            ],
            9 => vec![
                EnhancedAction::PlaySound("intrface.aud"),
                EnhancedAction::SaveAndReturnToMain,
            ],
            _ => Vec::new(),
        }
    }

    pub fn press_escape(&mut self) -> Vec<EnhancedAction> {
        vec![EnhancedAction::SaveAndReturnToMain]
    }

    /// Returns `(actions, Some(slider_row))` when a slider track was clicked.
    pub fn click_at(&mut self, pos: [f32; 2], opts: &mut UserOptions) -> (Vec<EnhancedAction>, Option<usize>) {
        for &(row, rect) in &ENH_OPT_SLIDER_RECTS {
            if point_in_rect(pos, rect) {
                return (self.set_slider_from_x(row, pos[0], opts), Some(row));
            }
        }
        for (row, &rect) in ENH_OPT_ROW_RECTS.iter().enumerate() {
            if point_in_rect(pos, rect) {
                if !Self::is_row_enabled(row, opts) {
                    return (Vec::new(), None);
                }
                self.selected = row;
                return (self.activate(opts), None);
            }
        }
        (Vec::new(), None)
    }

    pub fn view(&self, texts: &SubmenuTexts, opts: &UserOptions) -> EnhancedPageView {
        let link = |row: usize, label: String| EnhancedRow {
            row_rect: ENH_OPT_ROW_RECTS[row],
            label_rect: ENH_OPT_ROW_RECTS[row],
            value_rect: None,
            label,
            kind: EnhancedRowKind::Link,
            enabled: true,
        };
        let slider = |row: usize, label: String, val: i32| {
            let r = ENH_OPT_ROW_RECTS[row];
            let track = ENH_OPT_SLIDER_RECTS
                .iter()
                .find(|&&(id, _)| id == row)
                .map_or_else(|| slider_track_for_row(r), |&(_, t)| t);
            EnhancedRow {
                row_rect: r,
                label_rect: [40, r[1], 310, r[3]],
                value_rect: None,
                label,
                kind: EnhancedRowKind::Slider { value: val, track_rect: track },
                enabled: true,
            }
        };
        let value = |row: usize, label: String, val: String, enabled: bool| {
            let r = ENH_OPT_ROW_RECTS[row];
            EnhancedRow {
                row_rect: r,
                label_rect: [40, r[1], 310, r[3]],
                value_rect: Some([330, r[1], 600, r[3]]),
                label,
                kind: EnhancedRowKind::Value { value: val },
                enabled,
            }
        };
        let rows = vec![
            link(0, texts.opt_rows[0].clone()),
            link(1, "Enhancements".into()),
            link(2, "Controls".to_owned()),
            slider(3, texts.opt_rows[2].clone(), self.music_slider),
            slider(4, texts.opt_rows[3].clone(), self.sfx_slider),
            slider(5, texts.opt_rows[4].clone(), self.speech_slider),
            value(6, texts.opt_rows[5].clone(), yes_no(opts.captions, texts).to_string(), true),
            value(
                7,
                texts.opt_rows[6].clone(),
                yes_no(opts.not_starting_help == 0, texts).to_string(),
                Self::is_row_enabled(7, opts),
            ),
            link(8, texts.opt_rows[7].clone()),
            EnhancedRow {
                row_rect: ENH_OPT_ROW_RECTS[9],
                label_rect: ENH_OPT_ROW_RECTS[9],
                value_rect: None,
                label: texts.opt_rows[8].clone(),
                kind: EnhancedRowKind::Back,
                enabled: true,
            },
        ];
        EnhancedPageView {
            title: texts.options_title.clone(),
            rows,
            cursor_rects: cursor_rects_for_row(ENH_OPT_ROW_RECTS[self.selected.min(ENH_OPT_ROW_COUNT - 1)]),
        }
    }
}

// ---------------------------------------------------------------------------
// 2. Enhanced Graphics screen (`MenuScreen::Graphics` in Enhanced mode)
// ---------------------------------------------------------------------------

pub const GRA_FOG_ROW: usize = 10;
pub const ENH_GRA_ROW_COUNT: usize = 12;
pub const ENH_GRA_ROW_RECTS: [[i32; 4]; ENH_GRA_ROW_COUNT] = {
    let mut rows = [ENH_BACK_RECT; ENH_GRA_ROW_COUNT];
    let mut n = 0;
    while n < ENH_GRA_ROW_COUNT-1 {
        let top = 60 + 30*n as i32;
        rows[n] = [40,top,600,top+28];
        n += 1;
    }
    rows
};

pub const ENH_GRA_BRIGHTNESS_SLIDER_RECT: [i32; 4] = [ENH_SLIDER_LEFT, 309, ENH_SLIDER_RIGHT, 319];
const ENH_GRA_ALL_SHADOWS_MASK: u32 = 0x0F;

#[derive(Debug, Clone, Default)]
pub struct EnhancedGraphicsState {
    pub selected: usize,
    pub host: crate::resolution::Host,
    pub list: Option<DisplayList>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DisplayList {
    pub entries: Vec<(String,[u32;2])>,
    pub cursor: usize,
}

impl DisplayList {
    pub fn rect(&self, index: usize) -> [i32;4] {
        let y = 96 + index as i32 * 24;
        [325,y,596,y+24]
    }
    fn step(&mut self, delta: i32) {
        self.cursor = (self.cursor as i32 + delta).rem_euclid(self.entries.len() as i32) as usize;
    }
}

impl EnhancedGraphicsState {
    pub fn reset_on_open(&mut self) {
        self.selected = 0;
        self.list = None;
    }

    fn sizes(&self, settings: &Kq8rSettings) -> DisplayList {
        use crate::resolution::{choices,Ratio};
        let mode = settings.display_mode;
        let current = self.host.effective(mode,settings.resolution);
        let ratio = Ratio::nearest(current);
        let mut entries = Vec::new();
        let mut cursor = 0;
        if mode != DisplayMode::Borderless {
            for family in Ratio::ALL {
                let mut sizes = choices(self.host.native,&self.host.modes,mode,family);
                if family == ratio && !sizes.contains(&current) {
                    sizes.push(current);
                    sizes.sort_unstable();
                }
                if self.selected == 1 {
                    if let Some(&size) = sizes.iter().min_by_key(|p| p[1].abs_diff(current[1])) {
                        if ratio == family { cursor = entries.len(); }
                        entries.push((family.label().to_string(),size));
                    }
                } else if family == ratio {
                    for size in sizes {
                        if size == current { cursor = entries.len(); }
                        entries.push((format!("{} x {}",size[0],size[1]),size));
                    }
                }
            }
        }
        DisplayList { entries,cursor }
    }

    pub fn is_row_enabled(row: usize, kq8r: &Kq8rSettings) -> bool {
        if row == GRA_FOG_ROW {
            return kq8r.rt_mode != crate::kq8r_settings::RayTracingMode::Off
                && kq8r.atmospheric_fog == crate::kq8r_settings::AtmosphericFog::Enhanced
                && kq8r.height_fog;
        }
        if row >= ENH_GRA_ROW_COUNT {
            return false;
        }
        !(matches!(row, 1 | 2) && kq8r.display_mode == DisplayMode::Borderless)
    }

    pub fn move_selection(&mut self, delta: i32, kq8r: &Kq8rSettings) -> Vec<EnhancedAction> {
        if let Some(list) = &mut self.list {
            list.step(delta);
            return vec![EnhancedAction::PlaySound("click.aud")];
        }
        let Some(next) = step_enabled(self.selected, ENH_GRA_ROW_COUNT, delta, |r| {
            Self::is_row_enabled(r, kq8r)
        }) else {
            return Vec::new();
        };
        self.selected = next;
        vec![EnhancedAction::PlaySound("click.aud")]
    }

    fn choose(&mut self, settings: &mut Kq8rSettings) -> Vec<EnhancedAction> {
        let Some(list) = self.list.take() else { return vec![] };
        let (label, pixels) = &list.entries[list.cursor];
        settings.resolution = Some(*pixels);
        vec![
            EnhancedAction::PlaySound("intrface.aud"),
            EnhancedAction::Note(format!("Graphics chose {label} {pixels:?}")),
        ]
    }

    fn step_display_mode(&self, delta: i32, kq8r: &mut Kq8rSettings) -> Vec<EnhancedAction> {
        kq8r.display_mode = kq8r.display_mode.step(delta);
        vec![
            EnhancedAction::PlaySound("intrface.aud"),
            apply_kq8r_action(kq8r),
            EnhancedAction::Note(format!(
                "enhanced graphics Display Mode -> {}",
                kq8r.display_mode.label()
            )),
        ]
    }

    fn step_fps_limit(&self, delta: i32, kq8r: &mut Kq8rSettings) -> Vec<EnhancedAction> {
        kq8r.fps_limit = kq8r.fps_limit.step(delta);
        vec![
            EnhancedAction::PlaySound("intrface.aud"),
            apply_kq8r_action(kq8r),
            EnhancedAction::Note(format!(
                "enhanced graphics FPS Limit -> {}",
                kq8r.fps_limit.label()
            )),
        ]
    }

    fn toggle_dynamic_lights(&self, opts: &mut UserOptions) -> Vec<EnhancedAction> {
        opts.dynamic_lighting = !opts.dynamic_lighting;
        vec![
            EnhancedAction::PlaySound("intrface.aud"),
            apply_graphics_action(opts),
            EnhancedAction::Note(format!(
                "enhanced graphics Dynamic Lights -> {}",
                if opts.dynamic_lighting { "On" } else { "Off" }
            )),
        ]
    }

    fn toggle_shadows(&self, opts: &mut UserOptions) -> Vec<EnhancedAction> {
        let on = opts.shadow_mask & ENH_GRA_ALL_SHADOWS_MASK == 0;
        opts.shadow_mask = if on { ENH_GRA_ALL_SHADOWS_MASK } else { 0 };
        vec![
            EnhancedAction::PlaySound("intrface.aud"),
            apply_graphics_action(opts),
            EnhancedAction::Note(format!(
                "enhanced graphics Shadows -> {} (mask={})",
                if on { "On" } else { "Off" },
                opts.shadow_mask
            )),
        ]
    }

    pub fn adjust_left_right(
        &mut self,
        delta: i32,
        opts: &mut UserOptions,
        kq8r: &mut Kq8rSettings,
    ) -> Vec<EnhancedAction> {
        if delta == 0 {
            return Vec::new();
        }
        if let Some(list) = &mut self.list {
            list.step(delta);
            return vec![EnhancedAction::PlaySound("click.aud")];
        }
        match self.selected {
            0 => self.step_display_mode(delta, kq8r),
            1 | 2 => {
                let mut list = self.sizes(kq8r);
                if list.entries.is_empty() { return vec![]; }
                list.step(delta);
                self.list = Some(list);
                self.choose(kq8r)
            }
            4 => {
                kq8r.anti_aliasing = kq8r.anti_aliasing.step(delta);
                vec![
                    EnhancedAction::PlaySound("intrface.aud"),
                    EnhancedAction::Note(format!("Anti-aliasing {}",kq8r.anti_aliasing.label())),
                ]
            }
            5 => {
                kq8r.anisotropic = kq8r.anisotropic.step(delta);
                vec![
                    EnhancedAction::PlaySound("intrface.aud"),
                    EnhancedAction::Note(format!("Anisotropic {}",kq8r.anisotropic.label())),
                ]
            }
            3 => self.step_fps_limit(delta, kq8r),
            6 => self.toggle_dynamic_lights(opts),
            7 => self.toggle_shadows(opts),
            8 => {
                opts.brightness = step_slider_5(opts.brightness, delta);
                vec![
                    apply_graphics_action(opts),
                    EnhancedAction::Note(format!(
                        "enhanced graphics Brightness -> {} ({:.2})",
                        opts.brightness,
                        brightness_factor(opts.brightness)
                    )),
                ]
            }
            _ => Vec::new(),
        }
    }

    pub fn set_brightness_from_x(&mut self, x: f32, opts: &mut UserOptions) -> Vec<EnhancedAction> {
        self.selected = 8;
        let val = slider_from_x(x);
        if opts.brightness == val {
            return Vec::new();
        }
        opts.brightness = val;
        vec![
            apply_graphics_action(opts),
            EnhancedAction::Note(format!(
                "enhanced graphics Brightness drag -> {} ({:.2})",
                val,
                brightness_factor(val)
            )),
        ]
    }

    pub fn activate(&mut self, opts: &mut UserOptions, kq8r: &mut Kq8rSettings) -> Vec<EnhancedAction> {
        if self.list.is_some() { return self.choose(kq8r); }
        match self.selected {
            1 | 2 => {
                let list = self.sizes(kq8r);
                if list.entries.is_empty() { return vec![]; }
                let count = list.entries.len();
                self.list = Some(list);
                vec![
                    EnhancedAction::PlaySound("intrface.aud"),
                    EnhancedAction::Note(format!("Graphics list row {}, {count} options",self.selected)),
                ]
            }
            0 | 3..=7 => self.adjust_left_right(1,opts,kq8r),
            9 => vec![
                EnhancedAction::PlaySound("intrface.aud"),
                EnhancedAction::SwitchScreen(MenuScreen::RayTracing),
            ],
            GRA_FOG_ROW if Self::is_row_enabled(GRA_FOG_ROW, kq8r) => vec![
                EnhancedAction::PlaySound("intrface.aud"),
                EnhancedAction::OpenVolumetricFog,
            ],
            11 => vec![
                EnhancedAction::PlaySound("intrface.aud"),
                EnhancedAction::SwitchScreen(MenuScreen::Options),
            ],
            _ => Vec::new(),
        }
    }

    pub fn press_escape(&mut self) -> Vec<EnhancedAction> {
        if self.list.take().is_some() { return vec![]; }
        vec![EnhancedAction::SwitchScreen(MenuScreen::Options)]
    }

    /// Returns `(actions, brightness_drag_started)`.
    pub fn click_at(
        &mut self,
        pos: [f32; 2],
        opts: &mut UserOptions,
        kq8r: &mut Kq8rSettings,
    ) -> (Vec<EnhancedAction>, bool) {
        if let Some(list) = &mut self.list {
            if let Some(index) = (0..list.entries.len()).find(|&i| point_in_rect(pos,list.rect(i))) {
                list.cursor = index;
                return (self.choose(kq8r),false);
            }
            self.list = None;
            return (vec![],false);
        }
        if point_in_rect(pos, ENH_GRA_BRIGHTNESS_SLIDER_RECT) {
            return (self.set_brightness_from_x(pos[0], opts), true);
        }
        for (row, &rect) in ENH_GRA_ROW_RECTS.iter().enumerate() {
            if point_in_rect(pos, rect) {
                if !Self::is_row_enabled(row, kq8r) {
                    return (Vec::new(), false);
                }
                self.selected = row;
                return (self.activate(opts, kq8r), false);
            }
        }
        (Vec::new(), false)
    }

    pub fn view(&self, texts: &SubmenuTexts, opts: &UserOptions, kq8r: &Kq8rSettings) -> EnhancedPageView {
        let value = |row: usize, label: String, val: String| {
            let r = ENH_GRA_ROW_RECTS[row];
            EnhancedRow {
                row_rect: r,
                label_rect: [40, r[1], 310, r[3]],
                value_rect: Some([330, r[1], 600, r[3]]),
                label,
                kind: EnhancedRowKind::Value { value: val },
                enabled: true,
            }
        };
        let pixels = self.host.effective(kq8r.display_mode,kq8r.resolution);
        let mut rows = vec![
            value(0, "Display Mode".into(), kq8r.display_mode.label().to_string()),
            value(1, "Aspect Ratio".into(), crate::resolution::Ratio::nearest(pixels).label().into()),
            value(2, "Resolution".into(), format!("{} x {}",pixels[0],pixels[1])),
            value(3, "FPS Limit".into(), kq8r.fps_limit.label().to_string()),
            value(4, "Anti-Aliasing".into(), kq8r.anti_aliasing.label().into()),
            value(5, "Anisotropic Filtering".into(), kq8r.anisotropic.label()),
            value(6, texts.gra_rows[5].clone(), on_off(opts.dynamic_lighting, texts).to_string()),
            value(7, "Shadows".into(), on_off(opts.shadow_mask & ENH_GRA_ALL_SHADOWS_MASK != 0, texts).to_string()),
            {
                let r = ENH_GRA_ROW_RECTS[8];
                EnhancedRow {
                    row_rect: r,
                    label_rect: [40, r[1], 310, r[3]],
                    value_rect: None,
                    label: texts.gra_rows[10].clone(),
                    kind: EnhancedRowKind::Slider {
                        value: opts.brightness,
                        track_rect: ENH_GRA_BRIGHTNESS_SLIDER_RECT,
                    },
                    enabled: true,
                }
            },
            EnhancedRow {
                row_rect: ENH_GRA_ROW_RECTS[9],
                label_rect: ENH_GRA_ROW_RECTS[9],
                value_rect: None,
                label: "Ray Tracing".into(),
                kind: EnhancedRowKind::Link,
                enabled: true,
            },
            EnhancedRow {
                row_rect: ENH_GRA_ROW_RECTS[GRA_FOG_ROW],
                label_rect: ENH_GRA_ROW_RECTS[GRA_FOG_ROW],
                value_rect: None,
                label: "Volumetric Fog".into(),
                kind: EnhancedRowKind::Link,
                enabled: true,
            },
            EnhancedRow {
                row_rect: ENH_GRA_ROW_RECTS[11],
                label_rect: ENH_GRA_ROW_RECTS[11],
                value_rect: None,
                label: texts.gra_rows[11].clone(),
                kind: EnhancedRowKind::Back,
                enabled: true,
            },
        ];
        for (i, row) in rows.iter_mut().enumerate() {
            row.enabled = Self::is_row_enabled(i, kq8r);
        }
        EnhancedPageView {
            title: texts.graphics_title.clone(),
            rows,
            cursor_rects: cursor_rects_for_row(ENH_GRA_ROW_RECTS[self.selected.min(ENH_GRA_ROW_COUNT - 1)]),
        }
    }
}

// ---------------------------------------------------------------------------
// 3. Enhancements screen (`MenuScreen::Enhancements`, M7-only)
// ---------------------------------------------------------------------------

pub const ENH_PAGE_ROW_COUNT: usize = 10;
pub const ENH_BACK_ROW: usize = 9;

pub const ENH_PAGE_ROW_RECTS: [[i32; 4]; ENH_PAGE_ROW_COUNT] = [
    [40, 68, 600, 98],   // 0: Smooth Animations
    [40, 102, 600, 132], // 1: Smooth Join (slider; active when Smooth Animations is on)
    [40, 144, 600, 174], // 2: Widescreen HUD
    [40, 186, 600, 216], // 3: 3rd-Person Camera
    [40, 220, 600, 250], // 4: 1st-Person Camera
    [40, 262, 600, 292], // 5: Improved Shadows
    [40, 304, 600, 334], // 6: Atmospheric Fog
    [40, 338, 600, 368], // 7: Draw Distance (active when Atmospheric Fog is Enhanced)
    [40, 372, 600, 402], // 8: Height Fog (active when Atmospheric Fog is Enhanced)
    ENH_BACK_RECT,       // 9: Back to Options Menu
];

pub const ENH_JOIN_SLIDER_RECT: [i32; 4] = [ENH_SLIDER_LEFT, 112, ENH_SLIDER_RIGHT, 122];

/// State machine for the M7 Enhancements screen.
#[derive(Debug, Clone)]
pub struct EnhancementsState {
    pub selected: usize,
}

impl Default for EnhancementsState {
    fn default() -> Self {
        EnhancementsState { selected: 0 }
    }
}

impl EnhancementsState {
    pub fn reset_on_open(&mut self) {
        self.selected = 0;
    }

    pub fn is_row_enabled(row: usize, kq8r: &Kq8rSettings) -> bool {
        match row {
            0 | 2 | 3 | 4 | 5 | 6 | ENH_BACK_ROW => true,
            1 => kq8r.smooth_animations,
            7 | 8 => kq8r.atmospheric_fog == crate::kq8r_settings::AtmosphericFog::Enhanced,
            _ => false,
        }
    }

    pub fn move_selection(&mut self, delta: i32, kq8r: &Kq8rSettings) -> Vec<EnhancedAction> {
        let Some(cand) = step_enabled(self.selected, ENH_PAGE_ROW_COUNT, delta, |r| {
            Self::is_row_enabled(r, kq8r)
        }) else {
            return Vec::new();
        };
        self.selected = cand;
        vec![
            EnhancedAction::PlaySound("click.aud"),
            EnhancedAction::Note(format!("enhancements cursor -> row {cand}")),
        ]
    }

    fn toggle_smooth(&self, kq8r: &mut Kq8rSettings) -> Vec<EnhancedAction> {
        kq8r.smooth_animations = !kq8r.smooth_animations;
        vec![
            EnhancedAction::PlaySound("intrface.aud"),
            apply_kq8r_action(kq8r),
            EnhancedAction::Note(format!(
                "enhancements Smooth Animations -> {}",
                if kq8r.smooth_animations { "On" } else { "Off" }
            )),
        ]
    }

    fn step_join(&self, delta: i32, kq8r: &mut Kq8rSettings) -> Vec<EnhancedAction> {
        if !kq8r.smooth_animations {
            return Vec::new();
        }
        let next = step_slider_5(smooth_join_to_slider(kq8r.smooth_join_ms), delta);
        kq8r.smooth_join_ms = slider_to_smooth_join_ms(next);
        vec![
            apply_kq8r_action(kq8r),
            EnhancedAction::Note(format!(
                "enhancements Smooth Join -> {} ms ({:.2} s)",
                kq8r.smooth_join_ms,
                kq8r.smooth_join_ms as f32 / 1000.0
            )),
        ]
    }

    fn set_join_from_x(x: f32, kq8r: &mut Kq8rSettings) -> Vec<EnhancedAction> {
        let ms = slider_to_smooth_join_ms(slider_from_x(x));
        if kq8r.smooth_join_ms == ms {
            return Vec::new();
        }
        kq8r.smooth_join_ms = ms;
        vec![
            apply_kq8r_action(kq8r),
            EnhancedAction::Note(format!(
                "enhancements Smooth Join drag -> {} ms ({:.2} s)",
                ms,
                ms as f32 / 1000.0
            )),
        ]
    }

    pub fn set_slider_from_x(&mut self, row: usize, x: f32, kq8r: &mut Kq8rSettings) -> Vec<EnhancedAction> {
        if !Self::is_row_enabled(row, kq8r) {
            return Vec::new();
        }
        self.selected = row;
        match row {
            1 => Self::set_join_from_x(x, kq8r),
            _ => Vec::new(),
        }
    }

    fn step_shadows(&self, delta: i32, kq8r: &mut Kq8rSettings) -> Vec<EnhancedAction> {
        kq8r.improved_shadows = kq8r.improved_shadows.step(delta);
        vec![
            EnhancedAction::PlaySound("intrface.aud"),
            EnhancedAction::Note(format!("enhancements Improved Shadows -> {}", kq8r.improved_shadows.label())),
        ]
    }

    fn step_atmospheric_fog(&self, delta: i32, kq8r: &mut Kq8rSettings) -> Vec<EnhancedAction> {
        kq8r.atmospheric_fog = kq8r.atmospheric_fog.step(delta);
        vec![
            EnhancedAction::PlaySound("intrface.aud"),
            EnhancedAction::Note(format!("enhancements Atmospheric Fog -> {}", kq8r.atmospheric_fog.label())),
        ]
    }

    fn step_draw_distance(&self, delta: i32, kq8r: &mut Kq8rSettings) -> Vec<EnhancedAction> {
        if kq8r.atmospheric_fog != crate::kq8r_settings::AtmosphericFog::Enhanced {
            return Vec::new();
        }
        kq8r.draw_distance = kq8r.draw_distance.step(delta);
        vec![
            EnhancedAction::PlaySound("intrface.aud"),
            EnhancedAction::Note(format!("enhancements Draw Distance -> {}", kq8r.draw_distance.label())),
        ]
    }

    fn toggle_height_fog(&self, kq8r: &mut Kq8rSettings) -> Vec<EnhancedAction> {
        if kq8r.atmospheric_fog != crate::kq8r_settings::AtmosphericFog::Enhanced {
            return Vec::new();
        }
        kq8r.height_fog = !kq8r.height_fog;
        vec![
            EnhancedAction::PlaySound("intrface.aud"),
            EnhancedAction::Note(format!(
                "enhancements Height Fog -> {}",
                if kq8r.height_fog { "On" } else { "Off" }
            )),
        ]
    }

    fn toggle_widescreen_hud(&self, kq8r: &mut Kq8rSettings) -> Vec<EnhancedAction> {
        kq8r.widescreen_hud = !kq8r.widescreen_hud;
        vec![
            EnhancedAction::PlaySound("intrface.aud"),
            apply_kq8r_action(kq8r),
            EnhancedAction::Note(format!(
                "enhancements Widescreen HUD -> {}",
                if kq8r.widescreen_hud { "On" } else { "Off" }
            )),
        ]
    }

    fn step_camera(&self, delta: i32, kq8r: &mut Kq8rSettings) -> Vec<EnhancedAction> {
        kq8r.camera_style = kq8r.camera_style.step(delta);
        vec![
            EnhancedAction::PlaySound("intrface.aud"),
            apply_kq8r_action(kq8r),
            EnhancedAction::Note(format!(
                "enhancements 3rd-Person Camera -> {}",
                kq8r.camera_style
            )),
        ]
    }

    fn toggle_enhanced_1p_camera(&self, kq8r: &mut Kq8rSettings) -> Vec<EnhancedAction> {
        kq8r.enhanced_1p_camera = !kq8r.enhanced_1p_camera;
        vec![
            EnhancedAction::PlaySound("intrface.aud"),
            apply_kq8r_action(kq8r),
            EnhancedAction::Note(format!(
                "enhancements 1st-Person Camera -> {}",
                if kq8r.enhanced_1p_camera { "On" } else { "Off" }
            )),
        ]
    }

    pub fn adjust_left_right(&mut self, delta: i32, kq8r: &mut Kq8rSettings) -> Vec<EnhancedAction> {
        if delta == 0 {
            return Vec::new();
        }
        match self.selected {
            0 => self.toggle_smooth(kq8r),
            1 => self.step_join(delta, kq8r),
            2 => self.toggle_widescreen_hud(kq8r),
            3 => self.step_camera(delta, kq8r),
            4 => self.toggle_enhanced_1p_camera(kq8r),
            5 => self.step_shadows(delta, kq8r),
            6 => self.step_atmospheric_fog(delta, kq8r),
            7 => self.step_draw_distance(delta, kq8r),
            8 => self.toggle_height_fog(kq8r),
            _ => Vec::new(),
        }
    }

    pub fn activate(&mut self, kq8r: &mut Kq8rSettings) -> Vec<EnhancedAction> {
        match self.selected {
            0 => self.toggle_smooth(kq8r),
            2 => self.toggle_widescreen_hud(kq8r),
            3 => self.step_camera(1, kq8r),
            4 => self.toggle_enhanced_1p_camera(kq8r),
            5 => self.step_shadows(1, kq8r),
            6 => self.step_atmospheric_fog(1, kq8r),
            7 => self.step_draw_distance(1, kq8r),
            8 => self.toggle_height_fog(kq8r),
            ENH_BACK_ROW => vec![
                EnhancedAction::PlaySound("intrface.aud"),
                EnhancedAction::SwitchScreen(MenuScreen::Options),
            ],
            _ => Vec::new(),
        }
    }

    pub fn press_escape(&mut self) -> Vec<EnhancedAction> {
        vec![EnhancedAction::SwitchScreen(MenuScreen::Options)]
    }

    /// Returns the actions and the row whose slider was grabbed, if any.
    pub fn click_at(&mut self, pos: [f32; 2], kq8r: &mut Kq8rSettings) -> (Vec<EnhancedAction>, Option<usize>) {
        for (row, track) in [(1, ENH_JOIN_SLIDER_RECT)] {
            if point_in_rect(pos, track) {
                if !Self::is_row_enabled(row, kq8r) {
                    return (Vec::new(), None);
                }
                return (self.set_slider_from_x(row, pos[0], kq8r), Some(row));
            }
        }
        for (row, &rect) in ENH_PAGE_ROW_RECTS.iter().enumerate() {
            if point_in_rect(pos, rect) {
                if !Self::is_row_enabled(row, kq8r) {
                    return (Vec::new(), None);
                }
                self.selected = row;
                return (self.activate(kq8r), None);
            }
        }
        (Vec::new(), None)
    }

    pub fn view(&self, texts: &SubmenuTexts, kq8r: &Kq8rSettings) -> EnhancedPageView {
        let value = |row: usize, label: &str, val: String, enabled: bool| {
            let r = ENH_PAGE_ROW_RECTS[row];
            EnhancedRow {
                row_rect: r,
                label_rect: [40, r[1], 310, r[3]],
                value_rect: Some([330, r[1], 600, r[3]]),
                label: label.to_string(),
                kind: EnhancedRowKind::Value { value: val },
                enabled,
            }
        };
        let slider = |row: usize, label: &str, value, track_rect| {
            let r = ENH_PAGE_ROW_RECTS[row];
            EnhancedRow {
                row_rect: r,
                label_rect: [40, r[1], 310, r[3]],
                value_rect: None,
                label: label.to_string(),
                kind: EnhancedRowKind::Slider { value, track_rect },
                enabled: Self::is_row_enabled(row, kq8r),
            }
        };
        let fog_enhanced = kq8r.atmospheric_fog == crate::kq8r_settings::AtmosphericFog::Enhanced;
        let rows = vec![
            value(0, "Smooth Animations", on_off(kq8r.smooth_animations, texts).to_string(), true),
            slider(1, "Smooth Join", smooth_join_to_slider(kq8r.smooth_join_ms), ENH_JOIN_SLIDER_RECT),
            value(2, "Widescreen HUD", on_off(kq8r.widescreen_hud, texts).to_string(), true),
            value(3, "3rd-Person Camera", kq8r.camera_style.to_string(), true),
            value(4, "1st-Person Camera", on_off(kq8r.enhanced_1p_camera, texts).to_string(), true),
            value(5, "Improved Shadows", kq8r.improved_shadows.label().into(), true),
            value(6, "Atmospheric Fog", kq8r.atmospheric_fog.label().into(), true),
            value(7, "Draw Distance", kq8r.draw_distance.label().into(), fog_enhanced),
            value(8, "Height Fog", on_off(kq8r.height_fog, texts).to_string(), fog_enhanced),
            EnhancedRow {
                row_rect: ENH_PAGE_ROW_RECTS[ENH_BACK_ROW],
                label_rect: ENH_PAGE_ROW_RECTS[ENH_BACK_ROW],
                value_rect: None,
                label: texts.back_to_options.clone(),
                kind: EnhancedRowKind::Back,
                enabled: true,
            },
        ];
        EnhancedPageView {
            title: "Enhancements".into(),
            rows,
            cursor_rects: cursor_rects_for_row(ENH_PAGE_ROW_RECTS[self.selected.min(ENH_PAGE_ROW_COUNT - 1)]),
        }
    }
}

// ---------------------------------------------------------------------------
// 4. Ray Tracing screen (`MenuScreen::RayTracing`, under Options -> Graphics)
// ---------------------------------------------------------------------------

pub const RT_BACK_ROW: usize = 13;
pub const RT_ROW_COUNT: usize = RT_BACK_ROW + 1;
pub const FOG_BACK_ROW: usize = 6;

pub const RT_ROW_RECTS: [[i32; 4]; RT_ROW_COUNT] = {
    let mut rows = [ENH_BACK_RECT; RT_ROW_COUNT];
    let mut n = 0;
    while n < RT_ROW_COUNT - 1 {
        let top = 57 + 26 * n as i32;
        rows[n] = [40, top, 600, top + 25];
        n += 1;
    }
    rows
};

#[derive(Debug, Clone, Default)]
pub struct RayTracingState {
    pub selected: usize,
    pub fog_page: bool,
}

impl RayTracingState {
    pub fn reset_on_open(&mut self) {
        *self = Self::default();
    }

    pub fn row_rects(&self) -> &'static [[i32; 4]] {
        if self.fog_page {
            &[
                [40, 80, 600, 112],
                [40, 125, 600, 157],
                [40, 170, 600, 202],
                [40, 215, 600, 247],
                [40, 260, 600, 292],
                [40, 305, 600, 337],
                ENH_BACK_RECT,
            ]
        } else {
            &RT_ROW_RECTS
        }
    }

    pub fn is_row_enabled(row: usize, kq8r: &Kq8rSettings) -> bool {
        use crate::kq8r_settings::{RayTracingFill, RayTracingMode};
        let bounce = kq8r.rt_mode == RayTracingMode::Bounce;
        match row {
            0 | RT_BACK_ROW => true,
            1..=4 | 7 | 9 | 10 => bounce,
            5 | 6 => bounce && kq8r.rt_local_lights,
            8 => bounce && kq8r.rt_shadow_fill != RayTracingFill::Off,
            11 => bounce && kq8r.rt_metal_highlights,
            12 => kq8r.rt_mode != RayTracingMode::Off,
            _ => false,
        }
    }

    fn enabled(&self, row: usize, kq8r: &Kq8rSettings) -> bool {
        use crate::kq8r_settings::{FogQuality, RayTracingMode};
        if !self.fog_page {
            return Self::is_row_enabled(row, kq8r);
        }
        let available = EnhancedGraphicsState::is_row_enabled(GRA_FOG_ROW, kq8r);
        let active = available && kq8r.rt_fog != FogQuality::Off;
        match row {
            0 => available,
            1..=3 => active,
            4 => active && kq8r.rt_mode == RayTracingMode::Bounce && kq8r.rt_local_lights,
            5 => active && kq8r.rt_fog_ground,
            FOG_BACK_ROW => true,
            _ => false,
        }
    }

    pub fn move_selection(&mut self, delta: i32, kq8r: &Kq8rSettings) -> Vec<EnhancedAction> {
        if let Some(next) = step_enabled(self.selected, self.row_rects().len(), delta, |r| self.enabled(r, kq8r)) {
            self.selected = next;
        }
        vec![EnhancedAction::PlaySound("click.aud")]
    }

    pub fn adjust_left_right(&mut self, delta: i32, kq8r: &mut Kq8rSettings) -> Vec<EnhancedAction> {
        if delta == 0 || !self.enabled(self.selected, kq8r) {
            return Vec::new();
        }
        let note = match (self.fog_page, self.selected) {
            (false, 0) => {
                kq8r.rt_mode = kq8r.rt_mode.step(delta);
                format!("ray tracing Mode -> {}", kq8r.rt_mode.label())
            }
            (false, 1) => {
                kq8r.rt_bounces = crate::kq8r_settings::step_rt_bounces(kq8r.rt_bounces, delta);
                format!("ray tracing Bounces -> {}", kq8r.rt_bounces)
            }
            (false, 2) => {
                kq8r.rt_material = kq8r.rt_material.step(delta);
                format!("ray tracing Bounce Material -> {}", kq8r.rt_material.label())
            }
            (false, 3) => {
                kq8r.rt_indirect_filter = !kq8r.rt_indirect_filter;
                format!(
                    "ray tracing Indirect Filter -> {}",
                    if kq8r.rt_indirect_filter { "4 rays + 5x5" } else { "8 rays" }
                )
            }
            (false, 4) => {
                kq8r.rt_local_lights = !kq8r.rt_local_lights;
                format!(
                    "ray tracing Local Lights -> {}",
                    if kq8r.rt_local_lights { "On" } else { "Off" }
                )
            }
            (false, 5) => {
                kq8r.rt_light_reach = kq8r.rt_light_reach.step(delta);
                format!(
                    "ray tracing Local Light Reach -> {}",
                    kq8r.rt_light_reach.label()
                )
            }
            (false, 6) => {
                kq8r.rt_light_power = kq8r.rt_light_power.step(delta);
                format!(
                    "ray tracing Local Light Power -> {}",
                    kq8r.rt_light_power.label()
                )
            }
            (false, 7) => {
                kq8r.rt_shadow_fill = kq8r.rt_shadow_fill.step(delta);
                format!("ray tracing Shadow Fill -> {}", kq8r.rt_shadow_fill.label())
            }
            (false, 8) => {
                kq8r.rt_shadow_fill_level = kq8r.rt_shadow_fill_level.step(delta);
                format!(
                    "ray tracing Shadow Fill Level -> {}",
                    kq8r.rt_shadow_fill_level.label()
                )
            }
            (false, 9) => {
                kq8r.rt_water_reflections = !kq8r.rt_water_reflections;
                format!(
                    "ray tracing Water Reflections -> {}",
                    if kq8r.rt_water_reflections { "On" } else { "Off" }
                )
            }
            (false, 10) => {
                kq8r.rt_metal_highlights = !kq8r.rt_metal_highlights;
                format!(
                    "ray tracing Metal Highlights -> {}",
                    if kq8r.rt_metal_highlights { "On" } else { "Off" }
                )
            }
            (false, 11) => {
                kq8r.rt_plate_scales = !kq8r.rt_plate_scales;
                format!(
                    "ray tracing Plate Armour Scales -> {}",
                    if kq8r.rt_plate_scales { "On" } else { "Off" }
                )
            }
            (false, 12) => {
                kq8r.rt_stats_overlay = !kq8r.rt_stats_overlay;
                format!(
                    "ray tracing Stats Overlay -> {}",
                    if kq8r.rt_stats_overlay { "On" } else { "Off" }
                )
            }
            (true, 0) => {
                kq8r.rt_fog = kq8r.rt_fog.step(delta);
                format!("ray tracing Volumetric Fog -> {}", kq8r.rt_fog.label())
            }
            (true, 1) => {
                let step = i32::from(kq8r.rt_fog_density) / 25 - 1;
                kq8r.rt_fog_density = (1 + (step + delta.signum()).rem_euclid(8)) as u16 * 25;
                format!("ray tracing Fog Density -> {}%", kq8r.rt_fog_density)
            }
            (true, 2) => {
                kq8r.rt_fog_ground = !kq8r.rt_fog_ground;
                format!("ray tracing Ground Mist -> {}", kq8r.rt_fog_ground)
            }
            (true, 3) => {
                kq8r.rt_fog_sun = !kq8r.rt_fog_sun;
                format!("ray tracing Fog Sunlight -> {}", kq8r.rt_fog_sun)
            }
            (true, 4) => {
                kq8r.rt_fog_local = !kq8r.rt_fog_local;
                format!("ray tracing Fog Local Lights -> {}", kq8r.rt_fog_local)
            }
            (true, 5) => {
                kq8r.rt_fog_interactive = !kq8r.rt_fog_interactive;
                format!("ray tracing Interactive Mist -> {}", kq8r.rt_fog_interactive)
            }
            _ => return Vec::new(),
        };
        vec![
            EnhancedAction::PlaySound("intrface.aud"),
            apply_kq8r_action(kq8r),
            EnhancedAction::Note(note),
        ]
    }

    pub fn activate(&mut self, kq8r: &mut Kq8rSettings) -> Vec<EnhancedAction> {
        if self.fog_page && self.selected == FOG_BACK_ROW {
            return self.press_escape();
        }
        if self.selected == RT_BACK_ROW {
            return vec![
                EnhancedAction::PlaySound("intrface.aud"),
                EnhancedAction::SwitchScreen(MenuScreen::Graphics),
            ];
        }
        self.adjust_left_right(1, kq8r)
    }

    pub fn press_escape(&mut self) -> Vec<EnhancedAction> {
        vec![EnhancedAction::SwitchScreen(MenuScreen::Graphics)]
    }

    pub fn click_at(&mut self, pos: [f32; 2], kq8r: &mut Kq8rSettings) -> Vec<EnhancedAction> {
        for (row, &rect) in self.row_rects().iter().enumerate() {
            if point_in_rect(pos, rect) {
                if !self.enabled(row, kq8r) {
                    return Vec::new();
                }
                self.selected = row;
                return self.activate(kq8r);
            }
        }
        Vec::new()
    }

    pub fn view(&self, texts: &SubmenuTexts, kq8r: &Kq8rSettings) -> EnhancedPageView {
        let value = |row: usize, label: &str, val: String| {
            let r = self.row_rects()[row];
            EnhancedRow {
                row_rect: r,
                label_rect: [40, r[1], 310, r[3]],
                value_rect: Some([330, r[1], 600, r[3]]),
                label: label.to_string(),
                kind: EnhancedRowKind::Value { value: val },
                enabled: self.enabled(row, kq8r),
            }
        };
        let back = EnhancedRow {
            row_rect: ENH_BACK_RECT,
            label_rect: ENH_BACK_RECT,
            value_rect: None,
            label: "Back to Graphics".into(),
            kind: EnhancedRowKind::Back,
            enabled: true,
        };
        if self.fog_page {
            return EnhancedPageView {
                title: "Volumetric Fog".into(),
                rows: vec![
                    value(0, "Quality", kq8r.rt_fog.label().into()),
                    value(1, "Density", format!("{}%", kq8r.rt_fog_density)),
                    value(2, "Ground Mist", on_off(kq8r.rt_fog_ground, texts).into()),
                    value(3, "Fog Sunlight", on_off(kq8r.rt_fog_sun, texts).into()),
                    value(4, "Fog Local Lights", on_off(kq8r.rt_fog_local, texts).into()),
                    value(5, "Interactive Mist", on_off(kq8r.rt_fog_interactive, texts).into()),
                    back,
                ],
                cursor_rects: cursor_rects_for_row(self.row_rects()[self.selected.min(FOG_BACK_ROW)]),
            };
        }
        let rows = vec![
            value(0, "Ray Tracing", kq8r.rt_mode.label().into()),
            value(1, "Bounces", kq8r.rt_bounces.to_string()),
            value(2, "Bounce Material", kq8r.rt_material.label().into()),
            value(
                3,
                "Indirect Filter",
                if kq8r.rt_indirect_filter { "4 rays + 5x5" } else { "8 rays" }.into(),
            ),
            value(4, "Local Lights", on_off(kq8r.rt_local_lights, texts).into()),
            value(5, "Local Light Reach", kq8r.rt_light_reach.label().into()),
            value(6, "Local Light Power", kq8r.rt_light_power.label().into()),
            value(7, "Shadow Fill", kq8r.rt_shadow_fill.label().into()),
            value(8, "Shadow Fill Level", kq8r.rt_shadow_fill_level.label().into()),
            value(9, "Water Reflections", on_off(kq8r.rt_water_reflections, texts).into()),
            value(10, "Metal Highlights", on_off(kq8r.rt_metal_highlights, texts).into()),
            value(11, "Plate Armour Scales", on_off(kq8r.rt_plate_scales, texts).into()),
            value(12, "Stats Overlay", on_off(kq8r.rt_stats_overlay, texts).into()),
            back,
        ];
        EnhancedPageView {
            title: "Ray Tracing".into(),
            rows,
            cursor_rects: cursor_rects_for_row(RT_ROW_RECTS[self.selected.min(RT_ROW_COUNT - 1)]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enhanced_options_skips_locked_help_handles_sliders_and_saves_on_escape() {
        let mut opts = UserOptions {
            not_starting_help: 2,
            ..UserOptions::default()
        };
        let mut st = EnhancedOptionsState::from_options(&opts);
        st.selected = 6;
        st.move_selection(1, &opts);
        assert_eq!(st.selected, 8, "row 7 (Starting Help) must be skipped when locked");
        st.move_selection(-1, &opts);
        assert_eq!(st.selected, 6);

        // Slider step and drag.
        st.selected = 3;
        let acts = st.adjust_left_right(-1, &mut opts);
        assert!(acts.iter().any(|a| matches!(a, EnhancedAction::UpdateVolumes { music, .. } if (*music - 0.95).abs() < 0.001)));
        let (drag_acts, drag_row) = st.click_at([430.0, 233.0], &mut opts);
        assert_eq!(drag_row, Some(4));
        assert!(drag_acts.iter().any(|a| matches!(a, EnhancedAction::UpdateVolumes { sfx, .. } if (*sfx - 0.50).abs() < 0.001)));

        // Sub-page navigation & Escape.
        st.selected = 1;
        assert!(st.activate(&mut opts).contains(&EnhancedAction::SwitchScreen(MenuScreen::Enhancements)));
        assert!(st.press_escape().contains(&EnhancedAction::SaveAndReturnToMain));

        let view = st.view(&SubmenuTexts::default(), &opts);
        assert_eq!(view.rows.len(), ENH_OPT_ROW_COUNT);
        assert_eq!(view.rows[1].label, "Enhancements");
        assert!(!view.rows[7].enabled);
    }

    #[test]
    fn enhanced_graphics_cycles_display_mode_toggles_lighting_and_shadows_and_brightness() {
        let mut opts = UserOptions::default();
        let mut kq8r = Kq8rSettings::default();
        let mut st = EnhancedGraphicsState::default();

        // Cycle Display Mode forward: Windowed -> Borderless -> Fullscreen -> Windowed
        let a1 = st.activate(&mut opts, &mut kq8r);
        assert_eq!(kq8r.display_mode, DisplayMode::Borderless);
        assert!(a1.contains(&EnhancedAction::ApplyKq8rSettings {
            display_mode: DisplayMode::Borderless,
            fps_limit: FpsLimit::Unlimited,
            smooth_animations: false,
            smooth_join_ms: 150,
            widescreen_hud: false,
            camera_style: CameraStyle::Original,
            enhanced_1p_camera: false,
        }));
        st.adjust_left_right(1, &mut opts, &mut kq8r);
        assert_eq!(kq8r.display_mode, DisplayMode::Fullscreen);
        st.adjust_left_right(1, &mut opts, &mut kq8r);
        assert_eq!(kq8r.display_mode, DisplayMode::Windowed);
        st.adjust_left_right(-1, &mut opts, &mut kq8r);
        assert_eq!(kq8r.display_mode, DisplayMode::Fullscreen);

        // Cycle FPS Limit forward/backward.
        st.selected = 3;
        let af = st.activate(&mut opts, &mut kq8r);
        assert_eq!(kq8r.fps_limit, FpsLimit::Cap15);
        assert!(af.contains(&EnhancedAction::ApplyKq8rSettings {
            display_mode: DisplayMode::Fullscreen,
            fps_limit: FpsLimit::Cap15,
            smooth_animations: false,
            smooth_join_ms: 150,
            widescreen_hud: false,
            camera_style: CameraStyle::Original,
            enhanced_1p_camera: false,
        }));
        st.adjust_left_right(1, &mut opts, &mut kq8r);
        assert_eq!(kq8r.fps_limit, FpsLimit::Cap30);
        st.adjust_left_right(-1, &mut opts, &mut kq8r);
        assert_eq!(kq8r.fps_limit, FpsLimit::Cap15);

        // Dynamic Lighting & global Shadows toggle (controls all 4 shadow bits together).
        st.selected = 6;
        st.activate(&mut opts, &mut kq8r);
        assert!(!opts.dynamic_lighting);
        st.selected = 7;
        st.activate(&mut opts, &mut kq8r);
        assert_eq!(opts.shadow_mask, 0);
        st.activate(&mut opts, &mut kq8r);
        assert_eq!(opts.shadow_mask, 0x0F);
        // Partial legacy mask shows On and toggles cleanly to 0, then 0x0F.
        opts.shadow_mask = 0x05;
        assert_eq!(
            st.view(&SubmenuTexts::default(), &opts, &kq8r).rows[7].kind,
            EnhancedRowKind::Value { value: "On".into() }
        );
        st.adjust_left_right(-1, &mut opts, &mut kq8r);
        assert_eq!(opts.shadow_mask, 0);

        // Brightness slider drag.
        let (drag_acts, dragging) = st.click_at([430.0, 314.0], &mut opts, &mut kq8r);
        assert!(dragging);
        assert!(drag_acts.is_empty(), "50% -> 50% produces no redundant action");
        let (_, dragging) = st.click_at([529.0, 314.0], &mut opts, &mut kq8r);
        assert!(dragging);
        assert_eq!(opts.brightness, 100);

        assert!(st.press_escape().contains(&EnhancedAction::SwitchScreen(MenuScreen::Options)));

        let view = st.view(&SubmenuTexts::default(), &opts, &kq8r);
        assert_eq!(view.rows.len(), ENH_GRA_ROW_COUNT);
        assert_eq!(view.rows[0].label, "Display Mode");
        assert_eq!(view.rows[3].label, "FPS Limit");
        assert_eq!(view.rows[7].label, "Shadows");
        assert_eq!(view.rows[9].label, "Ray Tracing");
        assert_eq!(view.rows[GRA_FOG_ROW].label, "Volumetric Fog");
        assert_eq!(view.rows[11].kind, EnhancedRowKind::Back);
        st.selected = 9;
        assert!(st.activate(&mut opts, &mut kq8r).contains(&EnhancedAction::SwitchScreen(MenuScreen::RayTracing)));
    }

    #[test]
    fn ray_tracing_fog_controls_gate_apply_and_persist() {
        use crate::kq8r_settings::{AtmosphericFog, FogQuality, RayTracingMode};
        let mut settings = Kq8rSettings::default();
        let mut menu = RayTracingState::default();
        let texts = SubmenuTexts::default();
        let click = |menu: &mut RayTracingState, settings: &mut Kq8rSettings, row: usize| {
            let rect = menu.row_rects()[row];
            menu.click_at([45.0, rect[1] as f32 + 5.0], settings)
        };

        let mut graphics = EnhancedGraphicsState::default();
        let mut opts = UserOptions::default();
        let rect = ENH_GRA_ROW_RECTS[GRA_FOG_ROW];
        let mut open = |settings: &mut Kq8rSettings| {
            graphics.click_at([45., rect[1] as f32 + 5.], &mut opts, settings).0
        };
        assert!(open(&mut settings).is_empty());
        settings.rt_mode = RayTracingMode::DirectSun;
        settings.atmospheric_fog = AtmosphericFog::Original;
        assert!(open(&mut settings).is_empty());
        settings.atmospheric_fog = AtmosphericFog::Enhanced;
        settings.height_fog = false;
        assert!(open(&mut settings).is_empty());
        settings.height_fog = true;
        assert!(open(&mut settings).contains(&EnhancedAction::OpenVolumetricFog));
        assert!(menu.view(&texts, &settings).rows.iter().all(|r| r.label != "Volumetric Fog"));
        menu.fog_page = true;
        assert_eq!(menu.view(&texts, &settings).title, "Volumetric Fog");
        assert_eq!(menu.view(&texts, &settings).rows[5].label, "Interactive Mist");
        assert!(click(&mut menu, &mut settings, 5).is_empty());
        menu.move_selection(1, &settings);
        assert_eq!(menu.selected, FOG_BACK_ROW);
        menu.move_selection(1, &settings);
        assert_eq!(menu.selected, 0);
        for quality in [FogQuality::Medium, FogQuality::High, FogQuality::Ultra, FogQuality::Off] {
            assert!(menu.activate(&mut settings).contains(&apply_kq8r_action(&settings)));
            assert_eq!(settings.rt_fog, quality);
        }
        menu.activate(&mut settings);
        menu.move_selection(1, &settings);
        for density in [125, 150, 175, 200, 25, 50, 75, 100] {
            menu.activate(&mut settings);
            assert_eq!(settings.rt_fog_density, density);
        }
        menu.adjust_left_right(-1, &mut settings);
        assert_eq!(settings.rt_fog_density, 75);
        assert!(click(&mut menu, &mut settings, 5).contains(&apply_kq8r_action(&settings)));
        assert!(settings.rt_fog_interactive);
        click(&mut menu, &mut settings, 2);
        click(&mut menu, &mut settings, 3);
        assert!(!settings.rt_fog_ground && !settings.rt_fog_sun);
        assert!(click(&mut menu, &mut settings, 5).is_empty());
        assert!(settings.rt_fog_interactive);
        assert!(click(&mut menu, &mut settings, 4).is_empty());
        settings.rt_mode = RayTracingMode::Bounce;
        settings.rt_local_lights = false;
        assert!(click(&mut menu, &mut settings, 4).is_empty());
        settings.rt_local_lights = true;
        click(&mut menu, &mut settings, 4);
        assert!(!settings.rt_fog_local);
        assert_eq!(Kq8rSettings::parse(settings.format().as_bytes()), settings);

        assert_eq!(menu.view(&texts, &settings).rows[FOG_BACK_ROW].label, "Back to Graphics");
        assert!(click(&mut menu, &mut settings, FOG_BACK_ROW)
            .contains(&EnhancedAction::SwitchScreen(MenuScreen::Graphics)));
        assert!(menu.press_escape().contains(&EnhancedAction::SwitchScreen(MenuScreen::Graphics)));
    }

    #[test]
    fn ray_tracing_submenu_gates_dependent_rows_steps_all_options_and_persists() {
        use crate::kq8r_settings::{
            RayTracingFill, RayTracingFillLevel, RayTracingLightPower, RayTracingLightReach,
            RayTracingMaterial, RayTracingMode,
        };
        let mut kq8r = Kq8rSettings::default();
        let mut st = RayTracingState::default();
        let texts = SubmenuTexts::default();

        // Off by default: only row 0 and Back are enabled.
        assert_eq!(kq8r.rt_mode, RayTracingMode::Off);
        assert!(RayTracingState::is_row_enabled(0, &kq8r));
        for r in 1..RT_BACK_ROW {
            assert!(!RayTracingState::is_row_enabled(r, &kq8r), "row {r} should be disabled when Off");
        }
        st.move_selection(1, &kq8r);
        assert_eq!(st.selected, RT_BACK_ROW);
        assert!(st.activate(&mut kq8r).contains(&EnhancedAction::SwitchScreen(MenuScreen::Graphics)));
        assert!(st.press_escape().contains(&EnhancedAction::SwitchScreen(MenuScreen::Graphics)));

        // Direct Sun enables Stats Overlay (row 12) but keeps bounce rows disabled.
        st.reset_on_open();
        st.activate(&mut kq8r);
        assert_eq!(kq8r.rt_mode, RayTracingMode::DirectSun);
        assert!(!RayTracingState::is_row_enabled(1, &kq8r));
        assert!(RayTracingState::is_row_enabled(12, &kq8r));

        // Bounce enables all bounce rows.
        st.activate(&mut kq8r);
        assert_eq!(kq8r.rt_mode, RayTracingMode::Bounce);
        for r in 0..RT_ROW_COUNT {
            assert!(RayTracingState::is_row_enabled(r, &kq8r), "row {r} should be enabled in Bounce");
        }

        // Step every option and check dependent gating.
        st.selected = 1;
        st.activate(&mut kq8r);
        assert_eq!(kq8r.rt_bounces, 2);
        st.selected = 2;
        st.activate(&mut kq8r);
        assert_eq!(kq8r.rt_material, RayTracingMaterial::Neutral);
        st.selected = 3;
        st.activate(&mut kq8r);
        assert!(!kq8r.rt_indirect_filter);
        st.selected = 4;
        st.activate(&mut kq8r);
        assert!(!kq8r.rt_local_lights);
        assert!(!RayTracingState::is_row_enabled(5, &kq8r));
        assert!(!RayTracingState::is_row_enabled(6, &kq8r));
        st.activate(&mut kq8r);
        assert!(kq8r.rt_local_lights);
        assert!(RayTracingState::is_row_enabled(5, &kq8r));
        assert!(RayTracingState::is_row_enabled(6, &kq8r));
        st.selected = 5;
        st.activate(&mut kq8r);
        assert_eq!(kq8r.rt_light_reach, RayTracingLightReach::X12);
        st.selected = 6;
        st.activate(&mut kq8r);
        assert_eq!(kq8r.rt_light_power, RayTracingLightPower::X15);
        st.selected = 7;
        st.activate(&mut kq8r);
        assert_eq!(kq8r.rt_shadow_fill, RayTracingFill::Off);
        assert!(!RayTracingState::is_row_enabled(8, &kq8r));
        st.activate(&mut kq8r);
        assert_eq!(kq8r.rt_shadow_fill, RayTracingFill::Flat);
        assert!(RayTracingState::is_row_enabled(8, &kq8r));
        st.selected = 8;
        st.activate(&mut kq8r);
        assert_eq!(kq8r.rt_shadow_fill_level, RayTracingFillLevel::L004);
        st.selected = 9;
        st.activate(&mut kq8r);
        assert!(kq8r.rt_water_reflections);
        st.selected = 10;
        st.activate(&mut kq8r);
        assert!(!kq8r.rt_metal_highlights);
        assert!(!RayTracingState::is_row_enabled(11, &kq8r));
        st.activate(&mut kq8r);
        assert!(kq8r.rt_metal_highlights);
        st.selected = 11;
        st.activate(&mut kq8r);
        assert!(!kq8r.rt_plate_scales);
        st.selected = 12;
        st.activate(&mut kq8r);
        assert!(!kq8r.rt_stats_overlay);

        let view = st.view(&texts, &kq8r);
        assert_eq!(view.title, "Ray Tracing");
        assert_eq!(view.rows.len(), RT_ROW_COUNT);
        assert_eq!(Kq8rSettings::parse(kq8r.format().as_bytes()), kq8r);
    }

    #[test]
    fn enhancements_apply_camera_smoothing_and_hud_settings() {
        let mut kq8r = Kq8rSettings::default();
        let mut st = EnhancementsState::default();

        // Smooth Join is skipped while smoothing is off.
        st.move_selection(1, &kq8r);
        assert_eq!(st.selected, 2);
        st.move_selection(1, &kq8r);
        assert_eq!(st.selected, 3);
        st.move_selection(1, &kq8r);
        assert_eq!(st.selected, 4);
        st.move_selection(1, &kq8r);
        assert_eq!(st.selected, 5);
        st.move_selection(1, &kq8r);
        assert_eq!(st.selected, 6);
        st.move_selection(1, &kq8r);
        assert_eq!(st.selected, 7);
        st.move_selection(1, &kq8r);
        assert_eq!(st.selected, 8);
        st.move_selection(1, &kq8r);
        assert_eq!(st.selected, ENH_BACK_ROW);
        st.move_selection(1, &kq8r);
        assert_eq!(st.selected, 0);
        st.move_selection(-1, &kq8r);
        assert_eq!(st.selected, ENH_BACK_ROW);
        st.move_selection(-1, &kq8r);
        assert_eq!(st.selected, 8);
        st.move_selection(-1, &kq8r);
        assert_eq!(st.selected, 7);
        st.move_selection(-1, &kq8r);
        assert_eq!(st.selected, 6);
        st.move_selection(-1, &kq8r);
        assert_eq!(st.selected, 5);
        st.move_selection(-1, &kq8r);
        assert_eq!(st.selected, 4);
        st.move_selection(-1, &kq8r);
        assert_eq!(st.selected, 3);
        st.move_selection(-1, &kq8r);
        assert_eq!(st.selected, 2);

        // Clicking disabled Smooth Join slider does nothing.
        assert!(st.click_at([430.0, 117.0], &mut kq8r).0.is_empty());
        assert_eq!(st.selected, 2);

        // Toggle Widescreen HUD & Smooth Animations.
        let (a_hud, drag) = (st.activate(&mut kq8r), false);
        assert!(!drag);
        assert!(kq8r.widescreen_hud);
        assert!(a_hud.contains(&EnhancedAction::ApplyKq8rSettings {
            display_mode: DisplayMode::Windowed,
            fps_limit: FpsLimit::Unlimited,
            smooth_animations: false,
            smooth_join_ms: 150,
            widescreen_hud: true,
            camera_style: CameraStyle::Original,
            enhanced_1p_camera: false,
        }));

        // Toggle 3rd-Person Camera and 1st-Person Camera on.
        st.selected = 3;
        let a_3p = st.activate(&mut kq8r);
        assert_eq!(kq8r.camera_style, CameraStyle::Enhanced);
        assert!(a_3p.contains(&EnhancedAction::ApplyKq8rSettings {
            display_mode: DisplayMode::Windowed,
            fps_limit: FpsLimit::Unlimited,
            smooth_animations: false,
            smooth_join_ms: 150,
            widescreen_hud: true,
            camera_style: CameraStyle::Enhanced,
            enhanced_1p_camera: false,
        }));
        st.selected = 4;
        let a_1p = st.activate(&mut kq8r);
        assert!(kq8r.enhanced_1p_camera);
        assert!(a_1p.contains(&EnhancedAction::ApplyKq8rSettings {
            display_mode: DisplayMode::Windowed,
            fps_limit: FpsLimit::Unlimited,
            smooth_animations: false,
            smooth_join_ms: 150,
            widescreen_hud: true,
            camera_style: CameraStyle::Enhanced,
            enhanced_1p_camera: true,
        }));

        st.selected = 0;
        let a_smooth = st.adjust_left_right(1, &mut kq8r);
        assert!(kq8r.smooth_animations);
        assert!(a_smooth.contains(&EnhancedAction::ApplyKq8rSettings {
            display_mode: DisplayMode::Windowed,
            fps_limit: FpsLimit::Unlimited,
            smooth_animations: true,
            smooth_join_ms: 150,
            widescreen_hud: true,
            camera_style: CameraStyle::Enhanced,
            enhanced_1p_camera: true,
        }));

        // Now Smooth Join (row 1) is enabled, navigable, steppable, and draggable.
        st.move_selection(1, &kq8r);
        assert_eq!(st.selected, 1);
        let a_step = st.adjust_left_right(1, &mut kq8r);
        assert_eq!(kq8r.smooth_join_ms, 175);
        assert!(a_step.contains(&EnhancedAction::ApplyKq8rSettings {
            display_mode: DisplayMode::Windowed,
            fps_limit: FpsLimit::Unlimited,
            smooth_animations: true,
            smooth_join_ms: 175,
            widescreen_hud: true,
            camera_style: CameraStyle::Enhanced,
            enhanced_1p_camera: true,
        }));
        let (a_drag, dragging) = st.click_at([430.0, 117.0], &mut kq8r);
        assert_eq!(dragging, Some(1));
        assert_eq!(kq8r.smooth_join_ms, 250);
        assert!(a_drag.contains(&EnhancedAction::ApplyKq8rSettings {
            display_mode: DisplayMode::Windowed,
            fps_limit: FpsLimit::Unlimited,
            smooth_animations: true,
            smooth_join_ms: 250,
            widescreen_hud: true,
            camera_style: CameraStyle::Enhanced,
            enhanced_1p_camera: true,
        }));

        let view = st.view(&SubmenuTexts::default(), &kq8r);
        assert_eq!(view.rows.len(), ENH_PAGE_ROW_COUNT);
        assert!(view.rows[1].enabled);
        assert_eq!(
            view.rows[1].kind,
            EnhancedRowKind::Slider {
                value: 50,
                track_rect: ENH_JOIN_SLIDER_RECT,
            }
        );
        assert!(view.rows[3].enabled);
        assert_eq!(view.rows[3].kind, EnhancedRowKind::Value { value: "Enhanced".into() });
        assert!(view.rows[4].enabled);
        assert_eq!(view.rows[4].kind, EnhancedRowKind::Value { value: "On".into() });
    }

    #[test]
    fn third_person_selector_cycles_both_ways_without_changing_first_person() {
        use CameraStyle::{Enhanced, Modern, Original};
        let mut settings = Kq8rSettings { enhanced_1p_camera: true, ..Default::default() };
        let mut menu = EnhancementsState { selected: 3 };
        for (delta, expected) in [(1, Enhanced), (1, Modern), (1, Original),
                                  (-1, Modern), (-1, Enhanced), (-1, Original)] {
            let actions = menu.adjust_left_right(delta, &mut settings);
            assert!(actions.iter().any(|a| matches!(a, EnhancedAction::ApplyKq8rSettings {
                camera_style, enhanced_1p_camera: true, ..
            } if *camera_style == expected)));
            let view = menu.view(&SubmenuTexts::default(), &settings);
            assert_eq!(view.rows[3].kind, EnhancedRowKind::Value { value: expected.to_string() });
            assert_eq!(Kq8rSettings::parse(settings.format().as_bytes()), settings);
        }
    }

    #[test]
    fn sensitivity_is_no_longer_on_enhancements() {
        let settings = Kq8rSettings { enhanced_1p_camera: true, ..Default::default() };
        let mut page = EnhancementsState { selected: 4 };
        page.move_selection(1, &settings);
        assert_eq!(page.selected, 5);
        page.move_selection(1, &settings);
        assert_eq!(page.selected, 6);
        page.move_selection(1, &settings);
        assert_eq!(page.selected, 7);
        page.move_selection(1, &settings);
        assert_eq!(page.selected, 8);
        page.move_selection(1, &settings);
        assert_eq!(page.selected, ENH_BACK_ROW);
        assert_eq!(page.view(&SubmenuTexts::default(), &settings).rows.len(), ENH_PAGE_ROW_COUNT);
    }

    #[test]
    fn improved_shadows_cycle_by_click_arrows_and_enter() {
        use crate::kq8r_settings::ShadowQuality::*;
        let mut settings = Kq8rSettings::default();
        let mut page = EnhancementsState::default();
        let texts = SubmenuTexts::default();
        assert_eq!(page.view(&texts, &settings).rows[5].label, "Improved Shadows");
        page.click_at([320., 277.], &mut settings);
        assert_eq!(settings.improved_shadows, High);
        assert_eq!(page.view(&texts, &settings).rows[5].kind, EnhancedRowKind::Value { value: "High".into() });
        page.activate(&mut settings);
        assert_eq!(settings.improved_shadows, Off);
        for (delta, expected) in [(-1, High), (-1, Medium), (-1, Off), (1, Medium), (1, High), (1, Off)] {
            page.adjust_left_right(delta, &mut settings);
            assert_eq!(settings.improved_shadows, expected);
        }
    }

    #[test]
    fn fog_controls_cycle_disable_when_original_and_persist() {
        use crate::kq8r_settings::{AtmosphericFog::*, DrawDistance::*};
        let mut settings = Kq8rSettings::default();
        let mut page = EnhancementsState::default();
        let texts = SubmenuTexts::default();

        // Rows 6, 7, 8 are enabled by default in Enhanced mode.
        let view = page.view(&texts, &settings);
        assert_eq!(view.rows[6].label, "Atmospheric Fog");
        assert_eq!(view.rows[7].label, "Draw Distance");
        assert_eq!(view.rows[8].label, "Height Fog");
        assert!(view.rows[6].enabled && view.rows[7].enabled && view.rows[8].enabled);

        // Cycle Draw Distance and toggle Height Fog.
        page.selected = 7;
        page.activate(&mut settings);
        assert_eq!(settings.draw_distance, P150);
        page.adjust_left_right(-1, &mut settings);
        assert_eq!(settings.draw_distance, P130);
        page.selected = 8;
        page.activate(&mut settings);
        assert!(!settings.height_fog);

        // Switch Atmospheric Fog to Original: rows 7 & 8 grey out and are skipped.
        page.selected = 6;
        page.activate(&mut settings);
        assert_eq!(settings.atmospheric_fog, Original);
        let view_orig = page.view(&texts, &settings);
        assert!(!view_orig.rows[7].enabled && !view_orig.rows[8].enabled);
        page.move_selection(1, &settings);
        assert_eq!(page.selected, ENH_BACK_ROW);
        page.move_selection(-1, &settings);
        assert_eq!(page.selected, 6);

        // Clicking disabled Draw Distance / Height Fog does nothing.
        assert!(page.click_at([320., 353.], &mut settings).0.is_empty());
        assert!(page.click_at([320., 387.], &mut settings).0.is_empty());
        assert_eq!(settings.draw_distance, P130);
        assert!(!settings.height_fog);

        // Persistence round-trip.
        assert_eq!(Kq8rSettings::parse(settings.format().as_bytes()), settings);
    }

    #[test]
    fn graphics_drop_downs_filter_sizes_cancel_and_persist() {
        let mut page = EnhancedGraphicsState::default();
        page.host.native = [1920,1080];
        page.host.modes = vec![[1280,720],[1920,1080]];
        let mut settings = Kq8rSettings::default();
        let mut opts = UserOptions::default();
        page.click_at([370.,100.], &mut opts,&mut settings);
        let list = page.list.as_ref().unwrap();
        let i = list.entries.iter().position(|(label,_)| label == "16:9").unwrap();
        let rect = list.rect(i);
        page.click_at([350.,rect[1] as f32 + 5.], &mut opts,&mut settings);
        assert_eq!(settings.resolution, Some([1280,720]));
        page.selected = 2;
        page.activate(&mut opts,&mut settings);
        page.move_selection(1, &settings);
        assert!(page.press_escape().is_empty());
        assert_eq!(settings.resolution,Some([1280,720]));
        settings.display_mode = DisplayMode::Fullscreen;
        let open_acts = page.activate(&mut opts,&mut settings);
        assert!(open_acts.contains(&EnhancedAction::PlaySound("intrface.aud")));
        assert_eq!(page.list.as_ref().unwrap().entries.len(),2);
        let list_lr = page.adjust_left_right(1, &mut opts, &mut settings);
        assert!(list_lr.contains(&EnhancedAction::PlaySound("click.aud")));
        let choose_acts = page.activate(&mut opts,&mut settings);
        assert!(choose_acts.contains(&EnhancedAction::PlaySound("intrface.aud")));
        assert_eq!(settings.resolution,Some([1920,1080]));
        settings.display_mode = DisplayMode::Borderless;
        page.activate(&mut opts,&mut settings);
        assert!(page.list.is_none());
        page.selected = 4;
        let aa_acts = page.activate(&mut opts,&mut settings);
        assert!(aa_acts.contains(&EnhancedAction::PlaySound("intrface.aud")));
        assert_eq!(settings.anti_aliasing.label(),"SMAA");
        page.selected = 5;
        let af_acts = page.adjust_left_right(-1,&mut opts,&mut settings);
        assert!(af_acts.contains(&EnhancedAction::PlaySound("intrface.aud")));
        assert_eq!(settings.anisotropic.level,1);
        assert_eq!(Kq8rSettings::parse(settings.format().as_bytes()),settings);
    }

    #[test]
    fn graphics_borderless_skips_disabled_rows_and_ignores_clicks() {
        let mut page = EnhancedGraphicsState::default();
        let mut opts = UserOptions::default();
        let mut settings = Kq8rSettings {
            display_mode: DisplayMode::Borderless,
            ..Default::default()
        };

        // Down/Up skips rows 1 (Aspect Ratio) and 2 (Resolution) in Borderless.
        assert_eq!(page.selected, 0);
        let acts = page.move_selection(1, &settings);
        assert!(acts.contains(&EnhancedAction::PlaySound("click.aud")));
        assert_eq!(page.selected, 3);
        page.move_selection(-1, &settings);
        assert_eq!(page.selected, 0);

        // Clicking disabled rows 1 and 2 in Borderless does not move selection or emit actions.
        let r1 = ENH_GRA_ROW_RECTS[1];
        let r2 = ENH_GRA_ROW_RECTS[2];
        assert!(page.click_at([0.5 * (r1[0] + r1[2]) as f32, 0.5 * (r1[1] + r1[3]) as f32], &mut opts, &mut settings).0.is_empty());
        assert_eq!(page.selected, 0);
        assert!(page.click_at([0.5 * (r2[0] + r2[2]) as f32, 0.5 * (r2[1] + r2[3]) as f32], &mut opts, &mut settings).0.is_empty());
        assert_eq!(page.selected, 0);

        // Windowed and Fullscreen visit rows 1 and 2 normally.
        for mode in [DisplayMode::Windowed, DisplayMode::Fullscreen] {
            settings.display_mode = mode;
            page.selected = 0;
            page.move_selection(1, &settings);
            assert_eq!(page.selected, 1);
            page.move_selection(1, &settings);
            assert_eq!(page.selected, 2);
            page.move_selection(1, &settings);
            assert_eq!(page.selected, 3);
            page.move_selection(-1, &settings);
            assert_eq!(page.selected, 2);
            page.move_selection(-1, &settings);
            assert_eq!(page.selected, 1);
            page.move_selection(-1, &settings);
            assert_eq!(page.selected, 0);
        }
    }

    #[test]
    fn graphics_step_aspect_ratio_and_resolution_emit_intrface_sound() {
        let mut page = EnhancedGraphicsState::default();
        page.host.native = [1920, 1080];
        page.host.modes = vec![[1280, 720], [1920, 1080]];
        let mut opts = UserOptions::default();
        let mut settings = Kq8rSettings::default();

        page.selected = 1;
        let acts = page.adjust_left_right(1, &mut opts, &mut settings);
        assert!(acts.contains(&EnhancedAction::PlaySound("intrface.aud")));

        page.selected = 2;
        let acts = page.adjust_left_right(1, &mut opts, &mut settings);
        assert!(acts.contains(&EnhancedAction::PlaySound("intrface.aud")));
    }
}
