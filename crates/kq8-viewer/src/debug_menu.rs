//! In-game visual debug menu (`F10`, or `Escape` / Close button to close).
//!
//! Our own developer tool, not from the original game: lists every item from
//! `GAME/Kq/Invinfo.itl` grouped into categories, renders each item's real
//! `8Gui` icon bitmap when available (falling back to a short monogram badge
//! when the file lists `IDBMP_TODO` or has no bitmap), gives the item to
//! Connor on click, and provides quick buttons to toggle AI, God mode,
//! Hidden objects, and to grant/explore the Magic Map and unlock teleports.

use std::collections::HashMap;

use bevy::asset::RenderAssetUsages;
use bevy::image::ImageSampler;
use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollUnit};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::ui::{ComputedNode, UiGlobalTransform};
use bevy::window::PrimaryWindow;
use kq8_data::items::ItemType;

use crate::connor_view::ConnorSim;
use crate::door_view::{AiLabel, DoorSim, GodLabel};
use crate::ground_haze::GroundMaterial;
use crate::gui_view::Gui;
use crate::object_light::{HazeLabel, ObjectLight};
use crate::terrain_view::{FloorLabel, FloorView, GroundPart, HLabel, HiddenObjectsShown, ShownWithH};
use crate::world_build::{self, Persistent, WorldChange};
use crate::Shared;

/// Items in `QuestItem` that are internal HUD/logo entries rather than real
/// quest items; kept visible under `Other` and `All`.
const INTERNAL_QUEST_ITEMS: [&str; 5] = [
    "INVITEM_HookDown",
    "INVITEM_HookUp",
    "INVITEM_SpinningMask",
    "INVITEM_Logo1",
    "INVITEM_Logo2",
];

/// Items in armor categories that are internal placeholders rather than real
/// armor; kept visible under `Other` and `All`.
const INTERNAL_ARMOR_ITEMS: [&str; 2] = ["INVITEM_NoArmor", "INVITEM_BirthdaySuit"];

/// Colors used across the debug menu UI.
const BACKDROP_BG: Color = Color::srgba(0.04, 0.05, 0.08, 0.78);
const MODAL_BG: Color = Color::srgb(0.11, 0.13, 0.17);
const MODAL_BORDER: Color = Color::srgb(0.32, 0.38, 0.48);
const GRID_BG: Color = Color::srgb(0.07, 0.09, 0.12);
const TILE_BG: Color = Color::srgb(0.14, 0.17, 0.23);
const TILE_HOVER_BG: Color = Color::srgb(0.22, 0.28, 0.38);
const TILE_PRESS_BG: Color = Color::srgb(0.18, 0.36, 0.30);
const TILE_BORDER: Color = Color::srgb(0.25, 0.30, 0.39);
const PLACEHOLDER_BG: Color = Color::srgb(0.20, 0.23, 0.30);
const TAB_BG: Color = Color::srgb(0.17, 0.20, 0.26);
const TAB_HOVER_BG: Color = Color::srgb(0.25, 0.30, 0.39);
const TAB_ACTIVE_BG: Color = Color::srgb(0.28, 0.44, 0.66);
const TAB_BORDER: Color = Color::srgb(0.34, 0.40, 0.50);
const TAB_ACTIVE_BORDER: Color = Color::srgb(0.58, 0.76, 0.98);
const ACTION_MAP_BG: Color = Color::srgb(0.22, 0.31, 0.56);
const ACTION_MAP_HOVER_BG: Color = Color::srgb(0.30, 0.41, 0.70);
const ACTION_CLOSE_BG: Color = Color::srgb(0.42, 0.19, 0.21);
const ACTION_CLOSE_HOVER_BG: Color = Color::srgb(0.56, 0.24, 0.27);
const TOGGLE_ON_GREEN: Color = Color::srgb(0.18, 0.42, 0.28);
const TOGGLE_OFF_AMBER: Color = Color::srgb(0.55, 0.36, 0.14);
const TOGGLE_NEUTRAL: Color = Color::srgb(0.20, 0.23, 0.29);
const TOGGLE_GOLD: Color = Color::srgb(0.58, 0.46, 0.12);
const TOGGLE_CYAN: Color = Color::srgb(0.14, 0.43, 0.48);
const TEXT_MAIN: Color = Color::srgb(0.94, 0.95, 0.97);
const TEXT_MUTED: Color = Color::srgb(0.68, 0.73, 0.80);
const TEXT_STATUS: Color = Color::srgb(0.96, 0.84, 0.46);

/// Categories shown as tabs in the debug menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DebugCategory {
    #[default]
    Quest,
    Weapons,
    Armor,
    Consumables,
    Tools,
    Other,
    All,
}

impl DebugCategory {
    pub const ALL: [DebugCategory; 7] = [
        DebugCategory::Quest,
        DebugCategory::Weapons,
        DebugCategory::Armor,
        DebugCategory::Consumables,
        DebugCategory::Tools,
        DebugCategory::Other,
        DebugCategory::All,
    ];

    pub fn label(self) -> &'static str {
        match self {
            DebugCategory::Quest => "Quest Items",
            DebugCategory::Weapons => "Weapons",
            DebugCategory::Armor => "Armor",
            DebugCategory::Consumables => "Consumables",
            DebugCategory::Tools => "Tools & Gear",
            DebugCategory::Other => "Other",
            DebugCategory::All => "All",
        }
    }

    pub fn matches(self, item: &ItemType) -> bool {
        match self {
            DebugCategory::All => true,
            DebugCategory::Other => classify_primary(item) == DebugCategory::Other,
            other => classify_primary(item) == other,
        }
    }
}

