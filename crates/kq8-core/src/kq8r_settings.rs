//! KQ8R M7 settings and launch mode (`docs/DESIGN.md`, "M7 — Improvements over the original").
//!
//! Keeps KQ8R's modern settings separate from the original 10-line `Options.cs`
//! so `--original` mode stays 100% authentic and never reads `kq8r.cfg`.

/// Plain-text user configuration file stored under `kq8r/` (standalone) or
/// `kq8-artifacts/user/` (dev).
pub const KQ8R_CONFIG_FILE: &str = "kq8r.cfg";

/// Default 4:3 window size in Enhanced mode (`1.5×` of `640×480`).
pub const DEFAULT_WINDOW_WIDTH: u32 = 960;
pub const DEFAULT_WINDOW_HEIGHT: u32 = 720;

/// Default smooth-join blend duration in milliseconds (`smooth_view.rs`).
pub const DEFAULT_SMOOTH_JOIN_MS: u32 = 150;
/// Maximum smooth-join duration represented at 100% on the menu slider (`0.50 s`).
pub const MAX_SMOOTH_JOIN_SLIDER_MS: u32 = 500;

pub const DEFAULT_FIRST_PERSON_SENSITIVITY: i32 = 100;
pub const MIN_FIRST_PERSON_SENSITIVITY: i32 = 30;
pub const MAX_FIRST_PERSON_SENSITIVITY: i32 = 150;

/// Positions 0, 50 and 100 represent the minimum, default and maximum speed.
pub fn first_person_sensitivity_from_slider(position: i32) -> i32 {
    let position = position.clamp(0, 100);
    let (start, end, offset) = if position <= 50 {
        (MIN_FIRST_PERSON_SENSITIVITY, DEFAULT_FIRST_PERSON_SENSITIVITY, position)
    } else {
        (DEFAULT_FIRST_PERSON_SENSITIVITY, MAX_FIRST_PERSON_SENSITIVITY, position - 50)
    };
    start + ((end - start) * offset + 25) / 50
}

pub fn first_person_sensitivity_to_slider(percent: i32) -> i32 {
    let percent = percent.clamp(MIN_FIRST_PERSON_SENSITIVITY, MAX_FIRST_PERSON_SENSITIVITY);
    let (start, end, offset) = if percent <= DEFAULT_FIRST_PERSON_SENSITIVITY {
        (MIN_FIRST_PERSON_SENSITIVITY, DEFAULT_FIRST_PERSON_SENSITIVITY, 0)
    } else {
        (DEFAULT_FIRST_PERSON_SENSITIVITY, MAX_FIRST_PERSON_SENSITIVITY, 50)
    };
    let span = end - start;
    offset + ((percent - start) * 50 + span / 2) / span
}

/// Converts a smooth-join duration (`0..=500 ms`) to a `0..=100` slider position.
pub fn smooth_join_to_slider(ms: u32) -> i32 {
    ((ms.min(MAX_SMOOTH_JOIN_SLIDER_MS) as f32 / MAX_SMOOTH_JOIN_SLIDER_MS as f32) * 100.0).round()
        as i32
}

/// Converts a `0..=100` slider position to a smooth-join duration (`0..=500 ms`).
pub fn slider_to_smooth_join_ms(val: i32) -> u32 {
    ((val.clamp(0, 100) as f32 / 100.0) * MAX_SMOOTH_JOIN_SLIDER_MS as f32).round() as u32
}

/// Launch mode controlling whether the new M7 Enhanced menus/settings or the
/// untouched original 1998 menus/settings are used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GameMode {
    #[default]
    Enhanced,
    Original,
}

impl GameMode {
    pub fn is_original(self) -> bool {
        self == GameMode::Original
    }

    pub fn is_enhanced(self) -> bool {
        self == GameMode::Enhanced
    }

    pub fn label(self) -> &'static str {
        match self {
            GameMode::Enhanced => "enhanced",
            GameMode::Original => "original",
        }
    }
}

