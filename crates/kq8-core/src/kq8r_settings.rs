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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Anisotropic {
    pub level: u16,
}

impl Default for Anisotropic {
    fn default() -> Self { Self { level: 4 } }
}

impl Anisotropic {
    // A clamp of 1 is wgpu's ordinary, non-anisotropic sampling mode.
    pub const CHOICES: [u16; 4] = [1, 4, 8, 16];
    pub fn valid(self) -> bool { Self::CHOICES.contains(&self.level) }
    pub fn label(self) -> String {
        if self.level == 1 { "Off".to_owned() } else { format!("{}x", self.level) }
    }
    pub fn step(self, direction: i32) -> Self {
        let index = Self::CHOICES.iter().position(|&level| level == self.level).unwrap_or(0) as i32;
        Self { level: Self::CHOICES[(index + direction).rem_euclid(Self::CHOICES.len() as i32) as usize] }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AntiAliasing {
    #[default]
    Off,
    Smaa,
    Fxaa,
}

impl AntiAliasing {
    pub const ALL: [Self; 3] = [Self::Off, Self::Smaa, Self::Fxaa];
    pub fn label(self) -> &'static str {
        match self { Self::Off => "Off", Self::Smaa => "SMAA", Self::Fxaa => "FXAA" }
    }
    pub fn step(self, direction: i32) -> Self {
        let index = Self::ALL.iter().position(|&choice| choice == self).unwrap() as i32;
        Self::ALL[(index + direction).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}

pub const DEFAULT_FIRST_PERSON_SENSITIVITY: i32 = 100;
pub const MIN_FIRST_PERSON_SENSITIVITY: i32 = 25;
pub const MAX_FIRST_PERSON_SENSITIVITY: i32 = 200;

// Keep the old config key so existing players retain their sensitivity.
pub fn first_person_sensitivity_from_slider(position: i32) -> i32 {
    25 + ((position.clamp(0, 100) * 35 + 50) / 100) * 5
}

pub fn first_person_sensitivity_to_slider(percent: i32) -> i32 {
    ((percent.clamp(25,200) - 25) * 100 + 87) / 175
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CameraStyle {
    #[default]
    Original,
    Enhanced,
    Modern,
}

impl CameraStyle {
    /// Accept both the PR's names and the labels in our camera selector.
    pub fn launch_value(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            "classic" | "original" => Some(Self::Original),
            "orbit" | "enhanced" => Some(Self::Enhanced),
            "modern" => Some(Self::Modern),
            _ => None,
        }
    }

    pub fn for_mode(self, mode: GameMode) -> Self {
        if mode.is_original() { Self::Original } else { self }
    }

    pub fn step(self, delta: i32) -> Self {
        let styles = [Self::Original, Self::Enhanced, Self::Modern];
        styles[(self as i32 + delta.signum()).rem_euclid(3) as usize]
    }
}

impl std::fmt::Display for CameraStyle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ShadowQuality {
    Off,
    #[default]
    Medium,
    High,
}

impl ShadowQuality {
    pub fn step(self, delta: i32) -> Self {
        let choices = [Self::Off, Self::Medium, Self::High];
        choices[(self as i32 + delta.signum()).rem_euclid(3) as usize]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Medium => "Medium",
            Self::High => "High",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            "medium" => Some(Self::Medium),
            "high" => Some(Self::High),
            // Earlier builds stored a boolean under the same key.
            _ => parse_bool(value).map(|on| if on { Self::Medium } else { Self::Off }),
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum AtmosphericFog {
    Original,
    #[default]
    Enhanced,
}

impl AtmosphericFog {
    pub const ALL: [Self; 2] = [Self::Original, Self::Enhanced];

    pub fn label(self) -> &'static str {
        match self {
            Self::Original => "Original",
            Self::Enhanced => "Enhanced",
        }
    }

    pub fn config_value(self) -> &'static str {
        match self {
            Self::Original => "original",
            Self::Enhanced => "enhanced",
        }
    }

    pub fn parse_value(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "original" | "classic" | "off" => Some(Self::Original),
            "enhanced" | "on" => Some(Self::Enhanced),
            _ => None,
        }
    }

    pub fn step(self, delta: i32) -> Self {
        if delta == 0 {
            return self;
        }
        match self {
            Self::Original => Self::Enhanced,
            Self::Enhanced => Self::Original,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum DrawDistance {
    P100,
    #[default]
    P130,
    P150,
    P175,
    P200,
}

impl DrawDistance {
    pub const ALL: [Self; 5] = [
        Self::P100,
        Self::P130,
        Self::P150,
        Self::P175,
        Self::P200,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::P100 => "100%",
            Self::P130 => "130%",
            Self::P150 => "150%",
            Self::P175 => "175%",
            Self::P200 => "200%",
        }
    }

    pub fn config_value(self) -> &'static str {
        match self {
            Self::P100 => "100",
            Self::P130 => "130",
            Self::P150 => "150",
            Self::P175 => "175",
            Self::P200 => "200",
        }
    }

    pub fn limit_scale(self) -> f32 {
        match self {
            Self::P100 => 1.00,
            Self::P130 => 1.30,
            Self::P150 => 1.50,
            Self::P175 => 1.75,
            Self::P200 => 2.00,
        }
    }

    pub fn end_scale(self) -> f32 {
        match self {
            Self::P100 => 0.96,
            Self::P130 => 1.25,
            Self::P150 => 1.44,
            Self::P175 => 1.68,
            Self::P200 => 1.92,
        }
    }

    pub fn parse_value(s: &str) -> Option<Self> {
        match s.trim().trim_end_matches('%').trim() {
            "100" => Some(Self::P100),
            "130" => Some(Self::P130),
            "150" => Some(Self::P150),
            "175" => Some(Self::P175),
            "200" => Some(Self::P200),
            _ => None,
        }
    }

    pub fn step(self, delta: i32) -> Self {
        if delta == 0 {
            return self;
        }
        let idx = Self::ALL.iter().position(|&d| d == self).unwrap_or(1) as isize;
        let step = if delta > 0 { 1isize } else { -1isize };
        let next = (idx + step).rem_euclid(Self::ALL.len() as isize) as usize;
        Self::ALL[next]
    }
}

/// Valid bounce counts for path-traced indirect lighting.
pub const RT_BOUNCE_COUNTS: [u32; 6] = [0, 1, 2, 3, 4, 8];

/// Master Ray Tracing mode in Enhanced mode (locked off under `--original`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RayTracingMode {
    #[default]
    Off,
    DirectSun,
    Bounce,
}

impl RayTracingMode {
    pub const ALL: [Self; 3] = [Self::Off, Self::DirectSun, Self::Bounce];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::DirectSun => "Direct Sun",
            Self::Bounce => "Bounce",
        }
    }