/// Assigns each item type in `Invinfo.itl` to exactly one primary category
/// (so every item appears in one tab and in `All`).
fn classify_primary(item: &ItemType) -> DebugCategory {
    let cat = item.category.as_str();
    if cat.eq_ignore_ascii_case("QuestItem") || cat.eq_ignore_ascii_case("MaskPiece") {
        if INTERNAL_QUEST_ITEMS.iter().any(|n| n.eq_ignore_ascii_case(&item.name)) {
            DebugCategory::Other
        } else {
            DebugCategory::Quest
        }
    } else if cat.eq_ignore_ascii_case("ShortWeapon") || cat.eq_ignore_ascii_case("LongWeapon") {
        if item.picture.eq_ignore_ascii_case("IDBMP_TODO") || item.name.eq_ignore_ascii_case("INVITEM_NoRanged") {
            DebugCategory::Other
        } else {
            DebugCategory::Weapons
        }
    } else if matches!(
        cat,
        "Armor" | "FullArmor" | "GodArmor" | "UnderArmor" | "Helmet" | "Gloves" | "FootWear"
    ) {
        if INTERNAL_ARMOR_ITEMS.iter().any(|n| n.eq_ignore_ascii_case(&item.name)) {
            DebugCategory::Other
        } else {
            DebugCategory::Armor
        }
    } else if cat.eq_ignore_ascii_case("HealthItem") {
        DebugCategory::Consumables
    } else if matches!(cat, "Money" | "MagicMap" | "Rope" | "Rock") {
        DebugCategory::Tools
    } else {
        DebugCategory::Other
    }
}

/// Formats an `IDName` (e.g. `INVITEM_RingOfDeadHero`) into a readable label
/// (e.g. `"Ring Of Dead Hero"`).
pub fn format_item_name(id_name: &str) -> String {
    let stripped = id_name.strip_prefix("INVITEM_").unwrap_or(id_name);
    if stripped.is_empty() {
        return id_name.to_string();
    }
    let chars: Vec<char> = stripped.chars().collect();
    let mut out = String::with_capacity(stripped.len() + 6);
    for (i, &ch) in chars.iter().enumerate() {
        if i > 0 {
            let prev = chars[i - 1];
            let next = chars.get(i + 1).copied();
            let boundary = (ch.is_ascii_uppercase() && (prev.is_ascii_lowercase() || prev.is_ascii_digit() || next.is_some_and(|n| n.is_ascii_lowercase())))
                || (ch.is_ascii_digit() && prev.is_ascii_alphabetic())
                || (ch.is_ascii_alphabetic() && prev.is_ascii_digit());
            if boundary && !out.ends_with(' ') {
                out.push(' ');
            }
        }
        if i == 0 {
            out.extend(ch.to_uppercase());
        } else if ch == '_' {
            out.push(' ');
        } else {
            out.push(ch);
        }
    }
    out
}

/// Default quantity granted when clicking an item tile.
pub fn default_give_qty(item: &ItemType) -> i64 {
    if item.category.eq_ignore_ascii_case("Money") {
        100
    } else if item.category.eq_ignore_ascii_case("Rock") {
        5
    } else {
        1
    }
}

/// Short 2–3 character fallback badge for items without a bitmap icon.
pub fn item_monogram(id_name: &str) -> String {
    let formatted = format_item_name(id_name);
    let words: Vec<&str> = formatted.split_whitespace().collect();
    let raw: String = if words.len() >= 2 {
        words.iter().filter_map(|w| w.chars().next()).take(3).collect()
    } else {
        formatted.chars().take(3).collect()
    };
    raw.to_ascii_uppercase()
}

/// State and entity handles for the in-game visual debug menu.
#[derive(Resource, Default)]
pub struct DebugMenu {
    pub open: bool,
    category: DebugCategory,
    status: String,
    root: Option<Entity>,
    grid: Option<Entity>,
    /// Cached RGBA icon textures for the current world's palette.
    icon_cache: HashMap<String, Option<Handle<Image>>>,
}

impl DebugMenu {
    fn close(&mut self, commands: &mut Commands) {
        self.open = false;
        self.grid = None;
        if let Some(root) = self.root.take() {
            commands.entity(root).despawn();
        }
    }

    fn clear_cache(&mut self) {
        self.icon_cache.clear();
    }

    fn icon_for(&mut self, item: &ItemType, gui: Option<&mut Gui>, images: &mut Assets<Image>) -> Option<Handle<Image>> {
        let key = item.name.to_ascii_lowercase();
        if let Some(cached) = self.icon_cache.get(&key) {
            return cached.clone();
        }
        let rgba = gui.and_then(|g| {
            if item.category.eq_ignore_ascii_case("MagicMap") {
                g.item_icon_rgba(&item.picture).or_else(|| g.map_icon_rgba())
            } else {
                g.item_icon_rgba(&item.picture)
            }
        });
        let handle = rgba.map(|(w, h, bytes)| {
            let mut image = Image::new(
                Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                TextureDimension::D2,
                bytes,
                TextureFormat::Rgba8UnormSrgb,
                RenderAssetUsages::default(),
            );
            image.sampler = ImageSampler::nearest();
            images.add(image)
        });
        self.icon_cache.insert(key, handle.clone());
        handle
    }
}

#[derive(Component)]
struct DebugMenuRoot;

#[derive(Component)]
pub struct DebugMenuScroll;

#[derive(Component)]
pub struct DebugMenuGrid;

#[derive(Component)]
pub struct DebugMenuStatusText;

#[derive(Component, Clone)]
pub enum DebugMenuAction {
    Close,
    ToggleAi,
    ToggleGod,
    ToggleHidden,
    ToggleHaze,
    CycleFloor,
    UnlockMap,
    SelectCategory(DebugCategory),
    GiveItem(String),
}

#[derive(Component)]
pub struct DebugToggleLabel(DebugToggleKind);

#[derive(Clone, Copy)]
enum DebugToggleKind {
    Ai,
    God,
    Hidden,
    Haze,
    Floor,
}