/// Window presentation mode for Enhanced Graphics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DisplayMode {
    #[default]
    Windowed,
    Borderless,
    Fullscreen,
}

impl DisplayMode {
    pub const ALL: [DisplayMode; 3] = [
        DisplayMode::Windowed,
        DisplayMode::Borderless,
        DisplayMode::Fullscreen,
    ];

    pub fn label(self) -> &'static str {
        match self {
            DisplayMode::Windowed => "Windowed",
            DisplayMode::Borderless => "Borderless",
            DisplayMode::Fullscreen => "Fullscreen",
        }
    }

    pub fn config_value(self) -> &'static str {
        match self {
            DisplayMode::Windowed => "windowed",
            DisplayMode::Borderless => "borderless",
            DisplayMode::Fullscreen => "fullscreen",
        }
    }

    pub fn parse_value(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "windowed" => Some(DisplayMode::Windowed),
            "borderless" | "borderless_fullscreen" => Some(DisplayMode::Borderless),
            "fullscreen" | "fullscreen_exclusive" => Some(DisplayMode::Fullscreen),
            _ => None,
        }
    }

    pub fn step(self, delta: i32) -> Self {
        if delta == 0 {
            return self;
        }
        let idx = Self::ALL.iter().position(|&m| m == self).unwrap_or(0) as isize;
        let step = if delta > 0 { 1isize } else { -1isize };
        let next = (idx + step).rem_euclid(Self::ALL.len() as isize) as usize;
        Self::ALL[next]
    }
}

/// Optional frame-rate cap for Enhanced Graphics (`--original` is always `Cap15`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FpsLimit {
    #[default]
    Unlimited,
    Cap15,
    Cap30,
    Cap60,
    Cap120,
    Cap144,
}

impl FpsLimit {
    pub const ALL: [FpsLimit; 6] = [
        FpsLimit::Unlimited,
        FpsLimit::Cap15,
        FpsLimit::Cap30,
        FpsLimit::Cap60,
        FpsLimit::Cap120,
        FpsLimit::Cap144,
    ];

    pub fn fps(self) -> Option<u32> {
        match self {
            FpsLimit::Unlimited => None,
            FpsLimit::Cap15 => Some(15),
            FpsLimit::Cap30 => Some(30),
            FpsLimit::Cap60 => Some(60),
            FpsLimit::Cap120 => Some(120),
            FpsLimit::Cap144 => Some(144),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            FpsLimit::Unlimited => "Unlimited",
            FpsLimit::Cap15 => "15",
            FpsLimit::Cap30 => "30",
            FpsLimit::Cap60 => "60",
            FpsLimit::Cap120 => "120",
            FpsLimit::Cap144 => "144",
        }
    }

    pub fn config_value(self) -> &'static str {
        match self {
            FpsLimit::Unlimited => "unlimited",
            FpsLimit::Cap15 => "15",
            FpsLimit::Cap30 => "30",
            FpsLimit::Cap60 => "60",
            FpsLimit::Cap120 => "120",
            FpsLimit::Cap144 => "144",
        }
    }

    pub fn parse_value(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "unlimited" | "off" | "0" | "none" => Some(FpsLimit::Unlimited),
            "15" => Some(FpsLimit::Cap15),
            "30" => Some(FpsLimit::Cap30),
            "60" => Some(FpsLimit::Cap60),
            "120" => Some(FpsLimit::Cap120),
            "144" => Some(FpsLimit::Cap144),
            _ => None,
        }
    }

    pub fn step(self, delta: i32) -> Self {
        if delta == 0 {
            return self;
        }
        let idx = Self::ALL.iter().position(|&m| m == self).unwrap_or(0) as isize;
        let step = if delta > 0 { 1isize } else { -1isize };
        let next = (idx + step).rem_euclid(Self::ALL.len() as isize) as usize;
        Self::ALL[next]
    }
}