    pub fn config_value(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::DirectSun => "direct_sun",
            Self::Bounce => "bounce",
        }
    }

    pub fn parse_value(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" | "0" | "false" | "original" => Some(Self::Off),
            "direct_sun" | "direct" | "sun" | "direct sun" => Some(Self::DirectSun),
            "bounce" | "on" | "1" | "true" => Some(Self::Bounce),
            _ => None,
        }
    }

    pub fn step(self, delta: i32) -> Self {
        if delta == 0 {
            return self;
        }
        let idx = Self::ALL.iter().position(|&v| v == self).unwrap_or(0) as isize;
        let step = if delta > 0 { 1isize } else { -1isize };
        Self::ALL[(idx + step).rem_euclid(Self::ALL.len() as isize) as usize]
    }
}

/// Bounce material response for path-traced lighting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RayTracingMaterial {
    Original,
    #[default]
    Corrected,
    Neutral,
}

impl RayTracingMaterial {
    pub const ALL: [Self; 3] = [Self::Original, Self::Corrected, Self::Neutral];

    pub fn label(self) -> &'static str {
        match self {
            Self::Original => "Original",
            Self::Corrected => "Corrected",
            Self::Neutral => "Neutral",
        }
    }

    pub fn config_value(self) -> &'static str {
        match self {
            Self::Original => "original",
            Self::Corrected => "corrected",
            Self::Neutral => "neutral",
        }
    }

    pub fn parse_value(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "original" => Some(Self::Original),
            "corrected" => Some(Self::Corrected),
            "neutral" => Some(Self::Neutral),
            _ => None,
        }
    }

    pub fn step(self, delta: i32) -> Self {
        if delta == 0 {
            return self;
        }
        let idx = Self::ALL.iter().position(|&v| v == self).unwrap_or(1) as isize;
        let step = if delta > 0 { 1isize } else { -1isize };
        Self::ALL[(idx + step).rem_euclid(Self::ALL.len() as isize) as usize]
    }
}

/// Shadow fill mode for path-traced indirect lighting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RayTracingFill {
    Off,
    Flat,
    #[default]
    Ao,
}

impl RayTracingFill {
    pub const ALL: [Self; 3] = [Self::Off, Self::Flat, Self::Ao];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Flat => "Flat",
            Self::Ao => "AO",
        }
    }

    pub fn config_value(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Flat => "flat",
            Self::Ao => "ao",
        }
    }

    pub fn parse_value(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" => Some(Self::Off),
            "flat" => Some(Self::Flat),
            "ao" | "occluded" => Some(Self::Ao),
            _ => None,
        }
    }

    pub fn step(self, delta: i32) -> Self {
        if delta == 0 {
            return self;
        }
        let idx = Self::ALL.iter().position(|&v| v == self).unwrap_or(2) as isize;
        let step = if delta > 0 { 1isize } else { -1isize };
        Self::ALL[(idx + step).rem_euclid(Self::ALL.len() as isize) as usize]
    }
}