fn toggle_style(
    kind: DebugToggleKind,
    ai_off: bool,
    god_on: bool,
    hidden_on: bool,
    haze_on: bool,
    floor_mode: u8,
) -> (String, Color) {
    match kind {
        DebugToggleKind::Ai => {
            if ai_off {
                ("AI: OFF".into(), TOGGLE_OFF_AMBER)
            } else {
                ("AI: ON".into(), TOGGLE_ON_GREEN)
            }
        }
        DebugToggleKind::God => {
            if god_on {
                ("God Mode: ON".into(), TOGGLE_GOLD)
            } else {
                ("God Mode: OFF".into(), TOGGLE_NEUTRAL)
            }
        }
        DebugToggleKind::Hidden => {
            if hidden_on {
                ("Hidden Objects: ON".into(), TOGGLE_CYAN)
            } else {
                ("Hidden Objects: OFF".into(), TOGGLE_NEUTRAL)
            }
        }
        DebugToggleKind::Haze => {
            if haze_on {
                ("Haze: ON".into(), TOGGLE_ON_GREEN)
            } else {
                ("Haze: OFF".into(), TOGGLE_OFF_AMBER)
            }
        }
        DebugToggleKind::Floor => match floor_mode % 3 {
            1 => ("Water Floor: Both".into(), TOGGLE_CYAN),
            2 => ("Water Floor: Only".into(), TOGGLE_GOLD),
            _ => ("Water Floor: Normal".into(), TOGGLE_NEUTRAL),
        },
    }
}

fn count_in_category(items: &[ItemType], category: DebugCategory) -> usize {
    items.iter().filter(|item| category.matches(item)).count()
}

fn carried_total(sim: &DoorSim, id_name: &str) -> i64 {
    sim.active
        .world
        .items
        .objects
        .iter()
        .filter(|o| o.carried_by("Connor") && o.kind.eq_ignore_ascii_case(id_name))
        .map(|o| o.quantity)
        .sum()
}

fn spawn_item_tiles(
    commands: &mut Commands,
    grid: Entity,
    items: &[ItemType],
    category: DebugCategory,
    menu: &mut DebugMenu,
    mut gui: Option<&mut Gui>,
    images: &mut Assets<Image>,
) {
    for item in items.iter().filter(|item| category.matches(item)) {
        let icon = menu.icon_for(item, gui.as_deref_mut(), images);
        let display_name = format_item_name(&item.name);
        let tile = commands
            .spawn((
                Node {
                    width: Val::Px(116.0),
                    min_height: Val::Px(106.0),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::SpaceBetween,
                    padding: UiRect::all(Val::Px(6.0)),
                    row_gap: Val::Px(4.0),
                    border: UiRect::all(Val::Px(1.0)),
                    ..default()
                },
                BackgroundColor(TILE_BG),
                BorderColor::all(TILE_BORDER),
                DebugMenuAction::GiveItem(item.name.clone()),
            ))
            .id();

        let icon_box = commands
            .spawn((
                Node {
                    width: Val::Px(56.0),
                    height: Val::Px(56.0),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    flex_shrink: 0.0,
                    ..default()
                },
                BackgroundColor(PLACEHOLDER_BG),
            ))
            .id();

        if let Some(handle) = icon {
            let img = commands
                .spawn((
                    Node {
                        max_width: Val::Px(52.0),
                        max_height: Val::Px(52.0),
                        ..default()
                    },
                    ImageNode::new(handle),
                ))
                .id();
            commands.entity(icon_box).add_child(img);
        } else {
            let mono = commands
                .spawn((
                    Text::new(item_monogram(&item.name)),
                    TextFont { font_size: FontSize::Px(16.0), ..default() },
                    TextColor(TEXT_MUTED),
                ))
                .id();
            commands.entity(icon_box).add_child(mono);
        }

        let label = commands
            .spawn((
                Text::new(display_name),
                TextFont { font_size: FontSize::Px(12.0), ..default() },
                TextColor(TEXT_MAIN),
                TextLayout::justify(Justify::Center),
            ))
            .id();

        commands.entity(tile).add_children(&[icon_box, label]);
        commands.entity(grid).add_child(tile);
    }
}