/// Which third-person camera follows Connor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThirdPersonCamera {
    /// The original 1998 camera.
    #[default]
    Classic,
    /// The enhanced orbit camera (M7 Step 2).
    Orbit,
    /// Over the shoulder with a crosshair (M7 Step 4).
    Modern,
}

impl ThirdPersonCamera {
    pub const ALL: [ThirdPersonCamera; 3] =
        [ThirdPersonCamera::Classic, ThirdPersonCamera::Orbit, ThirdPersonCamera::Modern];

    pub fn label(self) -> &'static str {
        match self {
            ThirdPersonCamera::Classic => "Classic",
            ThirdPersonCamera::Orbit => "Orbit",
            ThirdPersonCamera::Modern => "Modern",
        }
    }

    pub fn config_value(self) -> &'static str {
        match self {
            ThirdPersonCamera::Classic => "classic",
            ThirdPersonCamera::Orbit => "orbit",
            ThirdPersonCamera::Modern => "modern",
        }
    }

    /// The names, or the `true` / `false` this setting held before Modern.
    pub fn parse_value(s: &str) -> Option<Self> {
        let s = s.trim();
        Self::ALL
            .into_iter()
            .find(|c| c.config_value().eq_ignore_ascii_case(s))
            .or_else(|| parse_bool(s).map(|on| if on { ThirdPersonCamera::Orbit } else { ThirdPersonCamera::Classic }))
    }

    pub fn step(self, delta: i32) -> Self {
        let count = Self::ALL.len() as i32;
        let at = Self::ALL.iter().position(|&c| c == self).unwrap_or(0) as i32;
        Self::ALL[(at + delta.signum()).rem_euclid(count) as usize]
    }
}

impl std::fmt::Display for ThirdPersonCamera {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.config_value())
    }
}

/// Persisted M7-only settings written to `kq8r.cfg`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kq8rSettings {
    pub display_mode: DisplayMode,
    pub fps_limit: FpsLimit,
    pub smooth_animations: bool,
    pub smooth_join_ms: u32,
    pub widescreen_hud: bool,
    /// The 3rd-person camera: the original's or one of the M7 ones.
    pub enhanced_3p_camera: ThirdPersonCamera,
    /// Whether the M7 enhanced 1st-person camera is enabled.
    pub enhanced_1p_camera: bool,
    /// Mouse look speed as a percentage of the default.
    pub first_person_sensitivity: i32,
}

impl Default for Kq8rSettings {
    fn default() -> Self {
        Kq8rSettings {
            display_mode: DisplayMode::Windowed,
            fps_limit: FpsLimit::Unlimited,
            smooth_animations: false,
            smooth_join_ms: DEFAULT_SMOOTH_JOIN_MS,
            widescreen_hud: false,
            enhanced_3p_camera: ThirdPersonCamera::Classic,
            enhanced_1p_camera: false,
            first_person_sensitivity: DEFAULT_FIRST_PERSON_SENSITIVITY,
        }
    }
}

fn parse_bool(s: &str) -> Option<bool> {
    match s.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "on" | "yes" => Some(true),
        "false" | "0" | "off" | "no" => Some(false),
        _ => None,
    }
}