/// Discrete shadow fill level choices (matching `--pt-fill` / `Shift+\`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RayTracingFillLevel {
    L0005,
    L001,
    #[default]
    L002,
    L004,
}

impl RayTracingFillLevel {
    pub const ALL: [Self; 4] = [Self::L0005, Self::L001, Self::L002, Self::L004];

    pub fn value(self) -> f32 {
        match self {
            Self::L0005 => 0.005,
            Self::L001 => 0.01,
            Self::L002 => 0.02,
            Self::L004 => 0.04,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::L0005 => "0.005",
            Self::L001 => "0.01",
            Self::L002 => "0.02",
            Self::L004 => "0.04",
        }
    }

    pub fn from_f32(v: f32) -> Self {
        *Self::ALL
            .iter()
            .min_by(|a, b| (a.value() - v).abs().total_cmp(&(b.value() - v).abs()))
            .unwrap_or(&Self::L002)
    }

    pub fn parse_value(s: &str) -> Option<Self> {
        let v = s.trim().parse::<f32>().ok()?;
        (0.001..=0.1).contains(&v).then(|| Self::from_f32(v))
    }

    pub fn step(self, delta: i32) -> Self {
        if delta == 0 {
            return self;
        }
        let idx = Self::ALL.iter().position(|&v| v == self).unwrap_or(2) as isize;
        let step = if delta > 0 { 1isize } else { -1isize };
        Self::ALL[(idx + step).rem_euclid(Self::ALL.len() as isize) as usize]
    }
}

/// Discrete local-light reach multipliers (matching `--pt-light-range`, default `8x`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RayTracingLightReach {
    X1,
    X2,
    X4,
    #[default]
    X8,
    X12,
    X16,
}

impl RayTracingLightReach {
    pub const ALL: [Self; 6] = [
        Self::X1,
        Self::X2,
        Self::X4,
        Self::X8,
        Self::X12,
        Self::X16,
    ];

    pub fn value(self) -> f32 {
        match self {
            Self::X1 => 1.0,
            Self::X2 => 2.0,
            Self::X4 => 4.0,
            Self::X8 => 8.0,
            Self::X12 => 12.0,
            Self::X16 => 16.0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::X1 => "1x",
            Self::X2 => "2x",
            Self::X4 => "4x",
            Self::X8 => "8x",
            Self::X12 => "12x",
            Self::X16 => "16x",
        }
    }

    pub fn from_f32(v: f32) -> Self {
        *Self::ALL
            .iter()
            .min_by(|a, b| (a.value() - v).abs().total_cmp(&(b.value() - v).abs()))
            .unwrap_or(&Self::X8)
    }

    pub fn parse_value(s: &str) -> Option<Self> {
        let v = s.trim().trim_end_matches(['x', 'X']).trim().parse::<f32>().ok()?;
        (1.0..=16.0).contains(&v).then(|| Self::from_f32(v))
    }

    pub fn step(self, delta: i32) -> Self {
        if delta == 0 {
            return self;
        }
        let idx = Self::ALL.iter().position(|&v| v == self).unwrap_or(3) as isize;
        let step = if delta > 0 { 1isize } else { -1isize };
        Self::ALL[(idx + step).rem_euclid(Self::ALL.len() as isize) as usize]
    }
}

/// Discrete local-light intensity multipliers (matching `--pt-light-power`, default `1x`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RayTracingLightPower {
    X05,
    #[default]
    X1,
    X15,
    X2,
    X4,
}

impl RayTracingLightPower {
    pub const ALL: [Self; 5] = [
        Self::X05,
        Self::X1,
        Self::X15,
        Self::X2,
        Self::X4,
    ];

    pub fn value(self) -> f32 {
        match self {
            Self::X05 => 0.5,
            Self::X1 => 1.0,
            Self::X15 => 1.5,
            Self::X2 => 2.0,
            Self::X4 => 4.0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::X05 => "0.5x",
            Self::X1 => "1x",
            Self::X15 => "1.5x",
            Self::X2 => "2x",
            Self::X4 => "4x",
        }
    }

    pub fn from_f32(v: f32) -> Self {
        *Self::ALL
            .iter()
            .min_by(|a, b| (a.value() - v).abs().total_cmp(&(b.value() - v).abs()))
            .unwrap_or(&Self::X1)
    }