#[allow(clippy::too_many_arguments)]
fn build_menu_ui(
    commands: &mut Commands,
    menu: &mut DebugMenu,
    world_name: &str,
    items: &[ItemType],
    ai_off: bool,
    god_on: bool,
    hidden_on: bool,
    haze_on: bool,
    floor_mode: u8,
    gui: Option<&mut Gui>,
    images: &mut Assets<Image>,
) {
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
            BackgroundColor(BACKDROP_BG),
            GlobalZIndex(150),
            Persistent,
            DebugMenuRoot,
        ))
        .id();

    let modal = commands
        .spawn((
            Node {
                width: Val::Percent(90.0),
                height: Val::Percent(88.0),
                max_width: Val::Px(1140.0),
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(Val::Px(14.0)),
                row_gap: Val::Px(10.0),
                border: UiRect::all(Val::Px(2.0)),
                ..default()
            },
            BackgroundColor(MODAL_BG),
            BorderColor::all(MODAL_BORDER),
        ))
        .id();

    // Header row
    let header = commands
        .spawn(Node {
            width: Val::Percent(100.0),
            flex_direction: FlexDirection::Row,
            justify_content: JustifyContent::SpaceBetween,
            align_items: AlignItems::Center,
            flex_shrink: 0.0,
            ..default()
        })
        .id();
    let title = commands
        .spawn((
            Text::new(format!("Debug Menu  -  {world_name}  (F10 / Esc to close)")),
            TextFont { font_size: FontSize::Px(20.0), ..default() },
            TextColor(TEXT_MAIN),
        ))
        .id();
    let close_btn = commands
        .spawn((
            Node {
                padding: UiRect::axes(Val::Px(14.0), Val::Px(6.0)),
                border: UiRect::all(Val::Px(1.0)),
                ..default()
            },
            BackgroundColor(ACTION_CLOSE_BG),
            BorderColor::all(Color::srgb(0.66, 0.34, 0.36)),
            DebugMenuAction::Close,
        ))
        .with_children(|p| {
            p.spawn((
                Text::new("Close"),
                TextFont { font_size: FontSize::Px(14.0), ..default() },
                TextColor(TEXT_MAIN),
            ));
        })
        .id();
    commands.entity(header).add_children(&[title, close_btn]);

    // Quick toggles / actions row
    let actions = commands
        .spawn(Node {
            width: Val::Percent(100.0),
            flex_direction: FlexDirection::Row,
            flex_wrap: FlexWrap::Wrap,
            column_gap: Val::Px(8.0),
            row_gap: Val::Px(6.0),
            flex_shrink: 0.0,
            ..default()
        })
        .id();

    for (kind, action) in [
        (DebugToggleKind::Ai, DebugMenuAction::ToggleAi),
        (DebugToggleKind::God, DebugMenuAction::ToggleGod),
        (DebugToggleKind::Hidden, DebugMenuAction::ToggleHidden),
        (DebugToggleKind::Haze, DebugMenuAction::ToggleHaze),
        (DebugToggleKind::Floor, DebugMenuAction::CycleFloor),
    ] {
        let (text, bg) = toggle_style(kind, ai_off, god_on, hidden_on, haze_on, floor_mode);
        let btn = commands
            .spawn((
                Node {
                    padding: UiRect::axes(Val::Px(12.0), Val::Px(7.0)),
                    border: UiRect::all(Val::Px(1.0)),
                    ..default()
                },
                BackgroundColor(bg),
                BorderColor::all(TAB_BORDER),
                action,
            ))
            .with_children(|p| {
                p.spawn((
                    Text::new(text),
                    TextFont { font_size: FontSize::Px(14.0), ..default() },
                    TextColor(TEXT_MAIN),
                    DebugToggleLabel(kind),
                ));
            })
            .id();
        commands.entity(actions).add_child(btn);
    }

    let map_btn = commands
        .spawn((
            Node {
                padding: UiRect::axes(Val::Px(12.0), Val::Px(7.0)),
                border: UiRect::all(Val::Px(1.0)),
                ..default()
            },
            BackgroundColor(ACTION_MAP_BG),
            BorderColor::all(TAB_ACTIVE_BORDER),
            DebugMenuAction::UnlockMap,
        ))
        .with_children(|p| {
            p.spawn((
                Text::new("Give & Explore Map + Unlock Teleports"),
                TextFont { font_size: FontSize::Px(14.0), ..default() },
                TextColor(TEXT_MAIN),
            ));
        })
        .id();
    commands.entity(actions).add_child(map_btn);

    // Category tabs row
    let tabs = commands
        .spawn(Node {
            width: Val::Percent(100.0),
            flex_direction: FlexDirection::Row,
            flex_wrap: FlexWrap::Wrap,
            column_gap: Val::Px(6.0),
            row_gap: Val::Px(6.0),
            flex_shrink: 0.0,
            ..default()
        })
        .id();

    for cat in DebugCategory::ALL {
        let active = cat == menu.category;
        let count = count_in_category(items, cat);
        let tab = commands
            .spawn((
                Node {
                    padding: UiRect::axes(Val::Px(11.0), Val::Px(6.0)),
                    border: UiRect::all(Val::Px(1.0)),
                    ..default()
                },
                BackgroundColor(if active { TAB_ACTIVE_BG } else { TAB_BG }),
                BorderColor::all(if active { TAB_ACTIVE_BORDER } else { TAB_BORDER }),
                DebugMenuAction::SelectCategory(cat),
            ))
            .with_children(|p| {
                p.spawn((
                    Text::new(format!("{} ({count})", cat.label())),
                    TextFont { font_size: FontSize::Px(13.0), ..default() },
                    TextColor(TEXT_MAIN),
                ));
            })
            .id();
        commands.entity(tabs).add_child(tab);
    }

    // Scrollable item grid
    let scroll = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                flex_grow: 1.0,
                min_height: Val::Px(0.0),
                flex_direction: FlexDirection::Column,
                overflow: Overflow::scroll_y(),
                padding: UiRect::all(Val::Px(10.0)),
                border: UiRect::all(Val::Px(1.0)),
                ..default()
            },
            ScrollPosition::default(),
            BackgroundColor(GRID_BG),
            BorderColor::all(TILE_BORDER),
            DebugMenuScroll,
        ))
        .id();

    let grid = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                flex_direction: FlexDirection::Row,
                flex_wrap: FlexWrap::Wrap,
                align_content: AlignContent::FlexStart,
                flex_shrink: 0.0,
                column_gap: Val::Px(8.0),
                row_gap: Val::Px(8.0),
                ..default()
            },
            DebugMenuGrid,
        ))
        .id();

    spawn_item_tiles(commands, grid, items, menu.category, menu, gui, images);
    commands.entity(scroll).add_child(grid);

    // Status footer row
    let footer = commands
        .spawn(Node {
            width: Val::Percent(100.0),
            flex_direction: FlexDirection::Row,
            justify_content: JustifyContent::SpaceBetween,
            align_items: AlignItems::Center,
            column_gap: Val::Px(12.0),
            flex_shrink: 0.0,
            ..default()
        })
        .id();
    let status_text = if menu.status.is_empty() {
        "Ready".to_string()
    } else {
        menu.status.clone()
    };
    let status_node = commands
        .spawn((
            Text::new(status_text),
            TextFont { font_size: FontSize::Px(13.0), ..default() },
            TextColor(TEXT_STATUS),
            DebugMenuStatusText,
        ))
        .id();
    let hint = commands
        .spawn((
            Text::new("Click any item to give to Connor  |  Mouse wheel to scroll"),
            TextFont { font_size: FontSize::Px(12.0), ..default() },
            TextColor(TEXT_MUTED),
        ))
        .id();
    commands.entity(footer).add_children(&[status_node, hint]);

    commands.entity(modal).add_children(&[header, actions, tabs, scroll, footer]);
    commands.entity(root).add_child(modal);

    menu.open = true;
    menu.root = Some(root);
    menu.grid = Some(grid);
}