impl Kq8rSettings {
    /// Parses plain-text `key = value` lines, ignoring blank lines, comments
    /// (`#` or `//`), and unknown keys. Invalid values keep their default.
    pub fn parse(bytes: &[u8]) -> Self {
        let mut s = Self::default();
        let text = String::from_utf8_lossy(bytes);
        for raw in text.lines() {
            let line = raw
                .split("//")
                .next()
                .unwrap_or("")
                .split('#')
                .next()
                .unwrap_or("")
                .trim();
            if line.is_empty() {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim();
            match key.as_str() {
                "display_mode" => {
                    if let Some(m) = DisplayMode::parse_value(val) {
                        s.display_mode = m;
                    }
                }
                "fps_limit" => {
                    if let Some(f) = FpsLimit::parse_value(val) {
                        s.fps_limit = f;
                    }
                }
                "smooth_animations" => {
                    if let Some(b) = parse_bool(val) {
                        s.smooth_animations = b;
                    }
                }
                "smooth_join_ms" => {
                    if let Ok(ms) = val.parse::<u32>() {
                        s.smooth_join_ms = ms.min(2000);
                    }
                }
                "widescreen_hud" => {
                    if let Some(b) = parse_bool(val) {
                        s.widescreen_hud = b;
                    }
                }
                "enhanced_3p_camera" => {
                    if let Some(c) = ThirdPersonCamera::parse_value(val) {
                        s.enhanced_3p_camera = c;
                    }
                }
                "enhanced_1p_camera" => {
                    if let Some(b) = parse_bool(val) {
                        s.enhanced_1p_camera = b;
                    }
                }
                "first_person_sensitivity" => {
                    if let Ok(percent) = val.parse::<i32>() {
                        s.first_person_sensitivity =
                            percent.clamp(MIN_FIRST_PERSON_SENSITIVITY, MAX_FIRST_PERSON_SENSITIVITY);
                    }
                }
                _ => {}
            }
        }
        s
    }

    /// Formats the settings file written back to `kq8r.cfg`.
    pub fn format(&self) -> String {
        format!(
            "# KQ8R M7 settings\r\n\
             display_mode = {}\r\n\
             fps_limit = {}\r\n\
             smooth_animations = {}\r\n\
             smooth_join_ms = {}\r\n\
             widescreen_hud = {}\r\n\
             enhanced_3p_camera = {}\r\n\
             enhanced_1p_camera = {}\r\n\
             first_person_sensitivity = {}\r\n",
            self.display_mode.config_value(),
            self.fps_limit.config_value(),
            self.smooth_animations,
            self.smooth_join_ms.min(2000),
            self.widescreen_hud,
            self.enhanced_3p_camera,
            self.enhanced_1p_camera,
            self.first_person_sensitivity.clamp(MIN_FIRST_PERSON_SENSITIVITY, MAX_FIRST_PERSON_SENSITIVITY),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_m7_first_launch_spec() {
        let s = Kq8rSettings::default();
        assert_eq!(s.display_mode, DisplayMode::Windowed);
        assert_eq!(s.fps_limit, FpsLimit::Unlimited);
        assert!(!s.smooth_animations);
        assert_eq!(s.smooth_join_ms, DEFAULT_SMOOTH_JOIN_MS);
        assert!(!s.widescreen_hud);
        assert_eq!(s.enhanced_3p_camera, ThirdPersonCamera::Classic);
        assert!(!s.enhanced_1p_camera);
        assert_eq!(s.first_person_sensitivity, 100);
        assert_eq!(DEFAULT_WINDOW_WIDTH * 3, DEFAULT_WINDOW_HEIGHT * 4);
    }

    #[test]
    fn display_mode_step_wraps_both_directions() {
        assert_eq!(DisplayMode::Windowed.step(1), DisplayMode::Borderless);
        assert_eq!(DisplayMode::Borderless.step(1), DisplayMode::Fullscreen);
        assert_eq!(DisplayMode::Fullscreen.step(1), DisplayMode::Windowed);
        assert_eq!(DisplayMode::Windowed.step(-1), DisplayMode::Fullscreen);
        assert_eq!(DisplayMode::Fullscreen.step(-1), DisplayMode::Borderless);
        assert_eq!(DisplayMode::Borderless.step(-1), DisplayMode::Windowed);
        assert_eq!(DisplayMode::Borderless.step(0), DisplayMode::Borderless);
    }

    #[test]
    fn fps_limit_step_and_parse_value() {
        assert_eq!(FpsLimit::Unlimited.step(1), FpsLimit::Cap15);
        assert_eq!(FpsLimit::Cap15.step(1), FpsLimit::Cap30);
        assert_eq!(FpsLimit::Cap144.step(1), FpsLimit::Unlimited);
        assert_eq!(FpsLimit::Unlimited.step(-1), FpsLimit::Cap144);
        assert_eq!(FpsLimit::Cap30.step(0), FpsLimit::Cap30);
        assert_eq!(FpsLimit::Cap15.fps(), Some(15));
        assert_eq!(FpsLimit::Unlimited.fps(), None);
        assert_eq!(FpsLimit::parse_value("off"), Some(FpsLimit::Unlimited));
        assert_eq!(FpsLimit::parse_value("60"), Some(FpsLimit::Cap60));
        assert_eq!(FpsLimit::parse_value("999"), None);
    }

    #[test]
    fn smooth_join_slider_conversion() {
        assert_eq!(smooth_join_to_slider(0), 0);
        assert_eq!(smooth_join_to_slider(150), 30);
        assert_eq!(smooth_join_to_slider(500), 100);
        assert_eq!(smooth_join_to_slider(900), 100);
        assert_eq!(slider_to_smooth_join_ms(0), 0);
        assert_eq!(slider_to_smooth_join_ms(30), 150);
        assert_eq!(slider_to_smooth_join_ms(100), 500);
    }

    #[test]
    fn parse_and_format_round_trip() {
        let original = Kq8rSettings {
            display_mode: DisplayMode::Borderless,
            fps_limit: FpsLimit::Cap60,
            smooth_animations: true,
            smooth_join_ms: 250,
            widescreen_hud: true,
            enhanced_3p_camera: ThirdPersonCamera::Modern,
            enhanced_1p_camera: true,
            first_person_sensitivity: 135,
        };
        let text = original.format();
        let parsed = Kq8rSettings::parse(text.as_bytes());
        assert_eq!(parsed, original);
    }

    #[test]
    fn parse_ignores_comments_unknown_keys_and_invalid_values() {
        let raw = b"\
# Header comment
// Another comment
future_ray_tracing = ultra
DISPLAY_MODE = fullscreen_exclusive
smooth_animations = yes
widescreen_hud = invalid_bool
enhanced_3p_camera = 1
no_equals_line
";
        let parsed = Kq8rSettings::parse(raw);
        assert_eq!(parsed.display_mode, DisplayMode::Fullscreen);
        assert!(parsed.smooth_animations);
        assert!(!parsed.widescreen_hud);
        assert_eq!(parsed.enhanced_3p_camera, ThirdPersonCamera::Orbit);
        assert!(!parsed.enhanced_1p_camera);
        assert_eq!(parsed.first_person_sensitivity, 100);
    }

    #[test]
    fn third_person_camera_steps_both_ways_and_reads_the_older_on_off() {
        use ThirdPersonCamera::*;
        assert_eq!([Classic.step(1), Orbit.step(1), Modern.step(1)], [Orbit, Modern, Classic]);
        assert_eq!(Classic.step(-1), Modern);
        assert_eq!(Orbit.step(0), Orbit);
        for (text, want) in [("Modern", Some(Modern)), ("false", Some(Classic)), ("true", Some(Orbit)), ("sideways", None)] {
            assert_eq!(ThirdPersonCamera::parse_value(text), want, "{text}");
        }
    }

    #[test]
    fn first_person_sensitivity_keeps_config_values_in_slider_range() {
        for (input, expected) in [("invalid", 100), ("-1", 30), ("200", 150)] {
            let config = format!("first_person_sensitivity = {input}");
            assert_eq!(Kq8rSettings::parse(config.as_bytes()).first_person_sensitivity, expected);
        }
    }

    #[test]
    fn sensitivity_slider_keeps_midpoint_and_round_trips_every_position() {
        assert_eq!(first_person_sensitivity_from_slider(0), 30);
        assert_eq!(first_person_sensitivity_from_slider(50), 100);
        assert_eq!(first_person_sensitivity_from_slider(100), 150);
        for position in 0..=100 {
            assert_eq!(first_person_sensitivity_to_slider(first_person_sensitivity_from_slider(position)), position);
        }
    }
}