    pub fn parse_value(s: &str) -> Option<Self> {
        let v = s.trim().trim_end_matches(['x', 'X']).trim().parse::<f32>().ok()?;
        (0.0..=16.0).contains(&v).then(|| Self::from_f32(v))
    }

    pub fn step(self, delta: i32) -> Self {
        if delta == 0 {
            return self;
        }
        let idx = Self::ALL.iter().position(|&v| v == self).unwrap_or(1) as isize;
        let step = if delta > 0 { 1isize } else { -1isize };
        Self::ALL[(idx + step).rem_euclid(Self::ALL.len() as isize) as usize]
    }
}

/// Steps `rt_bounces` through [`RT_BOUNCE_COUNTS`].
pub fn step_rt_bounces(current: u32, delta: i32) -> u32 {
    if delta == 0 {
        return current;
    }
    let idx = RT_BOUNCE_COUNTS.iter().position(|&n| n == current).unwrap_or(1) as isize;
    let step = if delta > 0 { 1isize } else { -1isize };
    RT_BOUNCE_COUNTS[(idx + step).rem_euclid(RT_BOUNCE_COUNTS.len() as isize) as usize]
}

/// Volumetric fog grid quality. Experimental is reserved for explicit CLI or
/// configuration use and is not part of the normal settings cycle.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Default, Hash)]
pub enum FogQuality {
    #[default]
    Off,
    Medium,
    High,
    Ultra,
    Experimental,
}

impl FogQuality {
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Medium => "Medium",
            Self::High => "High",
            Self::Ultra => "Ultra",
            Self::Experimental => "Experimental",
        }
    }

    pub fn parse_value(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "off" => Some(Self::Off),
            "medium" => Some(Self::Medium),
            "high" => Some(Self::High),
            "ultra" => Some(Self::Ultra),
            "experimental" => Some(Self::Experimental),
            _ => None,
        }
    }

    pub fn step(self, delta: i32) -> Self {
        const CYCLE: [FogQuality; 4] = [FogQuality::Off, FogQuality::Medium, FogQuality::High, FogQuality::Ultra];
        if delta == 0 {
            return self;
        }
        let index = CYCLE.iter().position(|&quality| quality == self).unwrap_or(0) as isize;
        let step = if delta > 0 { 1 } else { -1 };
        CYCLE[(index + step).rem_euclid(CYCLE.len() as isize) as usize]
    }
}

/// Persisted M7-only settings written to `kq8r.cfg`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kq8rSettings {
    pub display_mode: DisplayMode,
    pub resolution: Option<[u32; 2]>,
    pub anti_aliasing: AntiAliasing,
    pub anisotropic: Anisotropic,
    /// Interact, draw/sheathe and return item (virtual key codes).
    pub modern_keys: [u32; 3],
    pub fps_limit: FpsLimit,
    pub smooth_animations: bool,
    pub smooth_join_ms: u32,
    pub widescreen_hud: bool,
    pub improved_shadows: ShadowQuality,
    pub atmospheric_fog: AtmosphericFog,
    pub draw_distance: DrawDistance,
    pub height_fog: bool,
    /// Third-person camera preference in Enhanced mode.
    pub camera_style: CameraStyle,
    /// Whether the M7 enhanced 1st-person camera is enabled.
    pub enhanced_1p_camera: bool,
    /// Mouse look speed as a percentage of the default.
    pub first_person_sensitivity: i32,
    /// Ray Tracing submenu settings (path-tracing branch; ignored in `--original`).
    pub rt_mode: RayTracingMode,
    pub rt_bounces: u32,
    pub rt_material: RayTracingMaterial,
    pub rt_indirect_filter: bool,
    pub rt_local_lights: bool,
    pub rt_light_reach: RayTracingLightReach,
    pub rt_light_power: RayTracingLightPower,
    pub rt_shadow_fill: RayTracingFill,
    pub rt_shadow_fill_level: RayTracingFillLevel,
    pub rt_water_reflections: bool,
    pub rt_metal_highlights: bool,
    pub rt_plate_scales: bool,
    pub rt_stats_overlay: bool,
    pub rt_fog: FogQuality,
    pub rt_fog_density: u16,
    pub rt_fog_ground: bool,
    pub rt_fog_sun: bool,
    pub rt_fog_local: bool,
    pub rt_fog_interactive: bool,
}