/// Toggles the debug menu with `F10` and closes it with `Escape` (before
/// `menu_view::menu_step` sees `Escape`). Also closes and clears cached
/// icons on world change, main menu, or movie playback.
#[allow(clippy::too_many_arguments)]
pub fn debug_menu_toggle(
    mut commands: Commands,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut menu: ResMut<DebugMenu>,
    change: Res<WorldChange>,
    mut seen: Local<u64>,
    main_menu: Option<Res<crate::menu_view::MenuView>>,
    movie: Option<Res<crate::movie_view::MoviePlayer>>,
    sim: Option<Res<DoorSim>>,
    hidden: Res<HiddenObjectsShown>,
    object_light: Option<Res<ObjectLight>>,
    floor_view: Option<Res<FloorView>>,
    mut gui: Option<ResMut<Gui>>,
    mut images: ResMut<Assets<Image>>,
) {
    if world_build::new_world(&change, &mut seen) {
        menu.close(&mut commands);
        menu.clear_cache();
        menu.status.clear();
    }

    let menu_open = main_menu.is_some_and(|m| m.state.open);
    let movie_playing = movie.is_some_and(|m| m.is_playing());
    if menu.open && (menu_open || movie_playing) {
        menu.close(&mut commands);
        return;
    }

    if menu.open && keys.just_pressed(KeyCode::Escape) {
        keys.clear_just_pressed(KeyCode::Escape);
        menu.close(&mut commands);
        return;
    }

    if !keys.just_pressed(KeyCode::F10) {
        return;
    }

    if menu.open {
        menu.close(&mut commands);
        return;
    }

    let can_open = change.is_playing()
        && !menu_open
        && !movie_playing
        && !sim.as_ref().is_some_and(|s| !s.active.world.movie_requests.is_empty());
    if !can_open {
        return;
    }
    let Some(sim) = sim else { return };
    let items = sim.active.world.items.types.types.clone();
    let ai_off = sim.active.world.ai_off;
    let god_on = sim.active.world.god_mode;
    let haze_on = object_light.is_some_and(|l| l.haze_on);
    let floor_mode = floor_view.map_or(0, |f| f.0);
    build_menu_ui(
        &mut commands,
        &mut menu,
        &change.current,
        &items,
        ai_off,
        god_on,
        hidden.0,
        haze_on,
        floor_mode,
        gui.as_deref_mut(),
        &mut images,
    );
}

fn hit_ui(cursor_px: Vec2, computed: &ComputedNode, at: &UiGlobalTransform) -> bool {
    let half = computed.size() * 0.5;
    let c = at.affine().translation;
    cursor_px.x >= c.x - half.x && cursor_px.x <= c.x + half.x && cursor_px.y >= c.y - half.y && cursor_px.y <= c.y + half.y
}

