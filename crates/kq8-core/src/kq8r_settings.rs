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

/// Persisted M7-only settings written to `kq8r.cfg`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kq8rSettings {
    pub display_mode: DisplayMode,
    pub smooth_animations: bool,
    pub widescreen_hud: bool,
    /// Placeholder for future M7 enhanced 3rd-person camera.
    pub enhanced_3p_camera: bool,
    /// Placeholder for future M7 enhanced 1st-person camera.
    pub enhanced_1p_camera: bool,
}

impl Default for Kq8rSettings {
    fn default() -> Self {
        Kq8rSettings {
            display_mode: DisplayMode::Windowed,
            smooth_animations: false,
            widescreen_hud: false,
            enhanced_3p_camera: false,
            enhanced_1p_camera: false,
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
                "smooth_animations" => {
                    if let Some(b) = parse_bool(val) {
                        s.smooth_animations = b;
                    }
                }
                "widescreen_hud" => {
                    if let Some(b) = parse_bool(val) {
                        s.widescreen_hud = b;
                    }
                }
                "enhanced_3p_camera" => {
                    if let Some(b) = parse_bool(val) {
                        s.enhanced_3p_camera = b;
                    }
                }
                "enhanced_1p_camera" => {
                    if let Some(b) = parse_bool(val) {
                        s.enhanced_1p_camera = b;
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
             smooth_animations = {}\r\n\
             widescreen_hud = {}\r\n\
             enhanced_3p_camera = {}\r\n\
             enhanced_1p_camera = {}\r\n",
            self.display_mode.config_value(),
            self.smooth_animations,
            self.widescreen_hud,
            self.enhanced_3p_camera,
            self.enhanced_1p_camera,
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
        assert!(!s.smooth_animations);
        assert!(!s.widescreen_hud);
        assert!(!s.enhanced_3p_camera);
        assert!(!s.enhanced_1p_camera);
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
    fn parse_and_format_round_trip() {
        let original = Kq8rSettings {
            display_mode: DisplayMode::Borderless,
            smooth_animations: true,
            widescreen_hud: true,
            enhanced_3p_camera: false,
            enhanced_1p_camera: true,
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
        assert!(parsed.enhanced_3p_camera);
        assert!(!parsed.enhanced_1p_camera);
    }
}