impl Default for Kq8rSettings {
    fn default() -> Self {
        Kq8rSettings {
            display_mode: DisplayMode::Windowed,
            resolution: None,
            anti_aliasing: AntiAliasing::Off,
            anisotropic: Anisotropic::default(),
            modern_keys: [69, 70, 88],
            fps_limit: FpsLimit::Unlimited,
            smooth_animations: false,
            smooth_join_ms: DEFAULT_SMOOTH_JOIN_MS,
            widescreen_hud: false,
            improved_shadows: ShadowQuality::default(),
            atmospheric_fog: AtmosphericFog::default(),
            draw_distance: DrawDistance::default(),
            height_fog: true,
            camera_style: CameraStyle::Original,
            enhanced_1p_camera: false,
            first_person_sensitivity: DEFAULT_FIRST_PERSON_SENSITIVITY,
            rt_mode: RayTracingMode::default(),
            rt_bounces: 1,
            rt_material: RayTracingMaterial::default(),
            rt_indirect_filter: true,
            rt_local_lights: true,
            rt_light_reach: RayTracingLightReach::default(),
            rt_light_power: RayTracingLightPower::default(),
            rt_shadow_fill: RayTracingFill::default(),
            rt_shadow_fill_level: RayTracingFillLevel::default(),
            rt_water_reflections: false,
            rt_metal_highlights: true,
            rt_plate_scales: true,
            rt_stats_overlay: true,
            rt_fog: FogQuality::Off,
            rt_fog_density: 100,
            rt_fog_ground: true,
            rt_fog_sun: true,
            rt_fog_local: true,
            rt_fog_interactive: false,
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
                "anti_aliasing" => {
                    if let Some(aa) = AntiAliasing::ALL.into_iter().find(|a| a.label().eq_ignore_ascii_case(val)) {
                        s.anti_aliasing = aa;
                    }
                }
                "anisotropic" => {
                    if let Ok(level) = val.parse() {
                        if Anisotropic::CHOICES.contains(&level) { s.anisotropic = Anisotropic { level }; }
                    }
                }
                "modern_keys" => {
                    let keys: Vec<_> = val.split(',').map(|v| v.trim().parse::<u32>()).collect::<Result<_,_>>().unwrap_or_default();
                    if let [a,b,c] = keys[..] {
                        if a != b && a != c && b != c && keys.iter().all(|&k| crate::submenus::bindable_key_info(k).is_some()) {
                            s.modern_keys = [a,b,c];
                        }
                    }
                }
                "resolution" => {
                    s.resolution = val.split_once('x').and_then(|(w,h)| {
                        let size = [w.parse().ok()?, h.parse().ok()?];
                        crate::resolution::valid(size).then_some(size)
                    });
                }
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
                "improved_shadows" => {
                    if let Some(quality) = ShadowQuality::parse(val) {
                        s.improved_shadows = quality;
                    }
                }
                "atmospheric_fog" => {
                    if let Some(fog) = AtmosphericFog::parse_value(val) {
                        s.atmospheric_fog = fog;
                    }
                }
                "draw_distance" => {
                    if let Some(dist) = DrawDistance::parse_value(val) {
                        s.draw_distance = dist;
                    }
                }
                "height_fog" => {
                    if let Some(b) = parse_bool(val) {
                        s.height_fog = b;
                    }
                }
                "widescreen_hud" => {
                    if let Some(b) = parse_bool(val) {
                        s.widescreen_hud = b;
                    }
                }
                "camera_style" => {
                    s.camera_style = match val.to_ascii_lowercase().as_str() {
                        "original" => CameraStyle::Original,
                        "enhanced" => CameraStyle::Enhanced,
                        "modern" => CameraStyle::Modern,
                        _ => s.camera_style,
                    };
                }
                "enhanced_3p_camera" => {
                    if let Some(b) = parse_bool(val) {
                        s.camera_style = if b { CameraStyle::Enhanced } else { CameraStyle::Original };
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
                "rt_mode" => {
                    if let Some(m) = RayTracingMode::parse_value(val) {
                        s.rt_mode = m;
                    }
                }
                "rt_bounces" => {
                    if let Ok(n) = val.parse::<u32>() {
                        if RT_BOUNCE_COUNTS.contains(&n) {
                            s.rt_bounces = n;
                        }
                    }
                }
                "rt_material" => {
                    if let Some(m) = RayTracingMaterial::parse_value(val) {
                        s.rt_material = m;
                    }
                }
                "rt_indirect_filter" => {
                    if let Some(b) = parse_bool(val) {
                        s.rt_indirect_filter = b;
                    }
                }
                "rt_local_lights" => {
                    if let Some(b) = parse_bool(val) {
                        s.rt_local_lights = b;
                    }
                }
                "rt_light_reach" => {
                    if let Some(r) = RayTracingLightReach::parse_value(val) {
                        s.rt_light_reach = r;
                    }
                }
                "rt_light_power" => {
                    if let Some(p) = RayTracingLightPower::parse_value(val) {
                        s.rt_light_power = p;
                    }
                }
                "rt_shadow_fill" => {
                    if let Some(f) = RayTracingFill::parse_value(val) {
                        s.rt_shadow_fill = f;
                    }
                }
                "rt_shadow_fill_level" => {
                    if let Some(l) = RayTracingFillLevel::parse_value(val) {
                        s.rt_shadow_fill_level = l;
                    }
                }
                "rt_water_reflections" => {
                    if let Some(b) = parse_bool(val) {
                        s.rt_water_reflections = b;
                    }
                }
                "rt_metal_highlights" => {
                    if let Some(b) = parse_bool(val) {
                        s.rt_metal_highlights = b;
                    }
                }
                "rt_plate_scales" => {
                    if let Some(b) = parse_bool(val) {
                        s.rt_plate_scales = b;
                    }
                }
                "rt_stats_overlay" => {
                    if let Some(b) = parse_bool(val) {
                        s.rt_stats_overlay = b;
                    }
                }
                "rt_fog" => {
                    if let Some(quality) = FogQuality::parse_value(val) {
                        s.rt_fog = quality;
                    }
                }
                "rt_fog_density" => {
                    if let Ok(density) = val.parse::<u16>() {
                        if (25..=200).contains(&density) && density % 25 == 0 {
                            s.rt_fog_density = density;
                        }
                    }
                }
                "rt_fog_ground" => {
                    if let Some(enabled) = parse_bool(val) {
                        s.rt_fog_ground = enabled;
                    }
                }
                "rt_fog_sun" => {
                    if let Some(enabled) = parse_bool(val) {
                        s.rt_fog_sun = enabled;
                    }
                }
                "rt_fog_interactive" => {
                    if let Some(enabled) = parse_bool(val) {
                        s.rt_fog_interactive = enabled;
                    }
                }
                "rt_fog_local" => {
                    if let Some(enabled) = parse_bool(val) {
                        s.rt_fog_local = enabled;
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
             anti_aliasing = {}\r\n\
             anisotropic = {}\r\n\
             modern_keys = {},{},{}\r\n\
             resolution = {}\r\n\
             display_mode = {}\r\n\
             fps_limit = {}\r\n\
             smooth_animations = {}\r\n\
             smooth_join_ms = {}\r\n\
             improved_shadows = {}\r\n\
             atmospheric_fog = {}\r\n\
             draw_distance = {}\r\n\
             height_fog = {}\r\n\
             widescreen_hud = {}\r\n\
             camera_style = {}\r\n\
             enhanced_1p_camera = {}\r\n\
             first_person_sensitivity = {}\r\n\
             rt_mode = {}\r\n\
             rt_bounces = {}\r\n\
             rt_material = {}\r\n\
             rt_indirect_filter = {}\r\n\
             rt_local_lights = {}\r\n\
             rt_light_reach = {}\r\n\
             rt_light_power = {}\r\n\
             rt_shadow_fill = {}\r\n\
             rt_shadow_fill_level = {}\r\n\
             rt_water_reflections = {}\r\n\
             rt_metal_highlights = {}\r\n\
             rt_plate_scales = {}\r\n\
             rt_stats_overlay = {}\r\n\
             rt_fog = {}\r\n\
             rt_fog_density = {}\r\n\
             rt_fog_ground = {}\r\n\
             rt_fog_sun = {}\r\n\
             rt_fog_local = {}\r\n\
             rt_fog_interactive = {}\r\n",
            self.anti_aliasing.label(), self.anisotropic.level,
            self.modern_keys[0], self.modern_keys[1], self.modern_keys[2],
            self.resolution.map_or_else(|| "default".to_string(), |[w,h]| format!("{w}x{h}")),
            self.display_mode.config_value(),
            self.fps_limit.config_value(),
            self.smooth_animations,
            self.smooth_join_ms.min(2000),
            self.improved_shadows.label().to_ascii_lowercase(),
            self.atmospheric_fog.config_value(),
            self.draw_distance.config_value(),
            if self.height_fog { "on" } else { "off" },
            self.widescreen_hud,
            self.camera_style,
            self.enhanced_1p_camera,
            self.first_person_sensitivity.clamp(MIN_FIRST_PERSON_SENSITIVITY, MAX_FIRST_PERSON_SENSITIVITY),
            self.rt_mode.config_value(),
            self.rt_bounces,
            self.rt_material.config_value(),
            if self.rt_indirect_filter { "on" } else { "off" },
            if self.rt_local_lights { "on" } else { "off" },
            self.rt_light_reach.label(),
            self.rt_light_power.label(),
            self.rt_shadow_fill.config_value(),
            self.rt_shadow_fill_level.label(),
            if self.rt_water_reflections { "on" } else { "off" },
            if self.rt_metal_highlights { "on" } else { "off" },
            if self.rt_plate_scales { "on" } else { "off" },
            if self.rt_stats_overlay { "on" } else { "off" },
            self.rt_fog.label().to_ascii_lowercase(),
            self.rt_fog_density.clamp(25, 200) / 25 * 25,
            if self.rt_fog_ground { "on" } else { "off" },
            if self.rt_fog_sun { "on" } else { "off" },
            if self.rt_fog_local { "on" } else { "off" },
            if self.rt_fog_interactive { "on" } else { "off" },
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
        assert_eq!(s.improved_shadows, ShadowQuality::Medium);
        assert_eq!(s.atmospheric_fog, AtmosphericFog::Enhanced);
        assert_eq!(s.rt_fog, FogQuality::Off);
        assert_eq!(s.rt_fog_density, 100);
        assert!(s.rt_fog_ground && s.rt_fog_sun && s.rt_fog_local);
        assert!(!s.rt_fog_interactive);
        assert_eq!(s.draw_distance, DrawDistance::P130);
        assert!(s.height_fog);
        assert_eq!(Kq8rSettings::parse(b"widescreen_hud = true").improved_shadows, ShadowQuality::Medium);
        assert_eq!(s.camera_style, CameraStyle::Original);
        assert!(!s.enhanced_1p_camera);
        assert_eq!(s.first_person_sensitivity, 100);
        assert_eq!(DEFAULT_WINDOW_WIDTH * 3, DEFAULT_WINDOW_HEIGHT * 4);
    }

    #[test]
    fn volumetric_fog_quality_density_and_switches_round_trip() {
        use FogQuality::*;
        assert_eq!(Off.label(), "Off");
        assert_eq!(Experimental.label(), "Experimental");
        assert_eq!(Off.step(-1), Ultra);
        assert_eq!(Ultra.step(1), Off);
        assert_eq!(Medium.step(0), Medium);
        assert_eq!(Experimental.step(1), Medium);
        assert_eq!(FogQuality::parse_value("experimental"), Some(Experimental));
        assert_eq!(FogQuality::parse_value("unknown"), None);

        let settings = Kq8rSettings::parse(
            b"rt_fog = experimental\nrt_fog_density = 175\nrt_fog_ground = off\nrt_fog_sun = false\nrt_fog_local = yes\n",
        );
        assert_eq!(settings.rt_fog, Experimental);
        assert_eq!(settings.rt_fog_density, 175);
        assert!(!settings.rt_fog_ground);
        assert!(!settings.rt_fog_sun);
        assert!(settings.rt_fog_local);
        assert!(!settings.rt_fog_interactive);
        assert_eq!(Kq8rSettings::parse(settings.format().as_bytes()), settings);

        for value in ["24", "26", "201", "invalid"] {
            let config = format!("rt_fog_density = {value}");
            assert_eq!(Kq8rSettings::parse(config.as_bytes()).rt_fog_density, 100);
        }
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
    fn camera_launch_names_still_obey_original() {
        for (name, style) in [("classic",CameraStyle::Original), ("Original",CameraStyle::Original),
            ("orbit",CameraStyle::Enhanced), ("enhanced",CameraStyle::Enhanced), ("Modern",CameraStyle::Modern)] {
            let parsed = CameraStyle::launch_value(name).unwrap();
            assert_eq!(parsed.for_mode(GameMode::Enhanced),style);
            assert_eq!(parsed.for_mode(GameMode::Original),CameraStyle::Original);
        }
        assert_eq!(CameraStyle::launch_value("unknown"),None);
    }

    #[test]
    fn camera_styles_round_trip_and_original_launch_overrides_every_style() {
        for style in [CameraStyle::Original, CameraStyle::Enhanced, CameraStyle::Modern] {
            let settings = Kq8rSettings { camera_style: style, ..Default::default() };
            let loaded = Kq8rSettings::parse(settings.format().as_bytes());
            assert_eq!(loaded.camera_style.for_mode(GameMode::Enhanced), style);
            assert_eq!(loaded.camera_style.for_mode(GameMode::Original), CameraStyle::Original);
            assert_eq!(style.step(1).step(-1), style);
        }
    }

    #[test]
    fn shadow_quality_migrates_booleans_and_round_trips() {
        use ShadowQuality::*;
        for (value, expected) in [("on", Medium), ("true", Medium), ("false", Off), ("0", Off),
                                  ("medium", Medium), ("High", High), ("unknown", Medium)] {
            let cfg = Kq8rSettings::parse(format!("improved_shadows = {value}").as_bytes());
            assert_eq!(cfg.improved_shadows, expected);
            assert_eq!(Kq8rSettings::parse(cfg.format().as_bytes()), cfg);
        }
    }

    #[test]
    fn atmospheric_fog_and_draw_distance_step_parse_and_round_trip() {
        assert_eq!(AtmosphericFog::Enhanced.step(1), AtmosphericFog::Original);
        assert_eq!(AtmosphericFog::Original.step(-1), AtmosphericFog::Enhanced);
        assert_eq!(AtmosphericFog::Enhanced.step(0), AtmosphericFog::Enhanced);
        assert_eq!(AtmosphericFog::parse_value("original"), Some(AtmosphericFog::Original));
        assert_eq!(AtmosphericFog::parse_value("enhanced"), Some(AtmosphericFog::Enhanced));
        assert_eq!(AtmosphericFog::parse_value("unknown"), None);

        assert_eq!(DrawDistance::P100.step(1), DrawDistance::P130);
        assert_eq!(DrawDistance::P200.step(1), DrawDistance::P100);
        assert_eq!(DrawDistance::P100.step(-1), DrawDistance::P200);
        assert_eq!(DrawDistance::P150.step(0), DrawDistance::P150);
        assert_eq!(DrawDistance::P100.limit_scale(), 1.00);
        assert_eq!(DrawDistance::P130.limit_scale(), 1.30);
        assert_eq!(DrawDistance::P150.limit_scale(), 1.50);
        assert_eq!(DrawDistance::P175.limit_scale(), 1.75);
        assert_eq!(DrawDistance::P200.limit_scale(), 2.00);
        assert_eq!(DrawDistance::P100.end_scale(), 0.96);
        assert_eq!(DrawDistance::P130.end_scale(), 1.25);
        assert_eq!(DrawDistance::P150.end_scale(), 1.44);
        assert_eq!(DrawDistance::P175.end_scale(), 1.68);
        assert_eq!(DrawDistance::P200.end_scale(), 1.92);
        assert_eq!(DrawDistance::parse_value("175%"), Some(DrawDistance::P175));
        assert_eq!(DrawDistance::parse_value("150"), Some(DrawDistance::P150));
        assert_eq!(DrawDistance::parse_value("999"), None);

        let cfg = Kq8rSettings::parse(b"atmospheric_fog = original\ndraw_distance = 175%\nheight_fog = off\n");
        assert_eq!(cfg.atmospheric_fog, AtmosphericFog::Original);
        assert_eq!(cfg.draw_distance, DrawDistance::P175);
        assert!(!cfg.height_fog);
        assert_eq!(Kq8rSettings::parse(cfg.format().as_bytes()), cfg);
    }

    #[test]
    fn parse_and_format_round_trip() {
        let original = Kq8rSettings {
            display_mode: DisplayMode::Borderless,
            resolution: Some([1280, 720]),
            anti_aliasing: AntiAliasing::Fxaa,
            anisotropic: Anisotropic { level: 16 },
            modern_keys: [74,75,76],
            fps_limit: FpsLimit::Cap60,
            smooth_animations: true,
            smooth_join_ms: 250,
            widescreen_hud: true,
            improved_shadows: ShadowQuality::Off,
            atmospheric_fog: AtmosphericFog::Original,
            draw_distance: DrawDistance::P175,
            height_fog: false,
            camera_style: CameraStyle::Original,
            enhanced_1p_camera: true,
            first_person_sensitivity: 135,
            rt_mode: RayTracingMode::Bounce,
            rt_bounces: 4,
            rt_material: RayTracingMaterial::Neutral,
            rt_indirect_filter: false,
            rt_local_lights: false,
            rt_light_reach: RayTracingLightReach::X4,
            rt_light_power: RayTracingLightPower::X2,
            rt_shadow_fill: RayTracingFill::Flat,
            rt_shadow_fill_level: RayTracingFillLevel::L004,
            rt_water_reflections: true,
            rt_metal_highlights: false,
            rt_plate_scales: false,
            rt_stats_overlay: false,
            rt_fog: FogQuality::High,
            rt_fog_density: 125,
            rt_fog_ground: false,
            rt_fog_sun: true,
            rt_fog_local: false,
            rt_fog_interactive: true,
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
        assert_eq!(parsed.camera_style, CameraStyle::Enhanced);
        assert!(!parsed.enhanced_1p_camera);
        assert_eq!(parsed.first_person_sensitivity, 100);
    }

    #[test]
    fn first_person_sensitivity_keeps_config_values_in_slider_range() {
        for (input, expected) in [("invalid", 100), ("-1", 25), ("201", 200)] {
            let config = format!("first_person_sensitivity = {input}");
            assert_eq!(Kq8rSettings::parse(config.as_bytes()).first_person_sensitivity, expected);
        }
    }

    #[test]
    fn sensitivity_slider_round_trips_every_step() {
        for value in (25..=200).step_by(5) {
            assert_eq!(first_person_sensitivity_from_slider(first_person_sensitivity_to_slider(value)), value);
        }
    }
}