/// Handles button clicks and hover states inside the debug menu using direct
/// UI rect hit-testing (so it works without picking plugins or deprecated
/// Bevy `Interaction`/`Button` aliases).
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn debug_menu_interact(
    mut commands: Commands,
    mut menu: ResMut<DebugMenu>,
    (mouse, window): (Res<ButtonInput<MouseButton>>, Query<&Window, With<PrimaryWindow>>),
    (mut sim, mut connor): (Option<ResMut<DoorSim>>, Option<ResMut<ConnorSim>>),
    (mut hidden, shared, mut object_light, mut shader_buffers, mut floor_view): (
        ResMut<HiddenObjectsShown>,
        Res<Shared>,
        Option<ResMut<ObjectLight>>,
        ResMut<Assets<bevy::render::storage::ShaderBuffer>>,
        Option<ResMut<FloorView>>,
    ),
    (mut gui, mut images): (Option<ResMut<Gui>>, ResMut<Assets<Image>>),
    mut buttons: Query<(&ComputedNode, &UiGlobalTransform, &DebugMenuAction, &mut BackgroundColor, &mut BorderColor)>,
    (mut status_q, mut toggle_labels): (
        Query<&mut Text, (With<DebugMenuStatusText>, Without<DebugToggleLabel>, Without<AiLabel>, Without<GodLabel>, Without<HLabel>, Without<HazeLabel>, Without<FloorLabel>)>,
        Query<(&DebugToggleLabel, &mut Text), (Without<DebugMenuStatusText>, Without<AiLabel>, Without<GodLabel>, Without<HLabel>, Without<HazeLabel>, Without<FloorLabel>)>,
    ),
    (mut ai_hud, mut god_hud, mut h_hud, mut haze_hud, mut floor_hud): (
        Query<(&mut Text, &mut TextColor), (With<AiLabel>, Without<GodLabel>, Without<HLabel>, Without<HazeLabel>, Without<FloorLabel>, Without<DebugMenuStatusText>, Without<DebugToggleLabel>)>,
        Query<(&mut Text, &mut TextColor), (With<GodLabel>, Without<AiLabel>, Without<HLabel>, Without<HazeLabel>, Without<FloorLabel>, Without<DebugMenuStatusText>, Without<DebugToggleLabel>)>,
        Query<&mut Text, (With<HLabel>, Without<AiLabel>, Without<GodLabel>, Without<HazeLabel>, Without<FloorLabel>, Without<DebugMenuStatusText>, Without<DebugToggleLabel>)>,
        Query<&mut Text, (With<HazeLabel>, Without<AiLabel>, Without<GodLabel>, Without<HLabel>, Without<FloorLabel>, Without<DebugMenuStatusText>, Without<DebugToggleLabel>)>,
        Query<&mut Text, (With<FloorLabel>, Without<AiLabel>, Without<GodLabel>, Without<HLabel>, Without<HazeLabel>, Without<DebugMenuStatusText>, Without<DebugToggleLabel>)>,
    ),
    (mut h_markers, mut ground_parts, mut scroll_q, grid_children): (
        Query<&mut Visibility, (With<ShownWithH>, Without<GroundPart>)>,
        Query<(&GroundPart, &mut Visibility, &mut MeshMaterial3d<GroundMaterial>), Without<ShownWithH>>,
        Query<(&mut ScrollPosition, &ComputedNode, &UiGlobalTransform), With<DebugMenuScroll>>,
        Query<&Children, With<DebugMenuGrid>>,
    ),
) {
    if !menu.open {
        return;
    }

    let cursor_px = window.single().ok().and_then(|w| w.cursor_position().map(|p| p * w.scale_factor()));
    let left_clicked = mouse.just_pressed(MouseButton::Left);
    let left_held = mouse.pressed(MouseButton::Left);
    let in_scroll = cursor_px.is_some_and(|p| scroll_q.iter().any(|(_, c, t)| hit_ui(p, c, t)));

    let mut close_now = false;
    let mut rebuild_cat: Option<DebugCategory> = None;
    let mut status_update: Option<String> = None;
    let mut pressed_actions: Vec<DebugMenuAction> = Vec::new();

    if left_clicked {
        if let Some(p) = cursor_px {
            for (computed, at, action, _, _) in &buttons {
                let clipped_ok = !matches!(action, DebugMenuAction::GiveItem(_)) || in_scroll;
                if clipped_ok && hit_ui(p, computed, at) {
                    pressed_actions.push(action.clone());
                    break;
                }
            }
        }
    }

    for action in pressed_actions {
        match action {
            DebugMenuAction::Close => {
                close_now = true;
            }
            DebugMenuAction::ToggleAi => {
                if let Some(sim) = sim.as_mut() {
                    crate::door_view::flip_ai(sim, "debug menu");
                    let off = sim.active.world.ai_off;
                    let (hud_text, hud_color) = crate::door_view::ai_label(off);
                    for (mut t, mut c) in &mut ai_hud {
                        t.0 = hud_text.clone();
                        c.0 = hud_color;
                    }
                    status_update = Some(if off {
                        "Creatures' AI turned OFF".to_string()
                    } else {
                        "Creatures' AI turned ON".to_string()
                    });
                }
            }
            DebugMenuAction::ToggleGod => {
                if let Some(sim) = sim.as_mut() {
                    crate::door_view::flip_god(sim, "debug menu");
                    let on = sim.active.world.god_mode;
                    if let Some(c) = connor.as_mut() {
                        c.mover.no_fall_death = on;
                    }
                    let (hud_text, hud_color) = crate::door_view::god_label(on);
                    for (mut t, mut c) in &mut god_hud {
                        t.0 = hud_text.clone();
                        c.0 = hud_color;
                    }
                    status_update = Some(if on {
                        "God mode turned ON".to_string()
                    } else {
                        "God mode turned OFF".to_string()
                    });
                }
            }
            DebugMenuAction::ToggleHidden => {
                hidden.0 = !hidden.0;
                crate::terrain_view::apply_hidden_objects(hidden.0, &mut h_markers, &mut h_hud, &shared, "debug menu");
                status_update = Some(if hidden.0 {
                    "Hidden and unused objects SHOWN".to_string()
                } else {
                    "Hidden and unused objects HIDDEN".to_string()
                });
            }
            DebugMenuAction::ToggleHaze => {
                if let Some(ol) = object_light.as_deref_mut() {
                    let next = !ol.haze_on;
                    crate::object_light::set_haze_on(next, ol, &mut shader_buffers, &shared, "debug menu");
                    let text = crate::object_light::haze_label_text(next);
                    for mut t in &mut haze_hud {
                        t.0 = text.clone();
                    }
                    status_update = Some(if next {
                        "Haze (distance fog) turned ON".to_string()
                    } else {
                        "Haze (distance fog) turned OFF".to_string()
                    });
                }
            }
            DebugMenuAction::CycleFloor => {
                if let Some(fv) = floor_view.as_deref_mut() {
                    fv.0 = (fv.0 + 1) % 3;
                    let mode = fv.0;
                    crate::terrain_view::apply_floor_view(mode, &mut ground_parts, &shared, "debug menu");
                    let text = crate::terrain_view::floor_label_text(mode);
                    for mut t in &mut floor_hud {
                        t.0 = text.clone();
                    }
                    let name = ["surface (normal)", "both (see-through)", "floor only"][mode as usize];
                    status_update = Some(format!("Water floor view: {name}"));
                }
            }
            DebugMenuAction::UnlockMap => {
                if let Some(sim) = sim.as_mut() {
                    let msg = sim.active.debug_unlock_map_and_teleports();
                    shared.log.lock().unwrap().summary(format!("debug menu: {msg}"));
                    status_update = Some(msg);
                }
            }
            DebugMenuAction::SelectCategory(cat) => {
                if menu.category != cat {
                    menu.category = cat;
                    rebuild_cat = Some(cat);
                }
            }
            DebugMenuAction::GiveItem(id_name) => {
                if let Some(sim) = sim.as_mut() {
                    let qty = sim
                        .active
                        .world
                        .items
                        .types
                        .find(&id_name)
                        .map(default_give_qty)
                        .unwrap_or(1);
                    let cmd = format!("give {id_name} {qty}");
                    let res = sim.active.test_command(&cmd, "debug menu");
                    let nice = format_item_name(&id_name);
                    let msg = if res.as_deref() == Some("0") {
                        let total = carried_total(sim, &id_name);
                        format!("Gave Connor {nice} x{qty} (now carrying x{total})")
                    } else {
                        format!("Failed to give {nice} (result {res:?})")
                    };
                    shared.log.lock().unwrap().summary(format!("debug menu: {msg}"));
                    status_update = Some(msg);
                }
            }
        }
    }

    if close_now {
        menu.close(&mut commands);
        return;
    }

    if let Some(msg) = status_update {
        menu.status = msg.clone();
        for mut t in &mut status_q {
            t.0 = msg.clone();
        }
    }

    let ai_off = sim.as_deref().is_some_and(|s| s.active.world.ai_off);
    let god_on = sim.as_deref().is_some_and(|s| s.active.world.god_mode);
    let hidden_on = hidden.0;
    let haze_on = object_light.as_deref().is_some_and(|l| l.haze_on);
    let floor_mode = floor_view.as_deref().map_or(0, |f| f.0);

    // Refresh toggle button text labels.
    for (kind, mut t) in &mut toggle_labels {
        let (want, _) = toggle_style(kind.0, ai_off, god_on, hidden_on, haze_on, floor_mode);
        if t.0 != want {
            t.0 = want;
        }
    }

    // Refresh button backgrounds and borders (hover/pressed + active state).
    let active_cat = menu.category;
    for (computed, at, action, mut bg, mut border) in &mut buttons {
        let clipped_ok = !matches!(action, DebugMenuAction::GiveItem(_)) || in_scroll;
        let hovered = clipped_ok && cursor_px.is_some_and(|p| hit_ui(p, computed, at));
        let pressed = hovered && left_held;
        match action {
            DebugMenuAction::Close => {
                bg.0 = if hovered || pressed { ACTION_CLOSE_HOVER_BG } else { ACTION_CLOSE_BG };
            }
            DebugMenuAction::ToggleAi => {
                let (_, base) = toggle_style(DebugToggleKind::Ai, ai_off, god_on, hidden_on, haze_on, floor_mode);
                bg.0 = base;
                *border = BorderColor::all(if hovered { TEXT_MAIN } else { TAB_BORDER });
            }
            DebugMenuAction::ToggleGod => {
                let (_, base) = toggle_style(DebugToggleKind::God, ai_off, god_on, hidden_on, haze_on, floor_mode);
                bg.0 = base;
                *border = BorderColor::all(if hovered { TEXT_MAIN } else { TAB_BORDER });
            }
            DebugMenuAction::ToggleHidden => {
                let (_, base) = toggle_style(DebugToggleKind::Hidden, ai_off, god_on, hidden_on, haze_on, floor_mode);
                bg.0 = base;
                *border = BorderColor::all(if hovered { TEXT_MAIN } else { TAB_BORDER });
            }
            DebugMenuAction::ToggleHaze => {
                let (_, base) = toggle_style(DebugToggleKind::Haze, ai_off, god_on, hidden_on, haze_on, floor_mode);
                bg.0 = base;
                *border = BorderColor::all(if hovered { TEXT_MAIN } else { TAB_BORDER });
            }
            DebugMenuAction::CycleFloor => {
                let (_, base) = toggle_style(DebugToggleKind::Floor, ai_off, god_on, hidden_on, haze_on, floor_mode);
                bg.0 = base;
                *border = BorderColor::all(if hovered { TEXT_MAIN } else { TAB_BORDER });
            }
            DebugMenuAction::UnlockMap => {
                bg.0 = if hovered || pressed { ACTION_MAP_HOVER_BG } else { ACTION_MAP_BG };
            }
            DebugMenuAction::SelectCategory(cat) => {
                let active = *cat == active_cat;
                bg.0 = if active {
                    TAB_ACTIVE_BG
                } else if hovered || pressed {
                    TAB_HOVER_BG
                } else {
                    TAB_BG
                };
                *border = BorderColor::all(if active { TAB_ACTIVE_BORDER } else { TAB_BORDER });
            }
            DebugMenuAction::GiveItem(_) => {
                bg.0 = if pressed {
                    TILE_PRESS_BG
                } else if hovered {
                    TILE_HOVER_BG
                } else {
                    TILE_BG
                };
                *border = BorderColor::all(if hovered || pressed { TAB_ACTIVE_BORDER } else { TILE_BORDER });
            }
        }
    }

    // Rebuild the scrollable item grid if the user switched category.
    if let (Some(cat), Some(grid), Some(sim)) = (rebuild_cat, menu.grid, sim.as_deref()) {
        if let Ok(children) = grid_children.get(grid) {
            for child in children.iter() {
                commands.entity(child).despawn();
            }
        }
        let items = sim.active.world.items.types.types.clone();
        spawn_item_tiles(&mut commands, grid, &items, cat, &mut menu, gui.as_deref_mut(), &mut images);
        for (mut sp, _, _) in &mut scroll_q {
            sp.y = 0.0;
        }
    }
}

/// Scrolls the debug menu's item grid with the mouse wheel or PageUp/PageDown.
pub fn debug_menu_scroll(
    menu: Res<DebugMenu>,
    scroll: Res<AccumulatedMouseScroll>,
    keys: Res<ButtonInput<KeyCode>>,
    mut scroll_q: Query<(&mut ScrollPosition, &ComputedNode), With<DebugMenuScroll>>,
    grid_q: Query<&ComputedNode, (With<DebugMenuGrid>, Without<DebugMenuScroll>)>,
) {
    if !menu.open {
        return;
    }
    let mut dy = match scroll.unit {
        MouseScrollUnit::Line => -scroll.delta.y * 48.0,
        MouseScrollUnit::Pixel => -scroll.delta.y,
    };
    if keys.just_pressed(KeyCode::PageDown) {
        dy += 280.0;
    }
    if keys.just_pressed(KeyCode::PageUp) {
        dy -= 280.0;
    }
    if keys.just_pressed(KeyCode::ArrowDown) {
        dy += 96.0;
    }
    if keys.just_pressed(KeyCode::ArrowUp) {
        dy -= 96.0;
    }
    if dy == 0.0 {
        return;
    }
    let grid_h = grid_q.single().map_or(0.0, |g| g.size().y);
    for (mut sp, viewport) in &mut scroll_q {
        let content_h = viewport.content_size().y.max(grid_h);
        let max_y = ((content_h - viewport.size().y) * viewport.inverse_scale_factor()).max(0.0);
        sp.y = (sp.y + dy).clamp(0.0, max_y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_item(name: &str, category: &str, picture: &str) -> ItemType {
        ItemType {
            key: "item0".into(),
            class: "KQInventoryItemType".into(),
            name: name.into(),
            id: Some(1),
            category: category.into(),
            land_sound: None,
            pickup_sound: None,
            shape: "x.kqs".into(),
            radius: None,
            translucency: None,
            stats: [0; 5],
            combine: false,
            picture: picture.into(),
            message: "0 0 0 0".into(),
            mode: "NoModeChange".into(),
            duration: 0.0,
            use_sound: None,
            cursor: None,
            extra: None,
        }
    }

    #[test]
    fn format_item_name_splits_camel_case_and_digits() {
        assert_eq!(format_item_name("INVITEM_RingOfDeadHero"), "Ring Of Dead Hero");
        assert_eq!(format_item_name("INVITEM_MarbleTablet1"), "Marble Tablet 1");
        assert_eq!(format_item_name("INVITEM_hmhand"), "Hmhand");
        assert_eq!(format_item_name("INVITEM_Mask3B"), "Mask 3 B");
        assert_eq!(format_item_name("INVITEM_SilverCoins"), "Silver Coins");
    }

    #[test]
    fn categories_cover_every_item_type_without_overlap() {
        let samples = [
            sample_item("INVITEM_RingOfDeadHero", "QuestItem", "IDBMP_1RING"),
            sample_item("INVITEM_Mask1", "MaskPiece", "IDBMP_2MSK1"),
            sample_item("INVITEM_HookDown", "QuestItem", "IDBMA_HOOKDOWN"),
            sample_item("INVITEM_Logo1", "QuestItem", "IDBMA_1LOGO"),
            sample_item("INVITEM_BroadSword", "ShortWeapon", "IDBMP_2SORD3"),
            sample_item("INVITEM_ShortBow", "LongWeapon", "IDBMP_2RNG4"),
            sample_item("INVITEM_WeeperEyes", "LongWeapon", "IDBMP_TODO"),
            sample_item("INVITEM_NoRanged", "LongWeapon", "IDBMP_2RNG0"),
            sample_item("INVITEM_LeatherArmor", "Armor", "IDBMP_2ARMR1"),
            sample_item("INVITEM_GodArmor", "GodArmor", "IDBMP_2ARMRGOD"),
            sample_item("INVITEM_NoArmor", "Armor", "IDBMP_2ARMR0"),
            sample_item("INVITEM_BirthdaySuit", "FullArmor", "IDBMP_2MSK5"),
            sample_item("INVITEM_Mushroom", "HealthItem", "IDBMP_3MSHRM"),
            sample_item("INVITEM_Crystal", "HealthItem", "IDBMP_3CRYSTL"),
            sample_item("INVITEM_SilverCoins", "Money", "IDBMP_2GOLD3"),
            sample_item("INVITEM_MagicMap", "MagicMap", "IDBMP_TODO"),
            sample_item("INVITEM_RopeAndHook", "Rope", "IDBMP_2ROPE1"),
            sample_item("INVITEM_Rock", "Rock", "IDBMP_2ROCKS3"),
        ];
        let primary = [
            DebugCategory::Quest,
            DebugCategory::Weapons,
            DebugCategory::Armor,
            DebugCategory::Consumables,
            DebugCategory::Tools,
            DebugCategory::Other,
        ];
        for item in &samples {
            let hits: Vec<_> = primary.into_iter().filter(|c| c.matches(item)).collect();
            assert_eq!(hits.len(), 1, "{} matched {hits:?}", item.name);
            assert!(DebugCategory::All.matches(item));
        }
        assert_eq!(count_in_category(&samples, DebugCategory::Quest), 2);
        assert_eq!(count_in_category(&samples, DebugCategory::Weapons), 2);
        assert_eq!(count_in_category(&samples, DebugCategory::Armor), 2);
        assert_eq!(count_in_category(&samples, DebugCategory::Consumables), 2);
        assert_eq!(count_in_category(&samples, DebugCategory::Tools), 4);
        assert_eq!(count_in_category(&samples, DebugCategory::Other), 6);
        assert_eq!(count_in_category(&samples, DebugCategory::All), samples.len());
    }

    #[test]
    fn default_give_quantities_and_monograms() {
        assert_eq!(default_give_qty(&sample_item("INVITEM_SilverCoins", "Money", "IDBMP_2GOLD3")), 100);
        assert_eq!(default_give_qty(&sample_item("INVITEM_Rock", "Rock", "IDBMP_2ROCKS3")), 5);
        assert_eq!(default_give_qty(&sample_item("INVITEM_Crystal", "HealthItem", "IDBMP_3CRYSTL")), 1);
        assert_eq!(item_monogram("INVITEM_MagicMap"), "MM");
        assert_eq!(item_monogram("INVITEM_WeeperEyes"), "WE");
        assert_eq!(item_monogram("INVITEM_Crystal"), "CRY");
    }
}
