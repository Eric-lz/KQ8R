//! The game-play screen's panels (M4 step 4c, docs/DESIGN.md; rules:
//! docs/behaviour/interface.md and inventory.md).
//!
//! 4c-2, the always-visible bottom bar: bottom left (armour, hand and
//! ranged weapon slots with their numbers), the eight slots (empty until
//! 4c-3), the meters (health, experience, level) and bottom right (rope,
//! rocks, map icon), each drawn from its block of `Gplayscr.gui` with the
//! world's `8gui` pictures and fonts in the world's palette
//! (`kq8_core::gui_draw`), as one picture per panel, moved by
//! `kq8_core::panels` (sliding, Space, handsOff, the meters' pop-up, the
//! script commands). The status icons show the spinning mask during
//! handsOff. Every change goes to `kq8-artifacts/logs/gui.log`.
//!
//! The screen is 800 × 600 (`set800mode 1`) (STAND-IN, Q108), drawn on
//! the largest 4:3 rectangle centred in the window ([`ScreenFrame`], 4c-6,
//! the user's choice); the panels' timers count real time.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy::asset::RenderAssetUsages;
use bevy::image::ImageSampler;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use kq8_core::gui_draw::{self, Pic, Piece};
use kq8_core::meters::{self, Meters, Slot};
use kq8_core::panels::{Panel, Panels};
use kq8_data::font::Font;
use kq8_data::gui::{Control, Kind, Tags};
use kq8_data::palette::Rgb;
use kq8_data::{Bitmap, GameDir};

use crate::connor_view::ConnorSim;
use crate::door_view::DoorSim;
use crate::log::Log;
use crate::Shared;

/// STAND-IN (Q108 d): the panels' little animations play at this many
/// frames per second.
const ANIMATION_FPS: f64 = 15.0;

/// The play pointer (`Gplayscr.kq` `cursor=`, `interface.md` rule 1).
const PLAY_POINTER: &str = "IDBMA_CURS04";
/// The sword pointer while a hand weapon is ready (`fighting.md` rule 39,
/// manual: "the pointer is a sword"): `curs03.pba`, the only sword among
/// the attack cursors of `interface.md` rule 12 (seen in its picture; M5
/// 5c fix, Q138).
const SWORD_POINTER: &str = "IDBMA_CURS03";
/// The ranged weapon's pointer (`ranged-weapons.md` rule 11; the name from
/// the pointers' order, open question 4).
const BOW_POINTER: &str = "IDBMA_CURS05";

/// Rule 44: a blink changes the picture every 0.25 s, 5 times.
const BLINK_MS: f64 = 250.0;
const BLINKS: u32 = 5;

/// What Connor carries, as the bars show it (4c-3): item names, counts
/// and picture files.
#[derive(Debug, Clone, Default, PartialEq)]
struct InvView {
    /// The quest items in the order they were added (`inventory.md`
    /// rule 5): name, picture file.
    quest: Vec<(String, Option<String>)>,
    /// The mask piece (rule 41).
    mask: Option<(String, Option<String>)>,
    /// The coins: name, count, picture file (rule 43).
    gold: Option<(String, i64, Option<String>)>,
    /// The eight slots (rule 38): name, count, picture file.
    slots: [Option<(String, i64, Option<String>)>; 8],
    /// The rope's item (rule 45).
    rope: Option<String>,
    /// The rocks: name, count, picture file (rule 45).
    rocks: Option<(String, i64, Option<String>)>,
    /// The magic map's item (`magic-map.md` rule 1; M6 6d-5).
    map_item: Option<String>,
    /// Every carried item's count and category (for blinking and news).
    counts: std::collections::BTreeMap<String, (i64, String)>,
}

/// A click on the bars or a slot key, waiting for the next update.
#[derive(Debug, Clone, PartialEq)]
pub enum BarAction {
    /// A left (`true`) or right click on a control showing item `item`.
    Item { item: String, left: bool, how: String },
    /// The quest strip's arrows (`inventory.md` rule 6).
    Scroll { by: i32, how: String },
    /// Keys 1-8 (`interface.md` rule 40), slot 0-7.
    Key { slot: usize, how: String },
}

/// The clicks and keys of the panels since the last update (4c-3).
#[derive(Resource, Default)]
pub struct BarActions(pub Vec<BarAction>);

/// What is drawn as its own picture: a sliding panel, or the status icons
/// (they don't slide; rule 7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Drawn {
    Panel(Panel),
    Status,
}

impl Drawn {
    fn layout_id(self) -> &'static str {
        match self {
            Drawn::Panel(p) => p.layout_id(),
            Drawn::Status => "IDCTL_TIMER",
        }
    }
}

/// The pictures drawn (4c-2; the top bar since 4c-3; the map window since
/// M6 6d-3).
/// M6 6e-6: the popup (the Portal state's question), drawn last so it is
/// on top.
const DRAWN: [Drawn; 8] = [
    Drawn::Panel(Panel::Top),
    Drawn::Panel(Panel::BottomLeft),
    Drawn::Panel(Panel::Slots),
    Drawn::Panel(Panel::Meters),
    Drawn::Panel(Panel::BottomRight),
    Drawn::Panel(Panel::Map),
    Drawn::Status,
    Drawn::Panel(Panel::Popup),
];

/// The popup's buttons in the layout (their places and pictures are not
/// used: see `POPUP_YES`, `POPUP_BUTTON_PICTURE`).
const POPUP_BUTTONS: [&str; 3] = ["IDCTL_POPUP_BTN1", "IDCTL_POPUP_BTN2", "IDCTL_POPUP_BTN3"];

/// `world-change.md` rule 26: Yes left, No right, 88 wide, centred at a
/// third and two thirds of the panel's width (ours: of the 360-wide
/// background, so they stand even on it; A inferred W = 370, Q151 c).
/// Rows (Q151 c, traced): the highlighted button (the layout's BTN1)
/// 145-183, the other 146-182. Panel coordinates: left, right; top,
/// bottom.
const POPUP_YES: [i32; 2] = [76, 164];
const POPUP_NO: [i32; 2] = [196, 284];
const POPUP_ROWS_HIGHLIGHTED: [i32; 2] = [145, 183];
const POPUP_ROWS_OTHER: [i32; 2] = [146, 182];

/// The question's lines (Q151 d, traced): 7 line boxes 360 wide, centred;
/// line k of n has its top at base + k × pitch + `POPUP_LINE_OFFSETS`[n −
/// 1][k] and is one pitch high (640 x 480: base 12, pitch 18).
const POPUP_TEXT_WIDTH: i32 = 360;
const POPUP_LINE_BASE: i32 = 12;
const POPUP_LINE_PITCH: i32 = 18;
const POPUP_LINE_OFFSETS: [&[i32]; 7] = [&[52], &[36, 44], &[20, 28, 36], &[4, 12, 20, 28], &[4, 8, 12, 16, 20], &[2, 4, 6, 8, 10, 12], &[0; 7]];

/// Line `k` of `n`: its box (left, top, right, bottom) in panel
/// coordinates (Q151 d).
fn popup_line_box(n: usize, k: usize) -> [i32; 4] {
    let offset = POPUP_LINE_OFFSETS.get(n.clamp(1, 7) - 1).and_then(|t| t.get(k)).copied().unwrap_or(0);
    let top = POPUP_LINE_BASE + k as i32 * POPUP_LINE_PITCH + offset;
    [0, top, POPUP_TEXT_WIDTH, top + POPUP_LINE_PITCH]
}

/// Button `k`'s box (0 Yes, 1 No) with `highlight` highlighted.
fn popup_button_box(k: usize, highlight: usize) -> [i32; 4] {
    let [l, r] = if k == 0 { POPUP_YES } else { POPUP_NO };
    let [t, b] = if k == highlight { POPUP_ROWS_HIGHLIGHTED } else { POPUP_ROWS_OTHER };
    [l, t, r, b]
}

/// `HelpNormal` OK button (`world-change.md` Q151): row 142 (25 high) with
/// the "turn off help" checkbox, else 145–183.
fn popup_ok_box(show_checkbox: bool) -> [i32; 4] {
    if show_checkbox {
        [136, 142, 224, 167]
    } else {
        [136, POPUP_ROWS_HIGHLIGHTED[0], 224, POPUP_ROWS_HIGHLIGHTED[1]]
    }
}

fn popup_book_button_box(k: usize, highlight: usize, layout: &PopupLayout) -> [i32; 4] {
    let [l, r] = layout.btn_x[k];
    let [t, b] = if k == highlight { POPUP_ROWS_HIGHLIGHTED } else { POPUP_ROWS_OTHER };
    [l, t, r, b]
}

fn popup_checkbox_hit_box(layout: &PopupLayout) -> [i32; 4] {
    [
        layout.checkbox_rect[0].min(layout.checkbox_text_rect[0]),
        layout.checkbox_rect[1].min(layout.checkbox_text_rect[1]),
        layout.checkbox_rect[2].max(layout.checkbox_text_rect[2]),
        layout.checkbox_rect[3].max(layout.checkbox_text_rect[3]),
    ]
}

struct PopupLayout {
    btn_x: [[i32; 2]; 3],
    popup_font: Option<String>,
    text_font: Option<String>,
    checkbox_rect: [i32; 4],
    checkbox_file: String,
    checkbox_x_rect: [i32; 4],
    checkbox_text_rect: [i32; 4],
    checkbox_text_font: Option<String>,
    checkbox_text_just: u32,
}

/// The popup's buttons' looks (Q151 e, traced): plain `yesbtn.pba` frame
/// 0; highlighted `buyhibtn.pba` (the layout's BTN1 picture, the gold
/// outline; 88 x 25) stretched to the button; held down (mouse button or
/// Enter, until let go) frame 1 of that button's own picture, the label 1
/// right and 1 down.
const POPUP_BUTTON_PICTURE: &str = "yesbtn.pba";
/// `interface.md` rule 20a: a picture modifier with this bit is stretched
/// to its box.
const STRETCHED: u32 = 0x8000;
/// Rule 20: the bars' empty part, `4black.pbm` (tag 351, not in the
/// layout's bars).
const BLACK_TAG: i32 = 351;
const POPUP_HIGHLIGHT_PICTURE: &str = "buyhibtn.pba";
const POPUP_PRESSED_SHIFT: [i32; 2] = [1, 1];
const POPUP_CLICK_SOUND: &str = "button1.aud";

#[derive(Debug, Clone, PartialEq)]
pub enum PopupKind {
    Portal {
        yes: String,
        no: String,
        /// 0 = Yes, 1 = No.
        highlight: usize,
        /// The button held down (mouse or Enter), answered when let go.
        pressed: Option<usize>,
    },
    HelpNormal {
        text_number: u32,
        ok: String,
        show_checkbox: bool,
        checkbox_label: String,
        checked: bool,
        pressed_ok: bool,
    },
    HelpBook {
        index: usize,
        text_number: u32,
        close: String,
        /// 0 = Close, 1 = "<<", 2 = ">>" (starts at 0 = Close, matching Portal Q151).
        highlight: usize,
        /// Button held down (mouse or Enter), activated when let go.
        pressed: Option<usize>,
    },
}

/// The question or help dialog shown in `IDCTL_POPUP` (M6 6e-6 / Batch 1 B1-7).
#[derive(Debug, Clone, PartialEq)]
pub struct PopupShown {
    /// Up to 7 lines (rule 26 / `interface.md` rule 55).
    pub lines: Vec<String>,
    pub kind: PopupKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PopupHit {
    Button(usize),
    Checkbox,
}

/// The map window's parts (`magic-map.md` rule 5).
const MAP_AREA: &str = "IDCTL_MAPWIN_MAP";
/// Rule 8: one line, or two.
const MAP_NAME_ONE: &str = "IDCTL_MAPWIN_NAME_TEXT1";
const MAP_NAME_TWO: [&str; 2] = ["IDCTL_MAPWIN_NAME_TEXT2", "IDCTL_MAPWIN_NAME_TEXT3"];
/// The page arrows and the "Go" button (unlit; rules 32, 38).
const MAP_BUTTONS: [&str; 3] = ["IDCTL_MAPWIN_LEFT", "IDCTL_MAPWIN_RIGHT", "IDCTL_MAPWIN_TELEPORT"];
/// The "Go" button and its lit picture's control, parked off screen
/// (`magic-map.md` rules 5, 38).
const MAP_GO: &str = "IDCTL_MAPWIN_TELEPORT";
const MAP_GO_ON: &str = "IDCTL_MAPWIN_TELEPORT_ON";
/// The bottom-right map slot (`interface.md` rule 45).
const MINIMAP: &str = "IDCTL_INVBAR_MINIMAP";

/// The magic map as the panels show it (M6 6d-3), copied from the rules
/// each update (the picture only when it changed).
#[derive(Debug, Clone, Default)]
struct MapShown {
    /// `magic-map.md` rule 2.
    active: bool,
    version: Option<u64>,
    /// The picture the big map shows (rule 34: another world's, or this
    /// world's) and this world's own (the mini-map, rule 27).
    pixels: Vec<u8>,
    own: Vec<u8>,
    /// Rule 34: another world's map is shown (no arrow).
    other: bool,
    /// Rule 8: the shown map's `mapName` number.
    name_number: Option<u32>,
    /// Rule 38: the "Go" button is lit.
    go_lit: bool,
    /// Rule 22 (layout pixels from the area's centre).
    view: [f64; 4],
    /// Rule 27: the mini-map's own view (its size is used).
    mini_view: [f64; 4],
    /// Rule 11: Connor's last map pixel; rule 17: the arrow frame.
    pixel: Option<(i32, i32)>,
    frame: usize,
    arrow_file: String,
    /// Rule 8: the name (`500.MSG` 0 0 38 + index), its lines.
    name: Vec<String>,
}

/// The armour, hand and ranged slot pictures, their numbers and their
/// flashes, by layout name (rules 33, 34, 36), in [`Slot::ALL`] order.
const SLOT_PICTURES: [&str; 3] = ["IDCTL_INVBAR_ARMOR", "IDCTL_INVBAR_SHORT", "IDCTL_INVBAR_LONG"];
const SLOT_NUMBERS: [&str; 3] = ["IDCTL_INVBAR_ARMORTEXT", "IDCTL_INVBAR_SHORTTEXT", "IDCTL_INVBAR_LONGTEXT"];
const SLOT_FLASHES: [&str; 3] = ["IDCTL_INVBAR_ARMOR_FX", "IDCTL_INVBAR_SHORT_FX", "IDCTL_INVBAR_LONG_FX"];
/// Their red numbers (`interface.md` rule 32, `potions.md` rule 37).
const SLOT_RED_NUMBERS: [&str; 3] = ["IDCTL_INVBAR_ARMOR_ALTTXT", "IDCTL_INVBAR_SHORT_ALTTXT", "IDCTL_INVBAR_LONG_ALTTXT"];
/// The level-up flame over the level number (`interface.md` rule 26).
const LEVEL_FLAME: &str = "IDCTL_METERS_LEVELUP";

/// The spinning mask's speed (`potions.md` rule 35: an icon with several
/// frames and no duration plays at 10 frames a second).
const MASK_FPS: f64 = 10.0;

/// The status icons' picture (M5 5g-3): the layout's 336 wide, 57 tall
/// (from 4c-8, when the mask was drawn at its own 57 rows; now every icon
/// fits its 48-row place, Q143); every icon stands on its bottom.
const STATUS_SIZE: [i32; 2] = [336, 57];

/// What a status icon place shows (M5 5g-3, `potions.md` rule 35).
#[derive(Debug, Clone, PartialEq)]
enum StatusShown {
    Mask,
    /// A potion: its picture file (`extraData`) and the percent left.
    Potion { item: String, file: Option<String>, percent: i64 },
    /// A hook icon (`ropeandhook.md` rule 7; M6 6a-1): its picture file
    /// (the hook item type's `extraData`).
    Hook { name: &'static str, file: Option<String> },
}

/// One thing to draw, before its pictures and fonts are looked up.
#[derive(Debug, Clone, PartialEq)]
enum Spec {
    /// A picture (`interface.md` rule 20a): `stretch` = its modifier has
    /// 0x8000 (else once at its own size); `see_through`: its attribute's
    /// kind is 1 (`None`: not from a layout control, the picture's own
    /// flag).
    Pic { rect: [i32; 4], file: String, frame: usize, stretch: bool, see_through: Option<bool> },
    /// A meter's bar (rule 20): `file` over `shown` screen pixels,
    /// `black` (`4black.pbm`) over the rest.
    Bar { rect: [i32; 4], file: String, black: String, shown: u32 },
    /// A picture stretched to its rectangle (the popup's highlighted
    /// button).
    Stretch { rect: [i32; 4], file: String, frame: usize },
    /// Only the lowest `rows` rows of a picture (a potion's part left).
    Lower { rect: [i32; 4], file: String, frame: usize, rows: u32 },
    Text { rect: [i32; 4], font: String, justification: u32, text: String },
    /// The magic map (M6 6d-3): the picture's version, the view, the
    /// arrow (file, frame, top-left from the area's centre); `own`: this
    /// world's map (the mini-map), else the one shown (6d-6).
    Map { rect: [i32; 4], version: u64, view: [f64; 4], arrow: Option<(String, usize, [f64; 2])>, own: bool },
}

/// The panels and what they show.
#[derive(Resource)]
pub struct Gui {
    game: GameDir,
    world: String,
    gui_vol: Option<kq8_data::VolArchive>,
    tags: Tags,
    root: Control,
    screen: [u32; 2],
    scale: f32,
    palette: [Rgb; 256],
    /// Pictures by lower-case file name (a `.pbm` is one, a `.pba` many);
    /// `None`: not found or not readable (logged once).
    files: HashMap<String, Option<Vec<Bitmap>>>,
    fonts: HashMap<String, Option<Font>>,
    pub panels: Panels,
    /// The Portal state's question, while open (M6 6e-6).
    pub popup: Option<PopupShown>,
    input_help: (bool, bool, bool),
    meters: Meters,
    /// The armour, hand and ranged slots' item types (rule 34).
    slot_types: [Option<String>; 3],
    /// Their picture files (their types' `GUIBitmap`).
    slot_files: [Option<String>; 3],
    /// The item objects worn there.
    slot_items: [Option<String>; 3],
    /// What Connor carries (4c-3); `None` before the first update.
    inv: InvView,
    first_inv: bool,
    /// The quest strip's first-shown index (`inventory.md` rule 6).
    quest_first: usize,
    restore_bars: Option<(bool, bool)>,
    pad_slots: Vec<(String, [f32; 4])>,
    pub pad_marks: [Option<[f32; 4]>; 9],
    /// Items blinking (rule 44): when it started, real ms.
    blinks: HashMap<String, f64>,
    /// The description voice playing (`talking.md` rule 20).
    description: Option<u64>,
    /// The item in hand (4c-4) and the pointer's tag: its type's `cursor`,
    /// or the play pointer `IDBMA_CURS04` (`Gplayscr.kq`).
    hand: Option<String>,
    pointer: String,
    /// Each slot number's flash: when it started (real ms; rule 33).
    flashes: [Option<f64>; 3],
    /// The level-up flame: when it started (real ms; DESIGN L-2, stand-in
    /// Q149 b).
    level_flame: Option<f64>,
    /// The bottom-bar key (`movekeys.kq` row 12, rule 10).
    space_key: Option<KeyCode>,
    /// The map key (`movekeys.kq` row 8, rule 10; `magic-map.md` rule 30).
    map_key: Option<KeyCode>,
    /// `movekeys.kq` `KeyName0..KeyName12` pairs (`500.MSG` condition number, fallback `KeyWord`; `interface.md` rule 55).
    movekey_names: Vec<(Option<u32>, String)>,
    /// The magic map (M6 6d-3); `None` while the world has none.
    map: Option<MapShown>,
    /// 4c-11 (not in the original, the user's idea): the bottom bar's
    /// left and right panels at the window's edges instead of the 4:3
    /// screen's; `--corners on|off`, F6.
    pub corners: bool,
    /// Connor's stats events already sent (rule 24).
    stats_events: Option<u64>,
    hands_off: bool,
    /// Whether screen chrome (panels, spinning mask, mouse pointer) is hidden
    /// for `handsOff`. False during Azriel's Hammer throw (`azriel-hammer.md`
    /// rule 3, Q148 e), which keeps panels and the pointer visible.
    hide_pointer: bool,
    /// The status icon places (M5 5g-3), `IDCTL_TIMER_1` first.
    status: [Option<StatusShown>; kq8_core::potions::ICON_PLACES],
    /// What each drawn picture was last made from.
    last: HashMap<&'static str, Vec<Spec>>,
    log: Option<Log>,
}

/// The screen rectangles of the shown panels, as shares of the window
/// (left, top, right, bottom): a click there is not a world click.
#[derive(Resource, Default)]
pub struct GuiCover(pub Vec<(&'static str, [f32; 4])>);

fn interface_pointer(window: &Window, fps_locked: bool) -> Option<Vec2> {
    if fps_locked {
        return None;
    }
    window.cursor_position()
}

impl GuiCover {
    pub(crate) fn panel_at(&self, window: &Window, fps_locked: bool) -> Option<&'static str> {
        let at = interface_pointer(window, fps_locked)? / window.size();
        self.0.iter().find_map(|&(panel, [l, t, r, b])| {
            (at.x >= l && at.x < r && at.y >= t && at.y < b).then_some(panel)
        })
    }
}

impl Gui {
    pub(crate) fn controller_items(&self) -> Vec<String> {
        let mut items = self.strip().into_iter().map(|(name, _)| name).collect::<Vec<_>>();
        for name in [self.inv.rope.as_ref(), self.inv.rocks.as_ref().map(|s| &s.0),
            self.inv.gold.as_ref().map(|s| &s.0), self.inv.mask.as_ref().map(|s| &s.0)]
            .into_iter().flatten().chain(self.slot_items.iter().flatten())
            .chain(self.inv.slots.iter().flatten().filter(|s| s.1 > 0).map(|s| &s.0)) {
            if !items.contains(name) { items.push(name.clone()); }
        }
        items
    }

    pub(crate) fn show_healing(&mut self) {
        self.panels.set(kq8_core::panels::Group::Bottom, true, "controller healing selection");
    }

    pub(crate) fn next_controller_item(&self, items: &[String], from: usize, way: [i32; 2]) -> Option<usize> {
        let current = items.get(from)?;
        let start = self.pad_slots.iter().position(|(item, _)| item == current)?;
        let rects: Vec<_> = self.pad_slots.iter().map(|(_, rect)| *rect).collect();
        let next = kq8_core::gamepad::next_slot(&rects, start, way)?;
        items.iter().position(|item| item == &self.pad_slots[next].0)
    }

    fn controller_selection(&mut self, inventory: Option<usize>) -> Option<String> {
        use kq8_core::panels::Group;
        self.pad_slots.clear();
        self.pad_marks.fill(None);
        let Some(index) = inventory else {
            if let Some((top, bottom)) = self.restore_bars.take() {
                self.panels.set(Group::Top, top, "controller inventory closed");
                self.panels.set(Group::Bottom, bottom, "controller inventory closed");
            }
            return None;
        };
        if self.restore_bars.is_none() {
            self.restore_bars = Some((self.panels.shown(Panel::Top), self.panels.bottom_shown()));
        }
        self.panels.set(Group::Top, true, "controller inventory");
        self.panels.set(Group::Bottom, true, "controller inventory");
        let selected = self.controller_items().get(index)?.clone();
        if let Some(i) = self.strip().iter().position(|(name, _)| name == &selected) {
            self.quest_first = self.quest_first.clamp(i.saturating_sub(6), i);
        }
        Some(selected)
    }

    pub(crate) fn bar_key_pressed(&self, keys: &ButtonInput<KeyCode>) -> bool {
        self.space_key.is_some_and(|k| keys.just_pressed(k))
    }

    pub(crate) fn allows_fps_lock(&self) -> bool {
        self.popup.is_none() && !self.panels.shown(Panel::Map)
    }
}

/// M6 6d-4 (`magic-map.md` rules 23, 24): a drag that started on the map
/// area: left (pan) or right (zoom), the pointer's last place (screen
/// pixels), and the movements so far. The camera leaves the mouse alone
/// while one runs.
#[derive(Resource, Default)]
pub struct MapDrag(pub Option<(bool, [f32; 2], u32)>);

/// 4c-6: the game's 4:3 screen in the window (left, top, width, height,
/// window pixels), from `kq8_core::panels::screen_frame`.
#[derive(Resource, Default, Clone, Copy)]
pub struct ScreenFrame(pub [f32; 4]);

/// Every frame, first: fits the 4:3 screen into the window; each new
/// frame in `viewer.log`.
pub fn fit_screen(window: Query<&Window, With<bevy::window::PrimaryWindow>>, mut frame: ResMut<ScreenFrame>, shared: Res<crate::Shared>) {
    let Ok(w) = window.single() else { return };
    let new = kq8_core::panels::screen_frame([w.width(), w.height()]);
    if new != frame.0 {
        frame.0 = new;
        let [l, t, fw, fh] = new;
        shared.log.lock().unwrap().detail(format!(
            "screen: window {}x{}: the game's 4:3 screen at left {l:.1} top {t:.1}, {fw:.1}x{fh:.1} (the panels, the caption and the pointer on it; the world fills the window; 4c-6)",
            w.width(),
            w.height()
        ));
    }
}

/// Where the caption box goes (`interface.md` rule 51), screen pixels:
/// the top of the highest bottom panel; the map's right edge.
#[derive(Resource, Default, Clone, Copy)]
pub struct CaptionPlace {
    pub bottom: Option<f32>,
    pub map_right: Option<f32>,
}

/// `--key NAME,N` (4c-2): a key pressed before update N + 1 (`space`,
/// `1`-`8`), or a click on a control of the bars (`left:NAME`,
/// `right:NAME`, NAME as in `Gplayscr.gui`, 4c-3).
#[derive(Resource, Default)]
pub struct KeyAt(pub Vec<(String, u64)>);

/// A Windows virtual-key number (`movekeys.kq` `KeyChar<n>`) as a Bevy key.
fn virtual_key(n: i64) -> Option<KeyCode> {
    u32::try_from(n).ok().and_then(crate::menu_view::vk_to_keycode)
}

/// The first of `names` (paths under the install) that exists.
fn first_found(game: &GameDir, names: &[String]) -> Option<(String, Vec<u8>)> {
    names.iter().find_map(|n| Some((n.clone(), std::fs::read(game.find(n)?).ok()?)))
}

/// Reads the layout, the tag file, the world's palette and the keys
/// (`movekeys.kq`). `None` (logged) if the layout can't be read.
pub fn load_gui(game: &GameDir, world: &crate::load::World, main: &mut Log) -> Option<Gui> {
    let fail = |main: &mut Log, why: String| {
        main.summary(format!("gui: {why}; no panels drawn"));
        None
    };
    let Some((_, tag_bytes)) = first_found(game, &["GAME/Resource/kqGuiTag.TTAG".into()]) else { return fail(main, "no kqGuiTag.TTAG".into()) };
    let (tags, _) = Tags::parse(&String::from_utf8_lossy(&tag_bytes));
    let Some((_, gui_bytes)) = first_found(game, &["GAME/Resource/Gplayscr.gui".into()]) else { return fail(main, "no Gplayscr.gui".into()) };
    let root = match kq8_data::gui::parse(&gui_bytes) {
        Ok(l) => l,
        Err(e) => return fail(main, format!("Gplayscr.gui: {e}")),
    };
    // interface.md rules 1c-1f (Q118): the world's objectPalette.
    let (pal_found, pal_note) = crate::load::load_screen_palette(game, world);
    let Some((pal_path, pal_bytes)) = pal_found else { return fail(main, format!("no palette found ({pal_note})")) };
    let palette = match kq8_data::Palette::parse(&pal_bytes) {
        Ok(p) => p.shown_colors(),
        Err(e) => return fail(main, format!("{pal_path}: {e}")),
    };
    let gui_vol = match game.volume_path(&world.name, "8gui") {
        Some(path) => match kq8_data::VolArchive::open(&path) {
            Ok(v) => Some(v),
            Err(e) => {
                main.summary(format!("gui: cannot open {}: {e}", path.display()));
                None
            }
        },
        None => {
            main.summary(format!("gui: no data/{}/8gui.vol; only GAME/8Gui assets available", world.name));
            None
        }
    };
    let wide = crate::talk_view::set800mode(game);
    let screen = kq8_core::caption::screen(wide);
    let scale = kq8_core::caption::scale(screen);
    // Rule 10: the bottom-bar key is row 12 of movekeys.kq, the map key
    // row 8 (M6 6d-3).
    let keys_file = crate::menu_view::read_user_or_game(game, "movekeys.kq")
        .map(|b| kq8_data::kq_text::parse(&b));
    let row = |n: u32, default: KeyCode, manual: &str| match &keys_file {
        Some(file) => {
            let s = file.first();
            let char_n = s.and_then(|s| s.number(&format!("KeyChar{n}"))).and_then(Result::ok).map(|v| v as i64);
            let word_n = s.and_then(|s| s.get(&format!("KeyWord{n}"))).unwrap_or("?").to_string();
            let key = char_n.and_then(virtual_key);
            (key, format!("movekeys.kq row {n}: KeyChar{n}={char_n:?} KeyWord{n}={word_n} -> {key:?}"))
        }
        None => (Some(default), format!("no movekeys.kq: {manual} (the manual's default)")),
    };
    let (space_key, key_line) = row(12, KeyCode::Space, "Space");
    let (map_key, map_key_line) = row(8, KeyCode::Tab, "Tab");
    let movekey_names: Vec<(Option<u32>, String)> = (0..=12)
        .map(|n| match &keys_file {
            Some(file) => {
                let s = file.first();
                let num = s.and_then(|s| s.get(&format!("KeyName{n}"))).and_then(|v| v.trim().strip_prefix('#')).and_then(|v| v.parse::<u32>().ok());
                let word = s.and_then(|s| s.get(&format!("KeyWord{n}"))).unwrap_or("").trim().to_string();
                (num, word)
            }
            None => (None, String::new()),
        })
        .collect();
    let mut log = match Log::create("gui") {
        Ok(l) => Some(l),
        Err(e) => {
            main.summary(format!("gui: cannot create gui.log: {e}; panels still drawn, not logged"));
            None
        }
    };
    let head = format!(
        "gui: Gplayscr.gui read; screen {}x{} (set800mode {wide}, layout x {scale}; stand-in Q108); palette {pal_path} (world.cs: {pal_note}; interface.md rule 1c); the bottom-bar key: {key_line}; the map key: {map_key_line} (interface.md rule 10)",
        screen[0], screen[1]
    );
    main.summary(&head);
    if let Some(l) = &mut log {
        l.detail("gui.log: panels shown and hidden with the reason and real time; per stats event the values sent and the bar widths (docs/behaviour/interface.md)");
        l.detail(&head);
    }
    // The screen opens with the bottom bar shown (the user's check 3 in
    // the original; rule 19).
    let panels = Panels::new(&[Panel::BottomLeft, Panel::Slots, Panel::Meters, Panel::BottomRight]);
    Some(Gui {
        popup: None,
        input_help: (false, false, false),
        game: game.clone(),
        world: world.name.clone(),
        gui_vol,
        tags,
        root,
        screen,
        scale,
        palette,
        files: HashMap::new(),
        fonts: HashMap::new(),
        panels,
        meters: Meters::default(),
        slot_types: [None, None, None],
        slot_files: [None, None, None],
        slot_items: [None, None, None],
        inv: InvView::default(),
        first_inv: true,
        quest_first: 0,
        restore_bars: None,
        pad_slots: Vec::new(),
        pad_marks: [None; 9],
        blinks: HashMap::new(),
        description: None,
        hand: None,
        pointer: PLAY_POINTER.into(),
        flashes: [None; 3],
        level_flame: None,
        space_key,
        map_key,
        movekey_names,
        map: None,
        corners: false,
        stats_events: None,
        hands_off: false,
        hide_pointer: false,
        status: Default::default(),
        last: HashMap::new(),
        log,
    })
}

impl Gui {
    /// Switches the HUD between `640x480` (`1.0x`) and `800x600` (`1.25x`) live
    /// when the classic Graphics menu toggles `set800mode`.
    pub fn set_wide_mode(&mut self, wide: bool) -> bool {
        let screen = kq8_core::caption::screen(wide);
        if self.screen == screen {
            return false;
        }
        self.screen = screen;
        self.scale = kq8_core::caption::scale(screen);
        self.last.clear();
        self.note(format!(
            "set800mode {wide}: screen {}x{} (layout x {})",
            self.screen[0], self.screen[1], self.scale
        ));
        true
    }

    /// Reloads `movekeys.kq` bindings live after Remap Move Keys saves (`submenus.md` rule 22).
    pub fn reload_movekeys(&mut self) {
        let Some(bytes) = crate::menu_view::read_user_or_game(&self.game, "movekeys.kq") else {
            return;
        };
        let parsed = kq8_data::kq_text::parse(&bytes);
        let Some(s) = parsed.first() else { return };
        let key_at = |n: u32| {
            s.number(&format!("KeyChar{n}"))
                .and_then(Result::ok)
                .map(|v| v as i64)
                .and_then(virtual_key)
        };
        self.space_key = key_at(12);
        self.map_key = key_at(8);
        self.movekey_names = (0..=12)
            .map(|n| {
                let num = s
                    .get(&format!("KeyName{n}"))
                    .and_then(|v| v.trim().strip_prefix('#'))
                    .and_then(|v| v.parse::<u32>().ok());
                let word = s.get(&format!("KeyWord{n}")).unwrap_or("").trim().to_string();
                (num, word)
            })
            .collect();
        self.note(format!(
            "reloaded movekeys.kq: bottom-bar={:?}, map={:?}",
            self.space_key, self.map_key
        ));
    }

    fn resolve_movekey_names(&self, sim: &DoorSim) -> Vec<String> {
        self.movekey_names
            .iter()
            .map(|(num, fallback)| num.and_then(|n| message_500(sim, n)).unwrap_or_else(|| fallback.clone()))
            .collect()
    }

    fn note(&mut self, line: impl AsRef<str>) {
        if let Some(l) = &mut self.log {
            l.detail(line);
        }
    }

    fn load_asset_bytes(&mut self, name: &str) -> Option<(String, Vec<u8>)> {
        let vol_err = if let Some(vol) = &self.gui_vol {
            if let Some(entry) = vol.find(name) {
                match vol.unpack(entry) {
                    Ok(u) => return Some((format!("vol:{}/8gui/{}", self.world, entry.name), u.data)),
                    Err(e) => Some(format!("vol:{}/8gui/{}: {e}", self.world, entry.name)),
                }
            } else {
                None
            }
        } else {
            None
        };
        if let Some(msg) = vol_err {
            self.note(msg);
        }
        first_found(&self.game, &[format!("GAME/8Gui/{name}"), format!("GAME/Resource/{name}")])
    }

    /// Loads a picture file once (`.pbm` one bitmap, `.pba` an array).
    fn load_file(&mut self, name: &str) {
        let key = name.to_ascii_lowercase();
        if self.files.contains_key(&key) {
            return;
        }
        let read = self.load_asset_bytes(name).map(|(path, b)| {
            let r = if key.ends_with(".pba") { kq8_data::font::bitmap_array(&b) } else { Bitmap::parse(&b).map(|b| vec![b]) };
            (path, r)
        });
        let value = match read {
            Some((path, Ok(v))) => {
                let sizes: Vec<String> = v.iter().take(3).map(|b| format!("{}x{}", b.width, b.height)).collect();
                self.note(format!("picture {path}: {} frame(s), {} (flags 0x{:x})", v.len(), sizes.join(", "), v.first().map_or(0, |b| b.flags)));
                Some(v)
            }
            Some((path, Err(e))) => {
                self.note(format!("picture {path}: {e}; not drawn"));
                None
            }
            None => {
                let tried = [format!("vol:{}/8gui/{name}", self.world), format!("GAME/8Gui/{name}"), format!("GAME/Resource/{name}")];
                self.note(format!("picture {name}: not found in {tried:?}; not drawn"));
                None
            }
        };
        self.files.insert(key, value);
    }

    fn load_font(&mut self, name: &str) {
        let key = name.to_ascii_lowercase();
        if self.fonts.contains_key(&key) {
            return;
        }
        let font = self.load_asset_bytes(name).and_then(|(path, b)| match Font::parse(&b) {
            Ok(f) => Some(f),
            Err(e) => {
                self.note(format!("font {path}: {e}; its texts not drawn"));
                None
            }
        });
        self.fonts.insert(key, font);
    }

    /// A tag name's file (`IDBMP_2SORD1` → `2sord1.pbm`).
    fn file_of(&self, tag_name: &str) -> Option<String> {
        self.tags.id_of(tag_name).and_then(|id| self.tags.string(id)).map(str::to_string)
    }

    fn bitmap_frame_rgba(&mut self, file: &str) -> Option<(u32, u32, Vec<u8>)> {
        self.load_file(file);
        let frames = self.files.get(&file.to_ascii_lowercase())?.as_ref()?;
        let pic = frames.first().and_then(Pic::of)?;
        let (pw, ph) = (pic.width, pic.height);
        let mut rgba = vec![0u8; (pw * ph * 4) as usize];
        for y in 0..ph {
            for x in 0..pw {
                let index = pic.pixels[(y * pw + x) as usize];
                if pic.see_through && index == 0 {
                    continue;
                }
                let [r, g, b] = self.palette[index as usize];
                let at = ((y * pw + x) * 4) as usize;
                rgba[at..at + 4].copy_from_slice(&[r, g, b, 255]);
            }
        }
        Some((pw, ph, rgba))
    }

    /// Loads an inventory item icon bitmap by its tag name (e.g.
    /// `IDBMP_2SORD1`) and converts frame 0 to RGBA using the world palette.
    pub fn item_icon_rgba(&mut self, tag_name: &str) -> Option<(u32, u32, Vec<u8>)> {
        if tag_name.is_empty() || tag_name.eq_ignore_ascii_case("IDBMP_TODO") {
            return None;
        }
        let file = self.file_of(tag_name)?;
        self.bitmap_frame_rgba(&file)
    }

    /// Fallback icon for `INVITEM_MagicMap` (which lists `IDBMP_TODO` in
    /// `Invinfo.itl`): checks `IDCTL_MAPICON`, `IDBMP_MAPICON`, or
    /// `mapicon.pbm` in the world's `8Gui` archive.
    pub fn map_icon_rgba(&mut self) -> Option<(u32, u32, Vec<u8>)> {
        let ctl_file = self.control("IDCTL_MAPICON").and_then(|c| match &c.kind {
            Kind::Bitmap(p) => self.tags.string(p.bitmap).map(str::to_string),
            Kind::Text { pictures: Some(p), .. } => self.tags.string(p.bitmap).map(str::to_string),
            _ => None,
        });
        let file = ctl_file.or_else(|| self.file_of("IDBMP_MAPICON")).unwrap_or_else(|| "mapicon.pbm".to_string());
        self.bitmap_frame_rgba(&file)
    }

    /// The control named `name` in the layout.
    fn control(&self, name: &str) -> Option<&Control> {
        self.tags.id_of(name).and_then(|id| self.root.find(id as u32))
    }

    fn name_of(&self, c: &Control) -> String {
        self.tags.name(c.id as i32).unwrap_or("?").to_string()
    }

    /// Every control of `dialog` with its rectangle relative to it; a
    /// child dialog's controls are moved by its corner (rule 5).
    fn controls<'a>(&'a self, dialog: &'a Control) -> Vec<(&'a Control, [i32; 4])> {
        let mut out: Vec<(&Control, [i32; 4])> = dialog.controls.iter().map(|c| (c, c.rect)).collect();
        for child in &dialog.dialogs {
            let [dx, dy, ..] = child.rect;
            out.extend(self.controls(child).into_iter().map(|(c, [l, t, r, b])| (c, [l + dx, t + dy, r + dx, b + dy])));
        }
        out
    }

    /// Whether item `name` shows its empty picture now (rule 44: a new
    /// item or a higher count switches between its picture and the empty
    /// one every 0.25 s, 5 times).
    fn blank(&self, name: &str) -> bool {
        self.blinks.get(name).is_some_and(|start| {
            let k = ((self.panels.now_ms - start) / BLINK_MS) as u32;
            k < BLINKS && k % 2 == 1
        })
    }

    /// The picture file an item shows in its slot, or `None` while it
    /// blinks (then the layout's empty picture).
    fn shown_file(&self, item: &Option<(String, Option<String>)>) -> Option<String> {
        let (name, file) = item.as_ref()?;
        if self.blank(name) {
            None
        } else {
            file.clone()
        }
    }

    /// The quest strip's items now: the held one left out, the others
    /// closing the gap (`inventory.md` rule 7).
    fn strip(&self) -> Vec<(String, Option<String>)> {
        self.inv.quest.iter().filter(|(n, _)| self.hand.as_deref() != Some(n.as_str())).cloned().collect()
    }

    /// What item a control shows (for clicks): its name.
    fn item_at(&self, control: &str, left: bool) -> Option<String> {
        let strip = self.strip();
        let slot_no = |prefix: &str| control.strip_prefix(prefix).and_then(|k| k.parse::<usize>().ok());
        if let Some(k) = slot_no("IDCTL_INVBAR_QUEST") {
            // Rule 12: a left click on the empty place returns the held
            // quest item. A right click on an empty cell does nothing
            // (rule 10); it must not describe the item in the pointer.
            let visible = strip.get(self.quest_first + k.checked_sub(1)?).map(|(n, _)| n.as_str());
            let held = self.hand.as_deref().filter(|&h| self.inv.quest.iter().any(|(n, _)| n == h));
            return quest_click(visible, held, left).map(str::to_owned);
        }
        if let Some(k) = slot_no("IDCTL_HEALTHBAR_") {
            return self.inv.slots.get(k.wrapping_sub(1))?.as_ref().filter(|(_, c, _)| *c > 0).map(|(n, ..)| n.clone());
        }
        if let Some(k) = SLOT_PICTURES.iter().position(|n| *n == control) {
            return self.slot_items[k].clone();
        }
        match control {
            "IDCTL_INVBAR_MASK" => self.inv.mask.as_ref().map(|(n, _)| n.clone()),
            "IDCTL_INVBAR_GOLD" => self.inv.gold.as_ref().map(|(n, ..)| n.clone()),
            "IDCTL_INVBAR_ROPE" => self.inv.rope.clone(),
            "IDCTL_INVBAR_ROCKS" => self.inv.rocks.as_ref().map(|(n, ..)| n.clone()),
            MINIMAP => self.inv.map_item.clone(),
            _ => None,
        }
    }

    fn popup_layout(&self, dialog: &kq8_data::gui::Control) -> PopupLayout {
        let mut out = PopupLayout {
            btn_x: [[25, 113], [136, 224], [247, 335]],
            popup_font: None,
            text_font: None,
            checkbox_rect: [17, 168, 33, 184],
            checkbox_file: "buybtndn.pbm".into(),
            checkbox_x_rect: [17, 168, 33, 184],
            checkbox_text_rect: [40, 168, 360, 184],
            checkbox_text_font: None,
            checkbox_text_just: 0x9,
        };
        for (c, rect) in self.controls(dialog) {
            let name = self.name_of(c);
            if let Some(k) = POPUP_BUTTONS.iter().position(|b| *b == name) {
                out.btn_x[k] = [rect[0], rect[2]];
                if k == 0 {
                    if let Kind::Text { text, .. } = &c.kind {
                        out.popup_font = self.tags.string(text.font).map(str::to_string);
                    }
                }
            } else if name == "IDCTL_POPUP_TEXT1" {
                if let Kind::Text { text, .. } = &c.kind {
                    out.text_font = self.tags.string(text.font).map(str::to_string);
                }
            } else if name == "IDCTL_POPUP_CHECKBOX" {
                out.checkbox_rect = rect;
                if let Kind::Bitmap(p) = &c.kind {
                    if let Some(f) = self.tags.string(p.bitmap) {
                        out.checkbox_file = f.to_string();
                    }
                }
            } else if name == "IDCTL_POPUP_CHECKBOX_X" {
                out.checkbox_x_rect = rect;
            } else if name == "IDCTL_POPUP_CHECKBOX_TEXT" {
                out.checkbox_text_rect = rect;
                if let Kind::Text { text, .. } = &c.kind {
                    out.checkbox_text_font = self.tags.string(text.font).map(str::to_string);
                    out.checkbox_text_just = text.justification;
                }
            }
        }
        out
    }

    /// What drawn picture `d` is made of now (its layout size and the
    /// pieces), or `None` if its block is missing.
    fn specs(&self, d: Drawn) -> Option<([i32; 2], Vec<Spec>)> {
        if d == Drawn::Status {
            return self.status_specs();
        }
        let dialog = self.control(d.layout_id())?;
        let [l, t, r, b] = dialog.rect;
        let now = self.panels.now_ms;
        let frame_ms = 1000.0 / ANIMATION_FPS;
        let strip = self.strip();
        let mut out = Vec::new();
        // The popup's buttons' font (6e-6).
        let mut popup_font = None;
        let mut popup_text_font: Option<String> = None;
        for (c, rect) in self.controls(dialog) {
            let name = self.name_of(c);
            if let (Some(k), Kind::Text { text, .. }) = (POPUP_BUTTONS.iter().position(|b| *b == name), &c.kind) {
                if k == 0 {
                    popup_font = self.tags.string(text.font).map(str::to_string);
                }
                continue;
            }
            // Rule 26: the "turn off help" box is hidden.
            if name.starts_with("IDCTL_POPUP_CHECKBOX") {
                continue;
            }
            let slot = |list: &[&str; 3]| list.iter().position(|n| *n == name);
            let numbered = |prefix: &str| name.strip_prefix(prefix).and_then(|k| k.parse::<usize>().ok());
            match &c.kind {
                Kind::Bitmap(p) => {
                    let default = self.tags.string(p.bitmap).map(str::to_string);
                    let file = if let Some(k) = slot(&SLOT_PICTURES) {
                        // Rule 34: the worn item's picture, else the empty one.
                        self.slot_files[k].clone()
                    } else if let Some(k) = numbered("IDCTL_INVBAR_QUEST") {
                        // inventory.md rules 5-6: from the first-shown index.
                        self.shown_file(&strip.get(self.quest_first + k - 1).cloned())
                    } else if let Some(k) = numbered("IDCTL_HEALTHBAR_") {
                        // Rules 38-39: a stack at 0 shows the empty picture.
                        let item = self.inv.slots.get(k - 1).cloned().flatten().filter(|(_, n, _)| *n > 0).map(|(n, _, f)| (n, f));
                        self.shown_file(&item)
                    } else {
                        match name.as_str() {
                            // Rule 41: the mask piece carried.
                            "IDCTL_INVBAR_MASK" => self.shown_file(&self.inv.mask),
                            // Rule 43: the coins by count.
                            "IDCTL_INVBAR_GOLD" => self.inv.gold.as_ref().and_then(|(n, count, _)| {
                                let step = match *count {
                                    c if c <= 0 => 0,
                                    1..=24 => 1,
                                    25..=49 => 2,
                                    _ => 3,
                                };
                                if self.blank(n) {
                                    None
                                } else {
                                    self.file_of(&format!("IDBMP_2GOLD{step}"))
                                }
                            }),
                            // Rule 45: the rope carried.
                            "IDCTL_INVBAR_ROPE" => self.inv.rope.as_ref().filter(|n| !self.blank(n)).and_then(|_| self.file_of("IDBMP_2ROPE1")),
                            // Rule 45; the levels are not traced (stand-in,
                            // Q109: the rock type's own picture when he has
                            // any).
                            "IDCTL_INVBAR_ROCKS" => self.inv.rocks.as_ref().filter(|(n, c, _)| *c > 0 && !self.blank(n)).and_then(|(_, _, f)| f.clone()),
                            _ => None,
                        }
                    }
                    .or(default);
                    // Rule 20: the meters' bars cut to a width.
                    let full = (gui_draw::scaled(rect[2], self.scale) - gui_draw::scaled(rect[0], self.scale)).max(0) as u32;
                    let cut = match name.as_str() {
                        "IDCTL_METERS_HEALTH" => Some(meters::bar_width(full, self.meters.health_percent)),
                        "IDCTL_METERS_EXP" => Some(meters::bar_width(full, self.meters.experience_percent)),
                        _ => None,
                    };
                    // M6 6d-5 (magic-map.md rule 27): while the map is active
                    // the slot draws it at the mini-map's own size, Connor's
                    // pixel at its middle, with his arrow, over the empty
                    // picture; it never blinks (Q150 d, interface.md rule 44).
                    if name == MINIMAP {
                        if let Some((m, p)) = self.map.as_ref().filter(|m| m.active && m.version.is_some()).and_then(|m| m.pixel.map(|p| (m, p))) {
                            let (w, h) = (m.mini_view[2] - m.mini_view[0], m.mini_view[3] - m.mini_view[1]);
                            let (left, top) = (-(p.0 as f64) * w / kq8_data::magic_map::MAP_SIZE as f64, -(p.1 as f64) * h / kq8_data::magic_map::MAP_SIZE as f64);
                            let view = kq8_core::magic_map::View { left, top, right: left + w, bottom: top + h };
                            let (ax, ay) = view.arrow_at(p);
                            out.push(Spec::Map { rect, version: m.version.unwrap_or(0), view: view.as_array(), arrow: Some((m.arrow_file.clone(), m.frame, [ax, ay])), own: true });
                        }
                    }
                    // M6 6d-3 (magic-map.md rules 6, 18): the map over the
                    // black area, the arrow when Connor's pixel is known.
                    if name == MAP_AREA {
                        if let Some(m) = self.map.as_ref().filter(|m| m.version.is_some()) {
                            let view = kq8_core::magic_map::View { left: m.view[0], top: m.view[1], right: m.view[2], bottom: m.view[3] };
                            // Rule 34: no arrow on another world's map.
                            let arrow = m.pixel.filter(|_| !m.other).map(|p| {
                                let (x, y) = view.arrow_at(p);
                                (m.arrow_file.clone(), m.frame, [x, y])
                            });
                            out.push(Spec::Map { rect, version: m.version.unwrap_or(0), view: m.view, arrow, own: false });
                        }
                    }
                    // Rule 20 (Q108 b): a bar is its picture over the shown
                    // width and `4black.pbm` over the rest (the black the
                    // user saw in the original, Q111 d); nothing if either
                    // picture is missing. Rule 20a: others by their modifier
                    // and attribute.
                    match (file, cut) {
                        (Some(file), Some(shown)) => {
                            if let Some(black) = self.tags.string(BLACK_TAG) {
                                out.push(Spec::Bar { rect, file, black: black.to_string(), shown });
                            }
                        }
                        (Some(file), None) => out.push(Spec::Pic { rect, file, frame: 0, stretch: p.modifier & STRETCHED != 0, see_through: Some(p.attribute & 7 == 1) }),
                        (None, _) => {}
                    }
                }
                Kind::Text { text, pictures: None } => {
                    // Rules 23, 36, 39, 43, 45: the numbers we set; the
                    // layout's own placeholder texts ("0", "3Dfx") are not
                    // drawn, nor the red alternative numbers (rule 32, M5).
                    // Counts of 0 are not written (stand-in, Q109).
                    let count = |c: Option<i64>| c.filter(|n| *n > 0).map(|n| n.to_string());
                    let value = match (slot(&SLOT_NUMBERS), name.as_str()) {
                        // potions.md rule 37: the red number replaces the
                        // white one while it is on.
                        (Some(k), _) if self.meters.red[k] => None,
                        (Some(k), _) => self.meters.numbers.map(|n| n[k].to_string()),
                        (None, n) if slot(&SLOT_RED_NUMBERS).is_some() => {
                            let k = SLOT_RED_NUMBERS.iter().position(|x| *x == n).expect("listed");
                            self.meters.numbers.filter(|_| self.meters.red[k]).map(|n| n[k].to_string())
                        }
                        (None, "IDCTL_METERS_LEVEL") => Some(self.meters.level.to_string()),
                        // world-change.md rule 26: the question's lines are
                        // placed below (6e fix), not in the layout's slots.
                        (None, n) if n.starts_with("IDCTL_POPUP_TEXT") => {
                            if n == "IDCTL_POPUP_TEXT1" {
                                popup_text_font = self.tags.string(text.font).map(str::to_string);
                            }
                            None
                        }
                        // magic-map.md rule 8: one line in TEXT1, two in
                        // TEXT2 and TEXT3.
                        (None, MAP_NAME_ONE) => self.map.as_ref().filter(|m| m.name.len() == 1).map(|m| m.name[0].clone()),
                        (None, n) if MAP_NAME_TWO.contains(&n) => {
                            let k = MAP_NAME_TWO.iter().position(|x| *x == n).expect("listed");
                            self.map.as_ref().filter(|m| m.name.len() >= 2).map(|m| m.name[k].clone())
                        }
                        (None, "IDCTL_INVBAR_GOLDTEXT") => count(self.inv.gold.as_ref().map(|(_, c, _)| *c)),
                        (None, "IDCTL_INVBAR_ROCKSTEXT") => count(self.inv.rocks.as_ref().map(|(_, c, _)| *c)),
                        (None, n) => match n.strip_prefix("IDCTL_HEALTHBAR_").and_then(|k| k.strip_suffix("TEXT")).and_then(|k| k.parse::<usize>().ok()) {
                            Some(k) => count(self.inv.slots.get(k - 1).cloned().flatten().map(|(_, c, _)| c)),
                            None => None,
                        },
                    };
                    if let (Some(value), Some(font)) = (value, self.tags.string(text.font)) {
                        out.push(Spec::Text { rect, font: font.to_string(), justification: text.justification, text: value });
                    }
                }
                Kind::Text { pictures: Some(p), .. } => {
                    let Some(file) = self.tags.string(p.bitmap).map(str::to_string) else { continue };
                    // Rule 33: a slot's flash plays once over its slot.
                    // Its colour 0 by the file's own transparent flag, not
                    // the attribute (0x8, "solid" by rule 20a): drawn
                    // solid they were black boxes, see-through in the
                    // original (the user's check 2026-10-25; asked: Q171).
                    if let Some(k) = slot(&SLOT_FLASHES) {
                        if let (Some(start), Some(at)) = (self.flashes[k], self.control(SLOT_PICTURES[k])) {
                            out.push(Spec::Pic { rect: at.rect, file, frame: ((now - start) / frame_ms) as usize, stretch: p.modifier & STRETCHED != 0, see_through: None });
                        }
                    } else if MAP_BUTTONS.contains(&name.as_str()) {
                        // magic-map.md rule 5: the page arrows and the "Go"
                        // button, their first frames; rule 38 (M6 6d-7): lit,
                        // the "on" picture over it.
                        let lit = name == MAP_GO && self.map.as_ref().is_some_and(|m| m.go_lit);
                        let on = self.control(MAP_GO_ON).and_then(|c| match &c.kind {
                            Kind::Text { pictures: Some(p), .. } => self.tags.string(p.bitmap).map(str::to_string),
                            _ => None,
                        });
                        let file = on.filter(|_| lit).unwrap_or(file);
                        out.push(Spec::Pic { rect, file, frame: 0, stretch: p.modifier & STRETCHED != 0, see_through: Some(p.attribute & 7 == 1) });
                    } else if name == LEVEL_FLAME {
                        // DESIGN L-2 (stand-in Q149 b): over the level
                        // number, in its own layout place; see-through by
                        // the file's own flag, as the flashes (Q171).
                        if let Some(start) = self.level_flame {
                            out.push(Spec::Pic { rect, file, frame: ((now - start) / frame_ms) as usize, stretch: p.modifier & STRETCHED != 0, see_through: None });
                        }
                    }
                }
                _ => {}
            }
        }
        // 6e-6, rule 26: Yes left, No right, the highlighted one in its
        // look; on top of everything else (first in the list).
        if d == Drawn::Panel(Panel::Popup) {
            if let Some(p) = &self.popup {
                let layout = self.popup_layout(dialog);
                let btn_font = layout.popup_font.as_deref().or(popup_font.as_deref());
                let mut buttons = Vec::new();
                let mut push_button = |rect: [i32; 4], label: &str, highlighted: bool, down: bool| {
                    if let Some(font) = btn_font {
                        let [dx, dy] = if down { POPUP_PRESSED_SHIFT } else { [0, 0] };
                        let at = [rect[0] + dx, rect[1] + dy, rect[2] + dx, rect[3] + dy];
                        buttons.push(Spec::Text { rect: at, font: font.to_string(), justification: 0xC, text: label.to_string() });
                    }
                    buttons.push(if highlighted {
                        Spec::Stretch { rect, file: POPUP_HIGHLIGHT_PICTURE.to_string(), frame: usize::from(down) }
                    } else {
                        Spec::Pic { rect, file: POPUP_BUTTON_PICTURE.to_string(), frame: usize::from(down), stretch: true, see_through: None }
                    });
                };
                match &p.kind {
                    PopupKind::Portal { yes, no, highlight, pressed } => {
                        for (k, label) in [yes, no].into_iter().enumerate() {
                            push_button(popup_button_box(k, *highlight), label, *highlight == k, *pressed == Some(k));
                        }
                    }
                    PopupKind::HelpNormal { ok, show_checkbox, checkbox_label, checked, pressed_ok, .. } => {
                        push_button(popup_ok_box(*show_checkbox), ok, true, *pressed_ok);
                        if *show_checkbox {
                            if *checked {
                                if let Some(font) = btn_font {
                                    buttons.push(Spec::Text { rect: layout.checkbox_x_rect, font: font.to_string(), justification: 0xC, text: "X".into() });
                                }
                            }
                            buttons.push(Spec::Pic { rect: layout.checkbox_rect, file: layout.checkbox_file.clone(), frame: 0, stretch: true, see_through: None });
                            if let Some(font) = layout.checkbox_text_font.as_deref().or(btn_font) {
                                buttons.push(Spec::Text { rect: layout.checkbox_text_rect, font: font.to_string(), justification: layout.checkbox_text_just, text: checkbox_label.clone() });
                            }
                        }
                    }
                    PopupKind::HelpBook { close, highlight, pressed, .. } => {
                        for (k, label) in [close.as_str(), "<<", ">>"].into_iter().enumerate() {
                            push_button(popup_book_button_box(k, *highlight, &layout), label, *highlight == k, *pressed == Some(k));
                        }
                    }
                }
                // The lines (Q151 d / interface.md rule 55), each centred in its box.
                if let Some(font) = popup_text_font.clone().or(layout.text_font).or_else(|| btn_font.map(str::to_string)) {
                    for (k, line) in p.lines.iter().enumerate() {
                        buttons.push(Spec::Text { rect: popup_line_box(p.lines.len(), k), font: font.clone(), justification: 0xC, text: line.clone() });
                    }
                }
                out.splice(0..0, buttons);
            }
        }
        Some(([r - l, b - t], out))
    }

    /// Where the question's lines land (left, top, width) in layout pixels,
    /// for the log.
    fn popup_text_places(&mut self) -> Vec<(i32, i32, i32)> {
        let Some(p) = self.popup.clone() else { return Vec::new() };
        let Some(dialog) = self.control(Panel::Popup.layout_id()) else { return Vec::new() };
        let font = self.controls(dialog).into_iter().find_map(|(c, _)| match &c.kind {
            Kind::Text { text, pictures: None } if self.name_of(c) == "IDCTL_POPUP_TEXT1" => self.tags.string(text.font).map(str::to_string),
            _ => None,
        });
        let Some(font) = font else { return Vec::new() };
        self.load_font(&font);
        let Some(Some(f)) = self.fonts.get(&font.to_ascii_lowercase()) else { return Vec::new() };
        p.lines
            .iter()
            .enumerate()
            .map(|(k, line)| {
                let w = gui_draw::text_width(f, line);
                let (x, ty) = gui_draw::text_origin(popup_line_box(p.lines.len(), k), 0xC, w, f.char_height, 1.0);
                (x, ty, w)
            })
            .collect()
    }

    fn popup_local_point(&self, frame: [f32; 4], at: Vec2) -> Option<(f32, f32)> {
        let dialog = self.control(Panel::Popup.layout_id())?;
        let [fl, ft, fw, _] = frame;
        let k = fw / self.screen[0] as f32;
        if k <= 0.0 {
            return None;
        }
        // Window pixels -> layout pixels from the panel's top-left.
        let x = ((at.x - fl) / k) / self.scale - dialog.rect[0] as f32;
        let y = ((at.y - ft) / k) / self.scale - dialog.rect[1] as f32;
        Some((x, y))
    }

    fn popup_contains(&self, frame: [f32; 4], at: Vec2) -> bool {
        let Some(dialog) = self.control(Panel::Popup.layout_id()) else { return false };
        let Some((x, y)) = self.popup_local_point(frame, at) else { return false };
        let h = (dialog.rect[3] - dialog.rect[1]) as f32;
        x >= 0.0 && x < POPUP_TEXT_WIDTH as f32 && y >= 0.0 && y < h
    }

    /// The popup's button or checkbox under window point `at` (6e-6 / Batch 1 B1-7 / B1-F1).
    fn popup_hit_at(&self, frame: [f32; 4], at: Vec2) -> Option<PopupHit> {
        let p = self.popup.as_ref()?;
        let dialog = self.control(Panel::Popup.layout_id())?;
        let (x, y) = self.popup_local_point(frame, at)?;
        let inside = |r: [i32; 4]| x >= r[0] as f32 && x < r[2] as f32 && y >= r[1] as f32 && y < r[3] as f32;
        let layout = self.popup_layout(dialog);
        match &p.kind {
            PopupKind::Portal { highlight, .. } => {
                (0..2).map(|k| popup_button_box(k, *highlight)).position(inside).map(PopupHit::Button)
            }
            PopupKind::HelpNormal { show_checkbox, .. } => {
                if inside(popup_ok_box(*show_checkbox)) {
                    Some(PopupHit::Button(0))
                } else if *show_checkbox && inside(popup_checkbox_hit_box(&layout)) {
                    Some(PopupHit::Checkbox)
                } else {
                    None
                }
            }
            PopupKind::HelpBook { highlight, .. } => {
                (0..3).map(|k| popup_book_button_box(k, *highlight, &layout)).position(inside).map(PopupHit::Button)
            }
        }
    }

    /// The control under screen point (`x`, `y`) of drawn picture `d`
    /// standing at (`left`, `top`): the first listed is on top; texts and
    /// the flashes parked off screen don't count.
    fn control_at(&self, d: Drawn, left: f32, top: f32, x: f32, y: f32) -> Option<String> {
        let dialog = self.control(d.layout_id())?;
        let (px, py) = (x - left, y - top);
        self.controls(dialog)
            .into_iter()
            .filter(|(c, r)| r[2] > r[0] && r[3] > r[1] && r[1] < 480 && !matches!(c.kind, Kind::Text { pictures: None, .. }))
            .find(|(_, r)| {
                let [l, t, r, b] = r.map(|v| gui_draw::scaled(v, self.scale) as f32);
                px >= l && px < r && py >= t && py < b
            })
            .map(|(c, _)| self.name_of(c))
    }

    /// Draws a picture `size` layout pixels big from `specs`, loading the
    /// pictures and fonts it needs.
    fn draw(&mut self, origin: [i32; 2], size: [i32; 2], specs: &[Spec], scale: f32) -> gui_draw::Canvas {
        for s in specs {
            match s {
                Spec::Pic { file, .. } | Spec::Stretch { file, .. } | Spec::Lower { file, .. } | Spec::Map { arrow: Some((file, ..)), .. } => self.load_file(file),
                Spec::Bar { file, black, .. } => {
                    self.load_file(file);
                    self.load_file(black);
                }
                Spec::Text { font, .. } => self.load_font(font),
                Spec::Map { .. } => {}
            }
        }
        let mut pieces = Vec::new();
        for s in specs {
            match s {
                Spec::Pic { rect, file, frame, stretch, see_through } => {
                    let Some(Some(frames)) = self.files.get(&file.to_ascii_lowercase()) else { continue };
                    let Some(mut pic) = frames.get(*frame % frames.len().max(1)).and_then(Pic::of) else { continue };
                    pic.see_through = see_through.unwrap_or(pic.see_through);
                    pieces.push(Piece::Picture { rect: *rect, pic, stretch: *stretch });
                }
                Spec::Bar { rect, file, black, shown } => {
                    let first = |f: &str| self.files.get(&f.to_ascii_lowercase()).and_then(|f| f.as_ref()).and_then(|f| f.first()).and_then(Pic::of);
                    let (Some(pic), Some(black)) = (first(file), first(black)) else { continue };
                    pieces.push(Piece::Bar { rect: *rect, pic, black, shown: *shown });
                }
                Spec::Stretch { rect, file, frame } => {
                    let Some(Some(frames)) = self.files.get(&file.to_ascii_lowercase()) else { continue };
                    let Some(pic) = frames.get(*frame % frames.len().max(1)).and_then(Pic::of) else { continue };
                    pieces.push(Piece::Picture { rect: *rect, pic, stretch: true });
                }
                Spec::Lower { rect, file, frame, rows } => {
                    let Some(Some(frames)) = self.files.get(&file.to_ascii_lowercase()) else { continue };
                    let Some(pic) = frames.get(*frame % frames.len().max(1)).and_then(Pic::of) else { continue };
                    pieces.push(Piece::Lower { rect: *rect, pic, rows: *rows });
                }
                Spec::Text { rect, font, justification, text } => {
                    let Some(Some(f)) = self.fonts.get(&font.to_ascii_lowercase()) else { continue };
                    pieces.push(Piece::Text { rect: *rect, font: f, justification: *justification, text: text.clone() });
                }
                Spec::Map { rect, view, arrow, own, .. } => {
                    let Some(m) = &self.map else { continue };
                    let pixels = if *own { &m.own } else { &m.pixels };
                    let arrow = arrow.as_ref().and_then(|(file, frame, at)| {
                        let frames = self.files.get(&file.to_ascii_lowercase())?.as_ref()?;
                        frames.get(*frame % frames.len().max(1)).and_then(Pic::of).map(|p| (p, *at))
                    });
                    pieces.push(Piece::Map { rect: *rect, pixels, view: *view, arrow });
                }
            }
        }
        gui_draw::draw(origin, size, scale, &pieces, &self.palette)
    }

    /// M5 5g-3 (`potions.md` rule 35): the status icons, each at its
    /// layout place standing on the picture's bottom. A potion: the lower
    /// part (the time left) from its picture's frame 1, the part used
    /// from frame 0 (each potion `.pba` has two frames: 0 is a black
    /// square with the gold outline, 1 the picture; the user saw a black
    /// background and a gold outline where it is used). The spinning mask
    /// shrunk to its own place (57 x 57 into 48 x 48; Q143 c: each icon is
    /// clipped to its place and the user saw no cut edges), at 10 frames a
    /// second.
    fn status_specs(&self) -> Option<([i32; 2], Vec<Spec>)> {
        let [w, h] = STATUS_SIZE;
        let mut out = Vec::new();
        for (k, shown) in self.status.iter().enumerate() {
            let Some(shown) = shown else { continue };
            let Some(c) = self.control(&format!("IDCTL_TIMER_{}", k + 1)) else { continue };
            let [l, t, r, b] = c.rect;
            let tall = b - t;
            match shown {
                StatusShown::Mask => {
                    let Some(file) = self.mask_file() else { continue };
                    let frame = (self.panels.now_ms / (1000.0 / MASK_FPS)) as usize;
                    out.push(Spec::Stretch { rect: [l, h - tall, r, h], file, frame });
                }
                StatusShown::Potion { file: Some(file), percent, .. } => {
                    let rect = [l, h - tall, r, h];
                    let rows = (tall as i64 * percent / 100).clamp(0, tall as i64) as u32;
                    out.push(Spec::Lower { rect, file: file.clone(), frame: 1, rows });
                    out.push(Spec::Pic { rect, file: file.clone(), frame: 0, stretch: true, see_through: None });
                }
                StatusShown::Potion { file: None, .. } => {}
                // M6 6a-1: drawn whole at its place; a picture of several
                // frames animates at 10 a second like the mask (potions.md
                // rule 35, last point: no duration).
                StatusShown::Hook { file: Some(file), .. } => {
                    let frame = (self.panels.now_ms / (1000.0 / MASK_FPS)) as usize;
                    out.push(Spec::Pic { rect: [l, h - tall, r, h], file: file.clone(), frame, stretch: true, see_through: None });
                }
                StatusShown::Hook { file: None, .. } => {}
            }
        }
        Some(([w, h], out))
    }

    /// The spinning mask's file (`IDCTL_TIMER_7`).
    fn mask_file(&self) -> Option<String> {
        match &self.control("IDCTL_TIMER_7")?.kind {
            Kind::Text { pictures: Some(p), .. } => self.tags.string(p.bitmap).map(str::to_string),
            _ => None,
        }
    }

    /// How many frames a `.pba` has (0 if not loaded).
    fn frames(&mut self, file: &str) -> usize {
        self.load_file(file);
        self.files.get(&file.to_ascii_lowercase()).and_then(|f| f.as_ref()).map_or(0, Vec::len)
    }

    /// The level-up flame's picture file (`flame14.pba`, from the layout).
    fn flame_file(&self) -> Option<String> {
        self.control(LEVEL_FLAME).and_then(|c| match &c.kind {
            Kind::Text { pictures: Some(p), .. } => self.tags.string(p.bitmap).map(str::to_string),
            _ => None,
        })
    }

    /// `magic-map.md` rule 30 (M6 6d-3): the map key or a left click on
    /// the mini-map toggles the window, only if the map is active; nothing
    /// else is checked (not handsOff, not a conversation).
    pub(crate) fn toggle_map(&mut self, how: &str) {
        if self.map.as_ref().is_some_and(|m| m.active) {
            self.panels.toggle_map(&format!("{how} (magic-map.md rule 30)"));
        } else {
            let line = format!("{how}: the map is not active (or this world has none); nothing (magic-map.md rule 30)");
            self.note(line);
        }
    }

    /// The shown rectangle of a drawn picture on the screen, pixels.
    fn rect(&self, d: Drawn) -> Option<[f32; 4]> {
        self.control(d.layout_id()).map(|c| c.rect.map(|v| gui_draw::scaled(v, self.scale) as f32))
    }
}

/// What Connor carries, for the bars (4c-3).
fn inventory_view(gui: &Gui, items: &kq8_core::item::Items) -> InvView {
    let mut v = InvView::default();
    let mut carried: Vec<&kq8_core::item::ItemObject> = items.objects.iter().filter(|o| o.carried_by("Connor")).collect();
    carried.sort_by_key(|o| o.added);
    for o in carried {
        let Some(t) = items.kind(&o.kind) else { continue };
        let file = gui.file_of(&t.picture);
        v.counts.insert(o.name.clone(), (o.quantity, t.category.clone()));
        match t.category.as_str() {
            "QuestItem" => v.quest.push((o.name.clone(), file)),
            "MaskPiece" => v.mask = Some((o.name.clone(), file)),
            "Money" => v.gold = Some((o.name.clone(), o.quantity, file)),
            "Rope" => v.rope = Some(o.name.clone()),
            "Rock" => v.rocks = Some((o.name.clone(), o.quantity, file)),
            kq8_core::magic_map::MAP_CATEGORY => v.map_item = Some(o.name.clone()),
            "HealthItem" => {
                if let Some(k) = kq8_core::connor_inventory::SLOT_TYPES.iter().position(|s| s.eq_ignore_ascii_case(&o.kind)) {
                    v.slots[k] = Some((o.name.clone(), o.quantity, file));
                }
            }
            _ => {}
        }
    }
    v
}

/// One drawn picture's node.
#[derive(Component)]
pub struct GuiPicture(usize);

/// Spawns one hidden node per drawn picture.
pub fn setup_gui(mut commands: Commands, gui: Option<Res<Gui>>, mut images: ResMut<Assets<Image>>) {
    if gui.is_none() {
        return;
    }
    for k in 0..DRAWN.len() {
        let image = images.add(Image::new_fill(Extent3d { width: 1, height: 1, depth_or_array_layers: 1 }, TextureDimension::D2, &[0, 0, 0, 0], TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::default()));
        commands.spawn((
            Node { position_type: PositionType::Absolute, left: Val::Percent(0.0), top: Val::Percent(100.0), width: Val::Percent(0.0), height: Val::Percent(0.0), ..default() },
            // 4c-10: the picture fills its box exactly (Bevy's default
            // keeps its proportions and centres it, which left the world
            // showing at the meters' ends, the user's check).
            ImageNode { image_mode: bevy::ui::widget::NodeImageMode::Stretch, ..ImageNode::new(image) },
            Visibility::Hidden,
            GuiPicture(k),
        ));
    }
}

/// The last experience percent the meters showed (`interface.md` rule
/// 26a): 0 when the program starts, never reset, not even by a world
/// change.
static LAST_EXPERIENCE_PERCENT: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// One game update (15 per second), after the scripts and Connor: the
/// stats events, handsOff, the script commands, `--key`, and what the
/// slots show.
#[allow(clippy::too_many_arguments)]
pub fn gui_step(
    gui: Option<ResMut<Gui>>,
    sim: Option<ResMut<DoorSim>>,
    connor: Option<Res<ConnorSim>>,
    mut key_at: ResMut<KeyAt>,
    mut actions: ResMut<BarActions>,
    mut speech: ResMut<crate::talk_view::Speech>,
    mut menu: Option<ResMut<crate::menu_view::MenuView>>,
    mut sound: Option<ResMut<crate::sound_view::SoundSim>>,
    mut debug_hud: Option<ResMut<crate::terrain_view::DebugHudShown>>,
    change: Res<crate::world_build::WorldChange>,
    shared: Res<Shared>,
    keys: Res<ButtonInput<KeyCode>>,
) {
    let (Some(mut gui), Some(mut sim)) = (gui, sim) else { return };
    let gui = &mut *gui;
    let updates = sim.active.world.updates;
    // Test keys (`--key NAME,N`); `popup:`, `help:`, `f1`, `menu:`, and `escape`
    // are the popup or menu step's (M6 6e-6 / Batch 1 B1-7 / M4 4f-3).
    let (due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut key_at.0)
        .into_iter()
        .partition(|(name, n)| {
            let lower = name.to_ascii_lowercase();
            updates >= *n
                && !lower.starts_with("popup:")
                && !lower.starts_with("help:")
                && !lower.starts_with("menu:")
                && lower != "f1"
                && lower != "f2"
                && lower != "f5"
                && lower != "pt"
                && lower != "pt-depth"
                && lower != "pt-material"
                && lower != "pt-lights"
                && lower != "pt-ambient"
                && lower != "pt-fill"
                && lower != "pt-filter"
                && lower != "pt-water"
                && lower != "pt-metal"
                && lower != "pt-plate"
                && lower != "pt-reconstruct"
                && lower != "escape"
        });
    key_at.0 = later;
    for (name, _) in due {
        let how = format!("test --key {name} before update {updates}");
        match name.to_ascii_lowercase().as_str() {
            "space" => gui.panels.toggle_bottom(&how),
            "tab" => gui.toggle_map(&how),
            // M6 6d-4 test keys: a pan or zoom drag of so many layout
            // pixels on the map, through the same rules as the mouse.
            k if k.starts_with("mappan:") || k.starts_with("mapzoom:") => {
                let n: Vec<f64> = k.split(':').skip(1).filter_map(|v| v.parse().ok()).collect();
                let w = &mut sim.active.world;
                let line = match (w.map.as_mut(), k.starts_with("mappan:"), n.as_slice()) {
                    (Some(m), true, [dx, dy]) => {
                        m.view.pan(*dx, *dy);
                        Some(m.view)
                    }
                    (Some(m), false, [dx]) => {
                        m.view.zoom(*dx);
                        Some(m.view)
                    }
                    _ => None,
                }
                .map(|v| {
                    w.map_view = v;
                    format!("update {updates}: {how}: view ({:.2}, {:.2})-({:.2}, {:.2}), shown {:.1} x {:.1} layout px (magic-map.md rules 22-24)", v.left, v.top, v.right, v.bottom, v.width(), v.height())
                })
                .unwrap_or_else(|| format!("update {updates}: {how}: no map, or not mappan:DX:DY / mapzoom:DX; nothing"));
                w.map_log.push(line);
            }
            "f4" => crate::door_view::flip_ai(&mut sim, &how),
            "f3" => crate::door_view::flip_god(&mut sim, &how),
            "f12" => {
                if let Some(hud) = debug_hud.as_mut() {
                    hud.0 = !hud.0;
                    shared.log.lock().unwrap().summary(format!(
                        "update {updates}: {how}: on-screen debug text {}",
                        if hud.0 { "shown" } else { "hidden" }
                    ));
                }
            }
            // ranged-weapons.md rule 1 (M5 5f-3): Delete (Draw), Alt (Away).
            "delete" => sim.active.world.ask_weapon(kq8_core::weapons::Ask::Draw, &format!("update {updates}: {how} (Draw)")),
            "alt" => sim.active.world.ask_weapon(kq8_core::weapons::Ask::Away, &format!("update {updates}: {how} (Away)")),
            k if k.len() == 1 && ("1"..="8").contains(&k) => actions.0.push(BarAction::Key { slot: k.parse::<usize>().unwrap_or(1) - 1, how }),
            // A click on a control of the bars: left:NAME / right:NAME.
            k if k.starts_with("left:") || k.starts_with("right:") => {
                let (button, control) = name.split_once(':').unwrap_or_default();
                let control = control.to_ascii_uppercase();
                let left = button.eq_ignore_ascii_case("left");
                match (control.as_str(), gui.item_at(&control, left)) {
                    ("IDCTL_INVBAR_QUESTL", _) if left => actions.0.push(BarAction::Scroll { by: -1, how }),
                    ("IDCTL_INVBAR_QUESTR", _) if left => actions.0.push(BarAction::Scroll { by: 1, how }),
                    (MINIMAP, _) if left => gui.toggle_map(&how),
                    // magic-map.md rule 32 (M6 6d-6): the page arrows.
                    ("IDCTL_MAPWIN_LEFT", _) if left => sim.active.world.map_page(-1, &format!("update {updates}: {how}")),
                    ("IDCTL_MAPWIN_RIGHT", _) if left => sim.active.world.map_page(1, &format!("update {updates}: {how}")),
                    // Rules 38, 39 (M6 6d-7): the "Go" button.
                    (MAP_GO, _) if left => sim.active.map_go(&format!("update {updates}: {how}")),
                    (_, Some(item)) => actions.0.push(BarAction::Item { item, left, how }),
                    _ => {
                        let line = format!("update {updates}: {how}: nothing there; nothing (inventory.md rule 10)");
                        gui.note(line);
                    }
                }
            }
            other => {
                let line = format!("update {updates}: test --key {other}: not a panel key; nothing");
                gui.note(line);
            }
        }
    }
    // inventory.md rules 6, 9-11, interface.md rule 40: the bars' clicks
    // and keys since the last update.
    for action in std::mem::take(&mut actions.0) {
        let w = &mut sim.active.world;
        match action {
            BarAction::Scroll { by, how } => {
                // Rule 6: +-1, then kept between 0 and count - 7; the held
                // item still counts (rule 7).
                let count = gui.inv.quest.len();
                let before = gui.quest_first;
                gui.quest_first = (before as i64 + by as i64).clamp(0, count.saturating_sub(7) as i64) as usize;
                let line = format!("update {updates}: quest strip arrow {by:+} ({how}): first shown {before} -> {} of {count} (inventory.md rule 6)", gui.quest_first);
                gui.note(line);
            }
            BarAction::Key { slot, how } => match kq8_core::connor_inventory::slot_item(w, slot) {
                Some(name) => {
                    kq8_core::connor_inventory::bar_click(w, &name, true, gui.hands_off, &how);
                }
                _ => {
                    let line = format!("update {updates}: {how}: slot {} is empty; nothing (interface.md rule 40)", slot + 1);
                    gui.note(line);
                }
            },
            BarAction::Item { item, left, how } => {
                if kq8_core::connor_inventory::bar_click(w, &item, left, gui.hands_off, &how)
                    == kq8_core::connor_inventory::BarResult::Menu
                {
                    if let Some(m) = menu.as_mut() {
                        m.request_open_from_gameplay(&change.current, &how, sound.as_deref_mut(), &shared);
                    }
                }
            }
        }
    }
    // talking.md rule 20: a description is a plain voice; a new one stops
    // the last one.
    for v in std::mem::take(&mut sim.active.world.item_voices) {
        if let Some(id) = gui.description.take() {
            speech.voices.push(crate::talk_view::VoiceOrder::Stop { line: id });
        }
        if let Some(path) = v.path {
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1 << 62);
            let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            gui.description = Some(id);
            speech.voices.push(crate::talk_view::VoiceOrder::Start { line: id, path, at: None, why: v.why });
        }
    }
    // Rule 15: handsOff going on or off.
    let hands_off = connor.as_ref().is_some_and(|c| c.hands_off);
    gui.hands_off = hands_off;
    // azriel-hammer.md rule 3 (Q148 e): the hammer throw's handsOff is the
    // "pointer kept" form — it blocks keys and clicks (`gui.hands_off`)
    // while leaving the panels, spinning mask, and mouse pointer visible.
    let screen_off = connor.as_ref().is_some_and(|c| screen_hands_off(c.hands_off, c.throw.is_some()));
    gui.hide_pointer = screen_off;
    gui.panels.hands_off(screen_off);
    // M5 5g-3 (potions.md rule 35): the spinning mask takes a status icon
    // place like a potion (STAND-IN, Q143: first free).
    {
        use kq8_core::potions::{free_place, take_place, StatusIcon};
        let places = &mut sim.active.world.status_icons;
        let has = places.contains(&Some(StatusIcon::Mask));
        let change = match (gui.panels.mask_icon, has) {
            (true, false) => take_place(places, StatusIcon::Mask).map(|k| format!("the spinning mask takes IDCTL_TIMER_{}", k + 1)),
            (false, true) => free_place(places, &StatusIcon::Mask).map(|k| format!("the spinning mask leaves IDCTL_TIMER_{}", k + 1)),
            _ => None,
        };
        if let Some(line) = change {
            gui.note(format!("update {updates}: {line} (potions.md rule 35; first free: stand-in, Q143)"));
        }
    }
    let status: [Option<StatusShown>; kq8_core::potions::ICON_PLACES] = sim.active.world.status_icons.clone().map(|p| {
        p.map(|icon| match icon {
            kq8_core::potions::StatusIcon::Mask => StatusShown::Mask,
            kq8_core::potions::StatusIcon::Hook(hook) => {
                let file = sim.active.world.items.kind(hook.item_type()).and_then(|t| t.extra.clone()).and_then(|tag| gui.file_of(&tag));
                StatusShown::Hook { name: hook.name(), file }
            }
            kq8_core::potions::StatusIcon::Potion(item) => {
                let w = &sim.active.world;
                let running = w.potions.iter().find(|r| r.item == item);
                let file = running.and_then(|r| w.items.kind(&r.kind)).and_then(|t| t.extra.clone()).and_then(|tag| gui.file_of(&tag));
                StatusShown::Potion { item, file, percent: running.map_or(0, |r| r.percent()) }
            }
        })
    });
    if status != gui.status {
        for (k, (old, new)) in gui.status.clone().iter().zip(&status).enumerate() {
            if old != new {
                let what = match new {
                    None => "empty".to_string(),
                    Some(StatusShown::Mask) => "the spinning mask".to_string(),
                    Some(StatusShown::Hook { name, file }) => format!("the hook icon {name}, {} (ropeandhook.md rule 7)", file.as_deref().unwrap_or("no picture")),
                    Some(StatusShown::Potion { item, file, percent }) => format!("{item} {} at {percent} % (its lowest {} of 48 rows from frame 1, the rest frame 0)", file.as_deref().unwrap_or("no picture"), 48 * percent / 100),
                };
                gui.note(format!("update {updates}: IDCTL_TIMER_{}: {what} (potions.md rule 35)", k + 1));
            }
        }
        gui.status = status;
    }
    // Rule 15: the script commands.
    for order in std::mem::take(&mut sim.active.world.gui_orders) {
        match order {
            kq8_core::world::GuiOrder::Set { group, on, at } => {
                gui.panels.set(group, on, &at);
            }
            kq8_core::world::GuiOrder::Status { at } => {
                let line = format!("update {updates}: {at}: getGuiStatus: {}", gui.panels.status());
                gui.note(line);
            }
            // M4 4e-3: interface.md rule 16 (built in 4c-2).
            kq8_core::world::GuiOrder::Conversation { start, at } => {
                gui.note(format!("update {updates}: {at}"));
                gui.panels.conversation(start);
            }
        }
    }
    // M6 6d-3: the magic map as the panels show it.
    if let Some(m) = &sim.active.world.map {
        let shown = gui.map.get_or_insert_with(MapShown::default);
        if shown.version != Some(m.version) {
            shown.pixels = m.shown_picture().to_vec();
            shown.own.clone_from(&m.picture);
            shown.version = Some(m.version);
        }
        shown.other = m.other.is_some();
        shown.go_lit = m.go_lit;
        let was_active = shown.active;
        shown.active = m.active;
        shown.view = m.view.as_array();
        shown.mini_view = m.mini_view.as_array();
        shown.pixel = m.last_pixel;
        shown.frame = m.frame;
        shown.arrow_file.clone_from(&m.keys.arrow_pba);
        let number = m.other.as_ref().map_or(m.keys.map_name, |o| o.keys.map_name);
        if shown.name_number != number || shown.name.is_empty() {
            shown.name_number = number;
            // Rule 8: 500.MSG noun 0 verb 0 case n; a line break gives two lines.
            let n = number.unwrap_or(0);
            let text = sim.active.world.talk.book.files.get(&500).and_then(|(_, f)| f.lines.iter().find(|l| l.tuple.noun == 0 && l.tuple.verb == 0 && l.tuple.case as u32 == n)).map(|l| l.raw.clone());
            shown.name = text.as_deref().unwrap_or("").split('\n').map(|l| l.trim_end_matches('\r').to_string()).filter(|l| !l.is_empty()).take(2).collect();
            let line = format!("update {updates}: the map's name plate: 500.MSG 0 0 {n}: {:?} ({} line(s); magic-map.md rule 8)", shown.name, shown.name.len());
            gui.note(line);
        }
        if was_active != m.active {
            let line = format!("update {updates}: the map is {} (magic-map.md rule 2): the map key and the mini-map slot {}", if m.active { "active" } else { "not active" }, if m.active { "work" } else { "do nothing" });
            gui.note(line);
        }
    }
    // Rules 34-35: the slot pictures follow what Connor wears.
    let (types, why) = kq8_core::inventory::slot_types(&sim.active.world.items, "Connor");
    // 4c-4: the item in hand and the pointer (inventory.md rules 7, 9).
    let hand = kq8_core::connor_inventory::hand(&mut sim.active.world);
    // fighting.md rule 39 (manual): with a hand weapon ready the pointer
    // is the sword; Ctrl held gives the play pointer.
    let ctrl = keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::ControlRight);
    // ranged-weapons.md rules 11, 12 (M5 5f-3): by the mode at the list
    // switch: hand the sword, ranged the bow, none the play pointer; Ctrl
    // with a weapon ready: the play pointer.
    let mode = connor.as_ref().map_or(sim.active.world.weapon_mode, |c| c.set_mode);
    let pointer = hand.as_ref().and_then(|(_, kind)| sim.active.world.items.kind(kind).and_then(|t| t.cursor.clone())).unwrap_or_else(|| {
        match mode {
            _ if ctrl => PLAY_POINTER,
            kq8_core::weapons::WeaponMode::Hand => SWORD_POINTER,
            kq8_core::weapons::WeaponMode::Ranged => BOW_POINTER,
            kq8_core::weapons::WeaponMode::None => PLAY_POINTER,
        }
        .to_string()
    });
    let hand = hand.map(|(n, _)| n);
    if hand != gui.hand || pointer != gui.pointer {
        let line = format!("update {updates}: the item in hand {:?} -> {hand:?}; the pointer {pointer} (inventory.md rules 7, 9, 12)", gui.hand);
        gui.note(line);
        gui.hand = hand;
        gui.pointer = pointer;
    }
    let worn: [Option<String>; 3] = types.clone().map(|t| {
        t.and_then(|t| sim.active.world.items.objects.iter().find(|o| o.carried_by("Connor") && o.kind == t).map(|o| o.name.clone()))
    });
    gui.slot_items = worn;
    // 4c-3: what the bars show; new items and higher counts blink (rule
    // 44); a new quest item or mask piece pops the top bar (rule 13).
    // On initial world load or save restore (`first_inv`), existing slots are
    // populated silently with no blink (Q209 b, `interface.md` rule 44 /
    // "Do not reproduce": the original blinks every occupied slot except the
    // mini-map as an accidental side effect of reusing the pickup add path).
    let inv = inventory_view(gui, &sim.active.world.items);
    if inv != gui.inv {
        let now = gui.panels.now_ms;
        let mut news = Vec::new();
        if !gui.first_inv {
            for (name, (count, category)) in &inv.counts {
                let before = gui.inv.counts.get(name).map(|(c, _)| *c);
                if before.is_none_or(|b| *count > b) {
                    gui.blinks.insert(name.clone(), now);
                    if before.is_none() && (category == "QuestItem" || category == "MaskPiece") {
                        news.push(name.clone());
                    }
                }
            }
        }
        let line = format!(
            "update {updates}: the bars show: quest strip {:?} (first shown {}), mask {:?}, gold {:?}, slots {:?}, rope {:?}, rocks {:?}, map {:?}; blinking {:?}",
            inv.quest.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
            gui.quest_first,
            inv.mask.as_ref().map(|(n, _)| n),
            inv.gold.as_ref().map(|(n, c, _)| (n, c)),
            inv.slots.iter().map(|s| s.as_ref().map(|(_, c, _)| *c).unwrap_or(0)).collect::<Vec<_>>(),
            inv.rope,
            inv.rocks.as_ref().map(|(n, c, _)| (n, c)),
            inv.map_item,
            gui.blinks.keys().collect::<Vec<_>>()
        );
        gui.note(line);
        gui.inv = inv;
        gui.first_inv = false;
        let count = gui.inv.quest.len();
        gui.quest_first = gui.quest_first.min(count.saturating_sub(7));
        if !news.is_empty() {
            gui.panels.pop_top(&format!("new in the inventory: {news:?} (rule 13)"));
        }
    }
    if types != gui.slot_types {
        let items = &sim.active.world.items;
        let files = types.clone().map(|t| t.and_then(|t| items.kind(&t).map(|k| k.picture.clone())).and_then(|tag| gui.file_of(&tag)));
        let line = format!(
            "update {updates}: slot pictures armour {:?} ({why}), hand {:?}, ranged {:?}: files {files:?} (interface.md rules 34-35)",
            types[0], types[1], types[2]
        );
        gui.note(line);
        gui.slot_types = types;
        gui.slot_files = files;
    }
    // Rule 24: after every stats event on Connor, all values are sent.
    let events = sim.active.world.connor_stats_events;
    let Some(stats) = sim.active.world.connor_stats else { return };
    if gui.stats_events == Some(events) {
        return;
    }
    let first = gui.stats_events.is_none();
    gui.stats_events = Some(events);
    // interface.md rule 21: health percent is 0 while Connor is dead (dying states).
    let dead = sim.active.world.connor_dying
        || connor.as_ref().is_some_and(|c| matches!(c.walker.mode, kq8_core::connor::Mode::Dying | kq8_core::connor::Mode::Dead));
    let red = kq8_core::potions::red_numbers(&sim.active.world.potions);
    let old_level = gui.meters.level;
    let sent = gui.meters.send(&stats, dead, red);
    let width = |name: &str| {
        gui.control(name).map_or(0, |c| (gui_draw::scaled(c.rect[2], gui.scale) - gui_draw::scaled(c.rect[0], gui.scale)).max(0) as u32)
    };
    let (hw, ew) = (width("IDCTL_METERS_HEALTH"), width("IDCTL_METERS_EXP"));
    let exp = match sent.experience_percent {
        Some(p) => format!("{p} % (bar {} of {ew} px)", meters::bar_width(ew, p)),
        None => "not sent (unchanged, rule 22)".into(),
    };
    let line = format!(
        "update {updates}: {}: Connor {:?} level {}: sent armour {}, hand {}, ranged {}, health {} % (bar {} of {hw} px), experience {exp}, level {}; flashes {:?}; red armour {}, hand {}, ranged {} (interface.md rules 20-24, 32-33, potions.md rule 37)",
        if first { "the screen opens".to_string() } else { format!("stats event #{events}") },
        stats.stats.0,
        stats.level,
        sent.numbers[0],
        sent.numbers[1],
        sent.numbers[2],
        sent.health_percent,
        meters::bar_width(hw, sent.health_percent),
        sent.level,
        sent.flashes.iter().map(|s| s.name()).collect::<Vec<_>>(),
        sent.red[0],
        sent.red[1],
        sent.red[2]
    );
    gui.note(&line);
    shared.log.lock().unwrap().detail(format!("gui: {line}"));
    let now = gui.panels.now_ms;
    for s in &sent.flashes {
        let k = Slot::ALL.iter().position(|x| x == s).expect("listed");
        gui.flashes[k] = Some(now);
    }
    // interface.md rule 26a (Q159, Q209 a): synchronize the last shown
    // experience percent on screen open silently. In the original, STATS.AUD
    // starts during world load while SFX and speech are muted to 0 until
    // world.cs Begin after the first rendered frame (SoundSystem::mute_for_world_load).
    // We also keep the `!first` guard so a load-time STATS.AUD cannot become
    // audible if it is still playing when SoundSystem::update refreshes gains
    // after restore_after_world_load().
    if let Some(p) = sent.experience_percent {
        let last = LAST_EXPERIENCE_PERCENT.swap(p.clamp(0, 100), std::sync::atomic::Ordering::Relaxed);
        let plays = !first && kq8_core::stats::experience_sound_plays(p, last);
        if plays {
            sim.active.world.sounds.push(kq8_core::sound::Start::plain_one_shot(kq8_core::stats::EXPERIENCE_SOUND, format!("experience {p} % (was {last} %)")));
        }
        let line = format!(
            "update {updates}: experience {p} % set (last shown {last} %): {} (interface.md rule 26a{})",
            if plays { "STATS.AUD plays" } else { "no sound" },
            if first { "; initial load silent per Q209 a" } else { "" }
        );
        gui.note(&line);
        shared.log.lock().unwrap().detail(format!("gui: {line}"));
    }
    // Rule 26 (Q149 b, Q209 a): the shown level changed (not when the screen
    // opens; SFX is also muted during world load/restore): the flame from its
    // first frame and LEVEL.AUD.
    if !first && sent.level != old_level {
        gui.level_flame = Some(now);
        sim.active.world.sounds.push(kq8_core::sound::Start::plain_one_shot(kq8_core::stats::LEVEL_UP_SOUND, format!("the meters' level {old_level} -> {}", sent.level)));
        let frames = gui.flame_file().map_or(0, |f| gui.frames(&f));
        let line = format!(
            "update {updates}: level {old_level} -> {}: the level-up flame starts and LEVEL.AUD plays (rule 26; {frames} frames at {ANIMATION_FPS} per second, once: stand-in, not traced)",
            sent.level
        );
        gui.note(&line);
        shared.log.lock().unwrap().detail(format!("gui: {line}"));
    }
    if !first {
        gui.panels.meters_sent(&format!("stats event #{events}"));
    }
}

/// Every frame: real time moves the panels; Space; each picture redrawn
/// when what it shows changed, and placed; the panels' sounds; the
/// caption's place; where clicks are not world clicks.
#[allow(clippy::too_many_arguments)]
pub fn gui_draw(
    pad: Option<Res<crate::gamepad_input::Pad>>,
    gui: Option<ResMut<Gui>>,
    mut sim: Option<ResMut<DoorSim>>,
    time: Res<Time<Real>>,
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    window: Query<&Window, With<bevy::window::PrimaryWindow>>,
    mut actions: ResMut<BarActions>,
    mut nodes: Query<(&GuiPicture, &mut Node, &ImageNode, &mut Visibility)>,
    mut images: ResMut<Assets<Image>>,
    mut cover: ResMut<GuiCover>,
    mut caption: ResMut<CaptionPlace>,
    frame: Res<ScreenFrame>,
    mut status_at: Local<Option<[i32; 4]>>,
    (mut drag, change, mut seen, game_cam): (
        ResMut<MapDrag>,
        Res<crate::world_build::WorldChange>,
        Local<u64>,
        Option<Res<crate::game_camera::GameCam>>,
    ),
) {
    // A new world's panels (M6 6e-2): the status icons are placed again.
    if crate::world_build::new_world(&change, &mut seen) {
        *status_at = None;
    }
    let Some(mut gui) = gui else { return };
    let gui = &mut *gui;
    if gui.bar_key_pressed(&keys) {
        gui.panels.toggle_bottom("Space key");
    }
    // magic-map.md rule 30 (M6 6d-3): the map key, also in handsOff.
    if gui.map_key.is_some_and(|k| keys.just_pressed(k)) {
        gui.toggle_map("the map key");
    }
    // interface.md rule 40: keys 1-8 and the keypad's.
    const DIGITS: [(KeyCode, KeyCode); 8] = [
        (KeyCode::Digit1, KeyCode::Numpad1),
        (KeyCode::Digit2, KeyCode::Numpad2),
        (KeyCode::Digit3, KeyCode::Numpad3),
        (KeyCode::Digit4, KeyCode::Numpad4),
        (KeyCode::Digit5, KeyCode::Numpad5),
        (KeyCode::Digit6, KeyCode::Numpad6),
        (KeyCode::Digit7, KeyCode::Numpad7),
        (KeyCode::Digit8, KeyCode::Numpad8),
    ];
    for (k, (a, b)) in DIGITS.iter().enumerate() {
        if keys.just_pressed(*a) || keys.just_pressed(*b) {
            actions.0.push(BarAction::Key { slot: k, how: format!("key {}", k + 1) });
        }
    }
    gui.panels.update(time.delta_secs_f64() * 1000.0);
    let pad = pad.as_deref().filter(|p| p.active && gui.allows_fps_lock() && !gui.hands_off);
    let inventory = pad.and_then(|p| p.inventory);
    let healing = pad.and_then(|p| p.healing_slot);
    let previous = gui.pad_marks[0];
    let selected = gui.controller_selection(inventory);
    // Flashes that have played out (rule 33: once).
    let fx = gui.control(SLOT_FLASHES[0]).and_then(|c| match &c.kind {
        Kind::Text { pictures: Some(p), .. } => gui.tags.string(p.bitmap).map(str::to_string),
        _ => None,
    });
    let frames = fx.map_or(0, |f| gui.frames(&f)) as f64;
    // Blinks that have played out (rule 44).
    let now = gui.panels.now_ms;
    gui.blinks.retain(|_, start| now - *start < BLINK_MS * BLINKS as f64);
    let flame_frames = gui.flame_file().map_or(0, |f| gui.frames(&f)) as f64;
    if let Some(start) = gui.level_flame.filter(|start| (now - start) / (1000.0 / ANIMATION_FPS) >= flame_frames) {
        gui.level_flame = None;
        gui.note(format!("the level-up flame played out after {:.0} ms ({flame_frames} frames at {ANIMATION_FPS} per second, stand-in Q149 b)", now - start));
    }
    for k in 0..3 {
        if gui.flashes[k].is_some_and(|start| (gui.panels.now_ms - start) / (1000.0 / ANIMATION_FPS) >= frames) {
            gui.flashes[k] = None;
            let line = format!("{} number's flash played out ({frames} frames at {ANIMATION_FPS} per second, stand-in Q108)", Slot::ALL[k].name());
            gui.note(line);
        }
    }
    let [sw, sh] = gui.screen.map(|v| v as f32);
    // 4c-6: screen pixels to window pixels.
    let [fl, ft, fw, _] = frame.0;
    let k = fw / sw;
    let (ww, wh) = window.single().map_or((fw, frame.0[3]), |w| (w.width(), w.height()));
    let mut covered = Vec::new();
    // Each visible panel: what, left, top, width, height (screen pixels).
    let mut places: Vec<(Drawn, f32, f32, f32, f32)> = Vec::new();
    // The top of the highest bottom panel as they slide (the screen's
    // bottom when they are away): the caption stands on it (rule 51).
    // 4c-9, 4c-10 (the user's checks): the spinning mask stands on the
    // bottom bar, but not on the meters when they pop up alone.
    let mut bottom = sh;
    let mut bar_top = sh;
    for p in [Panel::BottomLeft, Panel::Slots, Panel::Meters] {
        if let Some(rect) = gui.rect(Drawn::Panel(p)) {
            let top = kq8_core::panels::place(p, rect, [sw, sh], gui.panels.away(p)).1;
            bottom = bottom.min(top);
            if p != Panel::Meters {
                bar_top = bar_top.min(top);
            }
        }
    }
    for (picture, mut node, image, mut vis) in &mut nodes {
        let d = DRAWN[picture.0];
        let Some(rect) = gui.rect(d) else { continue };
        let (away, panel) = match d {
            Drawn::Panel(p) => (gui.panels.away(p), Some(p)),
            Drawn::Status => (if gui.status.iter().any(Option::is_some) { 0.0 } else { 1.0 }, None),
        };
        // 4c-7 (the user's check in the original, Q111): the status
        // icons at their own size (not scaled with the screen), the
        // spinning mask in the screen's bottom right corner.
        // 4c-8: only the mask is drawn, at its own size (57 x 57).
        if panel.is_none() {
            if let Some(f) = gui.mask_file() {
                gui.frames(&f);
            }
        }
        let ((mut left, top), (w, h)) = match panel {
            Some(p) => (kq8_core::panels::place(p, rect, [sw, sh], away), (rect[2] - rect[0], rect[3] - rect[1])),
            // 4c-9 (the user's check): it rises and falls with the
            // bottom bar, on top of it. 5g-3: the status icons' picture,
            // its right edge at the screen's.
            None => {
                let [w, h] = STATUS_SIZE.map(|v| v as f32);
                ((sw - w, bar_top - h), (w, h))
            }
        };
        // 4c-11: with the corner panels on, the bottom bar's left panel and
        // the magic map stick to the window's left edge (keeping the map's
        // slide offset), while the right panel and spinning mask stick to the
        // window's right edge. Clicks follow, as they use these places.
        left = apply_corners_left(panel, left, w, gui.corners, fl, ww, k);
        if away >= 1.0 {
            *vis = Visibility::Hidden;
            continue;
        }
        *vis = Visibility::Inherited;
        if panel.is_none() {
            let at = [left, top, left + w, top + h].map(|v| v.round() as i32);
            if *status_at != Some(at) {
                *status_at = Some(at);
                let line = format!("status icons at {at:?} of {sw}x{sh} (own size; at the right, on the bottom bar (not on the meters alone) or the screen's bottom: the user's checks, 4c-7 to 4c-10, Q111; 5g-3)");
                gui.note(line);
            }
        }
        node.left = Val::Px(fl + left * k);
        node.top = Val::Px(ft + top * k);
        node.width = Val::Px(w * k);
        node.height = Val::Px(h * k);
        if panel.is_some() {
            covered.push((d.layout_id(), [(fl + left * k) / ww, (ft + top * k) / wh, (fl + (left + w) * k) / ww, (ft + (top + h) * k) / wh]));
            places.push((d, left, top, w, h));
            if let Some(dialog) = gui.control(d.layout_id()).filter(|_| inventory.is_some() || healing.is_some()) {
                let mut slots = Vec::new();
                for (control, rect) in gui.controls(dialog) {
                    let name = gui.name_of(control);
                    let slot = name.strip_prefix("IDCTL_HEALTHBAR_").and_then(|n| n.parse::<usize>().ok())
                        .filter(|n| (1..=8).contains(n));
                    if slot.is_none() && inventory.is_none() { continue; }
                    let Some(item) = gui.item_at(&name, false) else { continue };
                    let [l,t,r,b] = rect.map(|v| gui_draw::scaled(v, gui.scale) as f32);
                    let bounds = [fl+(left+l)*k, ft+(top+t)*k, fl+(left+r)*k, ft+(top+b)*k];
                    slots.push((item, slot, bounds));
                }
                for (item, slot, bounds) in slots {
                    if inventory.is_some() {
                        if selected.as_ref() == Some(&item) { gui.pad_marks[0] = Some(bounds); }
                        gui.pad_slots.push((item, bounds));
                    } else if let Some(n) = slot {
                        gui.pad_marks[if Some(n-1) == healing { 0 } else { n }] = Some(bounds);
                    }
                }
            }
        }
        let Some((size, specs)) = gui.specs(d) else { continue };
        if gui.last.get(d.layout_id()) == Some(&specs) {
            continue;
        }
        let scale = if panel.is_some() { gui.scale } else { 1.0 };
        // 4c-9: drawn where it stands, so its rows match its place.
        let origin = match panel {
            Some(_) => gui.control(d.layout_id()).map_or([0, 0], |c| [c.rect[0], c.rect[1]]),
            None => [0, 0],
        };
        let canvas = gui.draw(origin, size, &specs, scale);
        // Where the drawn picture is see-through (the world shows), by
        // column and row ranges, for the log.
        let clear: Vec<(u32, u32)> = (0..canvas.height).flat_map(|y| (0..canvas.width).map(move |x| (x, y))).filter(|&(x, y)| canvas.at(x, y)[3] == 0).collect();
        if !clear.is_empty() && panel.is_some() {
            let xs = (clear.iter().map(|p| p.0).min().unwrap(), clear.iter().map(|p| p.0).max().unwrap());
            let ys = (clear.iter().map(|p| p.1).min().unwrap(), clear.iter().map(|p| p.1).max().unwrap());
            let line = format!("{} drawn {}x{}: {} see-through pixels, columns {}-{}, rows {}-{}", d.layout_id(), canvas.width, canvas.height, clear.len(), xs.0, xs.1, ys.0, ys.1);
            gui.note(line);
        }
        // Q108 b (interface.md rule 20): each bar's two parts, with the
        // colour drawn at the first pixel of each.
        for s in &specs {
            if let Spec::Bar { rect, file, black, shown } = s {
                let x = |v: i32| (gui_draw::scaled(origin[0] + v, scale) - gui_draw::scaled(origin[0], scale)).max(0) as u32;
                let y = ((gui_draw::scaled(origin[1] + (rect[1] + rect[3]) / 2, scale) - gui_draw::scaled(origin[1], scale)).max(0) as u32).min(canvas.height.saturating_sub(1));
                let (l, r) = (x(rect[0]), x(rect[2]));
                let at = |px: u32| if px < r && px < canvas.width { format!("{:?}", &canvas.at(px, y)[..3]) } else { "none".to_string() };
                let line = format!("{} drawn: bar {file} stretched over {shown} of {} px (first pixel {}), {black} over the rest (first pixel {}) (interface.md rule 20)", d.layout_id(), r - l, at(l), at(l + shown));
                gui.note(line);
            }
        }
        let mut picture = Image::new(Extent3d { width: canvas.width, height: canvas.height, depth_or_array_layers: 1 }, TextureDimension::D2, canvas.rgba, TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::default());
        picture.sampler = ImageSampler::nearest();
        if let Some(mut slot) = images.get_mut(&image.image) {
            *slot = picture;
        }
        // M6 6d-5: the mini-map slot showing its empty picture while the
        // map is active (the item's blink, or no pixel yet).
        if d == Drawn::Panel(Panel::BottomRight) && gui.map.as_ref().is_some_and(|m| m.active) && !specs.iter().any(|s| matches!(s, Spec::Map { .. })) {
            let line = format!("{} drawn: the mini-map slot shows its empty picture (Connor's pixel not known yet; magic-map.md rule 27) at {:.0} ms", d.layout_id(), gui.panels.now_ms);
            gui.note(line);
        }
        // M6 6d-3: each redraw of the map with its view and arrow.
        for s in &specs {
            if let Spec::Map { version, view, arrow, .. } = s {
                let arrow = arrow.as_ref().map_or("no arrow (another world's map, or Connor's pixel not known yet)".to_string(), |(_, frame, at)| format!("arrow frame {frame}, top-left ({:.1}, {:.1}) from the area's centre", at[0], at[1]));
                let line = format!("{} drawn at {:.0} ms: picture version {version}, view ({:.2}, {:.2})-({:.2}, {:.2}) from the area's centre, shown {:.1} x {:.1} layout px; {arrow} (magic-map.md rules 6, 18, 22)", d.layout_id(), gui.panels.now_ms, view[0], view[1], view[2], view[3], view[2] - view[0], view[3] - view[1]);
                gui.note(line);
            }
        }
        gui.last.insert(d.layout_id(), specs);
    }
    cover.0 = covered;
    // The pointer: on the screen's 800 x 600 (or 640 x 480).
    if previous != gui.pad_marks[0] {
        let rect = gui.pad_marks[0];
        gui.note(format!("controller outline {rect:?}, item {selected:?}, healing {healing:?}"));
    }
    let fps_locked = game_cam.as_deref().is_some_and(|cam| cam.is_fps_locked());
    let pointer = window.single().ok().and_then(|w| interface_pointer(w, fps_locked));
    if let Some(c) = pointer {
        let (x, y) = ((c.x - fl) / k, (c.y - ft) / k);
        // interface.md rule 12: the top bar follows the pointer: down at
        // the very top row, up below y 60 of 480, not while the right
        // button is held or it is moving, not up in its popped time.
        let moving = gui.panels.moving(Panel::Top);
        if c.y < ft + 1.0 && !gui.panels.shown(Panel::Top) && !moving && !buttons.pressed(MouseButton::Right) {
            gui.panels.set(kq8_core::panels::Group::Top, true, "the pointer at the top row (rule 12)");
        } else if inventory.is_none() && y > 60.0 / 480.0 * sh && gui.panels.shown(Panel::Top) && !moving && !gui.panels.top_popped() {
            gui.panels.set(kq8_core::panels::Group::Top, false, "the pointer below y 60 (rule 12)");
        }
        // inventory.md rules 6, 9, 10: clicks on the bars (ignored while a modal popup is open).
        for (button, left) in [(MouseButton::Left, true), (MouseButton::Right, false)] {
            if !buttons.just_pressed(button) || gui.popup.is_some() {
                continue;
            }
            let hit = places.iter().find(|(_, l, t, w, h)| x >= *l && x < l + w && y >= *t && y < t + h).copied();
            let Some((d, l, t, ..)) = hit else { continue };
            let Some(control) = gui.control_at(d, l, t, x, y) else { continue };
            let how = format!("{} click on {control}", if left { "left" } else { "right" });
            // M6 6d-4: a press on the map area starts a drag (below).
            if control == MAP_AREA {
                if drag.0.is_none() {
                    drag.0 = Some((left, [x, y], 0));
                    let line = format!("{how}: {} drag starts (magic-map.md rule {})", if left { "pan" } else { "zoom" }, if left { 23 } else { 24 });
                    gui.note(line);
                }
                continue;
            }
            match (control.as_str(), gui.item_at(&control, left)) {
                ("IDCTL_INVBAR_QUESTL", _) if left => actions.0.push(BarAction::Scroll { by: -1, how }),
                ("IDCTL_INVBAR_QUESTR", _) if left => actions.0.push(BarAction::Scroll { by: 1, how }),
                (MINIMAP, _) if left => gui.toggle_map(&how),
                // magic-map.md rule 32 (M6 6d-6): the page arrows.
                ("IDCTL_MAPWIN_LEFT" | "IDCTL_MAPWIN_RIGHT", _) if left => {
                    if let Some(sim) = sim.as_mut() {
                        let at = format!("update {}: {how}", sim.active.world.updates);
                        sim.active.world.map_page(if control == "IDCTL_MAPWIN_LEFT" { -1 } else { 1 }, &at);
                    }
                }
                // Rules 38, 39 (M6 6d-7): the "Go" button.
                (MAP_GO, _) if left => {
                    if let Some(sim) = sim.as_mut() {
                        let at = format!("update {}: {how}", sim.active.world.updates);
                        sim.active.map_go(&at);
                    }
                }
                (_, Some(item)) => actions.0.push(BarAction::Item { item, left, how }),
                _ => {
                    let line = format!("{how}: nothing there; nothing (inventory.md rule 10)");
                    gui.note(line);
                }
            }
        }
    }
    // M6 6d-4 (magic-map.md rules 23-25): the drag, then the follow at this
    // draw; the view is stored on Connor after each change (rule 22).
    if let Some((left, last, moves)) = drag.0 {
        let button = if left { MouseButton::Left } else { MouseButton::Right };
        let at = pointer.map(|c| [(c.x - fl) / k, (c.y - ft) / k]);
        let map = sim.as_mut().and_then(|s| s.active.world.map.as_mut());
        match (map, at) {
            (Some(m), Some(at)) if buttons.pressed(button) => {
                // STAND-IN (open question 6): screen pixels to layout pixels.
                let (dx, dy) = (((at[0] - last[0]) / gui.scale) as f64, ((at[1] - last[1]) / gui.scale) as f64);
                let moved = dx != 0.0 || dy != 0.0;
                if moved {
                    if left {
                        m.view.pan(dx, dy);
                    } else {
                        m.view.zoom(dx);
                    }
                }
                drag.0 = Some((left, at, moves + u32::from(moved)));
            }
            _ => {
                drag.0 = None;
                if let Some(s) = sim.as_mut() {
                    let w = &mut s.active.world;
                    if let Some(view) = w.map.as_ref().map(|m| m.view) {
                        w.map_view = view;
                        let v = view.as_array();
                        w.map_log.push(format!(
                            "{} drag ends after {moves} movements: view ({:.2}, {:.2})-({:.2}, {:.2}), shown {:.1} x {:.1} layout px (magic-map.md rules 22-24)",
                            if left { "pan" } else { "zoom" },
                            v[0],
                            v[1],
                            v[2],
                            v[3],
                            view.width(),
                            view.height()
                        ));
                    }
                }
            }
        }
    }
    if gui.panels.away(Panel::Map) < 1.0 {
        if let Some(w) = sim.as_mut().map(|s| &mut s.active.world) {
            if let Some(m) = w.map.as_mut() {
                let steps = m.follow_step();
                if steps > 0 {
                    let v = m.view;
                    w.map_view = v;
                    let (ax, ay) = m.last_pixel.map_or((0.0, 0.0), |p| v.arrow_at(p));
                    w.map_log.push(format!(
                        "follow: {steps} step(s); view ({:.2}, {:.2})-({:.2}, {:.2}); the arrow's top-left at ({:.1}, {:.1}) in the area{} (rule 25; margin 20: stand-in)",
                        v.left,
                        v.top,
                        v.right,
                        v.bottom,
                        ax + kq8_core::magic_map::AREA_SIZE / 2.0,
                        ay + kq8_core::magic_map::AREA_SIZE / 2.0,
                        if m.follow { ", still outside" } else { "" }
                    ));
                }
            }
        }
    }
    *caption = CaptionPlace { bottom: Some(bottom), map_right: Some(kq8_core::caption::map_away_right(sw)) };
    // The panels' sounds (rule 9): plain one-shots in group 0.
    let sounds = std::mem::take(&mut gui.panels.sounds);
    if let Some(sim) = sim.as_mut() {
        for s in sounds {
            sim.active.world.sounds.push(kq8_core::sound::Start::plain_one_shot(&s, "a panel starts to slide (interface.md rule 9)".into()));
        }
    }
    let lines = std::mem::take(&mut gui.panels.log);
    for line in lines {
        gui.note(line);
    }
}

/// The active gameplay pointer drawn with its hotspot at the locked aim point.
#[derive(Component)]
pub struct FpsCrosshair;

#[derive(Default)]
pub struct PointerImage {
    key: Option<(String, u32)>,
    handle: Option<Handle<Image>>,
}

/// When true (automated `--frames`, `--turbo`, or `--audit-*` runs), keep
/// gameplay cursor-lock state intact for logs/picking without warping or
/// clipping the user's real OS mouse cursor.
#[derive(Resource, Default, Clone, Copy)]
pub struct NoOsCursorGrab(pub bool);

static OS_CURSOR_GRABBED: AtomicBool = AtomicBool::new(false);

/// Explicitly clears Windows `ClipCursor` if this process grabbed the cursor.
/// Needed because winit skips `ClipCursor(NULL)` when the window is unfocused
/// or destroyed during shutdown.
pub fn release_os_cursor_clip() {
    if !OS_CURSOR_GRABBED.swap(false, Ordering::AcqRel) {
        return;
    }
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        extern "system" {
            fn ClipCursor(lp_rect: *const std::ffi::c_void) -> i32;
        }
        unsafe {
            ClipCursor(std::ptr::null());
        }
    }
}

/// RAII guard installed around `app.run()` so normal exits and panics always
/// release any active OS cursor clip.
pub struct OsCursorClipGuard;

impl Drop for OsCursorClipGuard {
    fn drop(&mut self) {
        release_os_cursor_clip();
    }
}

fn should_grab_os_cursor(want_fps_lock: bool, allow_os_grab: bool) -> bool {
    want_fps_lock && allow_os_grab
}

fn os_cursor_lock_center(physical_size: UVec2) -> Option<(i32, i32)> {
    (physical_size.x > 0 && physical_size.y > 0)
        .then(|| ((physical_size.x / 2) as i32, (physical_size.y / 2) as i32))
}

/// Releases any native cursor grab/clip as soon as `AppExit` is posted, before
/// winit tears down the event loop.
pub fn release_cursor_on_exit(
    mut exit: MessageReader<AppExit>,
    mut window: Query<(Entity, &mut bevy::window::CursorOptions), With<bevy::window::PrimaryWindow>>,
    _main_thread: bevy::ecs::system::NonSendMarker,
) {
    if exit.is_empty() {
        return;
    }
    exit.clear();
    if let Ok((entity, mut cursor_options)) = window.single_mut() {
        cursor_options.grab_mode = bevy::window::CursorGrabMode::None;
        cursor_options.visible = true;
        bevy::winit::WINIT_WINDOWS.with_borrow(|windows| {
            if let Some(native) = windows.get_window(entity) {
                let _ = native.set_cursor_grab(winit::window::CursorGrabMode::None);
                native.set_cursor_visible(true);
            }
        });
    }
    release_os_cursor_clip();
}

pub fn pointer_draw(
    gui: Option<ResMut<Gui>>,
    menu: Option<Res<crate::menu_view::MenuView>>,
    debug_menu: Option<Res<crate::debug_menu::DebugMenu>>,
    mut window: Query<(Entity, &Window, &mut bevy::window::CursorOptions), With<bevy::window::PrimaryWindow>>,
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut shown: Local<PointerImage>,
    frame: Res<ScreenFrame>,
    ui_scale: Res<bevy::ui::UiScale>,
    _main_thread: bevy::ecs::system::NonSendMarker,
    (mut game_cam, choice, connor, mut crosshair, no_os_grab): (
        Option<ResMut<crate::game_camera::GameCam>>,
        Option<Res<crate::game_camera::CameraChoice>>,
        Option<Res<crate::connor_view::ConnorSim>>,
        Query<(&mut Visibility, &mut ImageNode, &mut Node), With<FpsCrosshair>>,
        Option<Res<NoOsCursorGrab>>,
    ),
) {
    use bevy::window::{CursorGrabMode, CursorIcon, CustomCursor, CustomCursorImage, SystemCursorIcon};

    let Ok((entity, window, mut cursor_options)) = window.single_mut() else { return };
    let allow_os_grab = !no_os_grab.is_some_and(|n| n.0);
    let menu_open = menu.is_some_and(|m| m.state.open);
    let debug_open = debug_menu.is_some_and(|d| d.open);
    if menu_open || debug_open || gui.is_none() {
        if let Ok((mut visibility, _, _)) = crosshair.single_mut() {
            visibility.set_if_neq(Visibility::Hidden);
        }
        if let Some(cam) = game_cam.as_deref_mut() {
            cam.fps_locked = false;
        }
        if cursor_options.grab_mode != CursorGrabMode::None {
            cursor_options.grab_mode = CursorGrabMode::None;
        }
        release_os_cursor_clip();
        if !cursor_options.visible {
            cursor_options.visible = true;
        }
        if debug_open && !menu_open && shown.key.is_some() {
            commands.entity(entity).insert(CursorIcon::System(SystemCursorIcon::Default));
        }
        *shown = PointerImage::default();
        return;
    }
    let Some(mut gui) = gui else { return };
    let modern = game_cam.as_deref().is_some_and(|c| c.modern_active());
    let can_lock = window.focused && (modern || game_cam.as_deref().is_some_and(|c| c.is_enhanced_1p_active()))
        && choice.as_deref().is_some_and(|c| c.game)
        && connor.as_deref().is_some_and(|c| !c.hands_off)
        && gui.allows_fps_lock();
    let want_fps_lock = can_lock && game_cam.as_deref().is_some_and(|c| !c.fps_free_cursor);
    let was_locked = game_cam.as_deref().is_some_and(|c| c.fps_locked);
    if let Some(cam) = game_cam.as_deref_mut() {
        if allow_os_grab && can_lock && cam.fps_locked && cam.fps_free_cursor && window.focused {
            // Release before moving the native pointer. Bevy applies its grab
            // change after its cursor-position change when both are queued.
            if let Some((cx, cy)) = os_cursor_lock_center(window.physical_size()) {
                let result = bevy::winit::WINIT_WINDOWS.with_borrow(|windows| {
                    windows.get_window(entity).map(|native| {
                        native.set_cursor_grab(winit::window::CursorGrabMode::None)?;
                        native.set_cursor_position(winit::dpi::PhysicalPosition::new(cx, cy))
                    })
                });
                release_os_cursor_clip();
                gui.note(format!("FPS cursor release at ({cx}, {cy}) physical pixels: {result:?}"));
            }
        }
        if cam.fps_locked != want_fps_lock {
            gui.note(format!("FPS cursor locked -> {want_fps_lock}"));
            // Ignore the pointer warp on every recapture, including
            // returning from the map, menus or another application.
            if want_fps_lock { cam.fps_just_locked = true; }
            cam.fps_locked = want_fps_lock;
        }
    }
    let want_os_grab = should_grab_os_cursor(want_fps_lock, allow_os_grab);
    if want_os_grab && (!was_locked || cursor_options.grab_mode != CursorGrabMode::Locked) {
        // Move the OS cursor inside the window center before locking. On
        // Windows, winit's CursorGrabMode::Locked clips to the cursor's
        // current screen position; if the cursor was outside the window
        // (e.g. on launch or Alt-Tab in Windowed mode), clicks would land on
        // whatever window was underneath it and steal focus.
        if let Some((cx, cy)) = os_cursor_lock_center(window.physical_size()) {
            let result = bevy::winit::WINIT_WINDOWS.with_borrow(|windows| {
                windows.get_window(entity).map(|native| {
                    let _ = native.set_cursor_position(winit::dpi::PhysicalPosition::new(cx, cy));
                    native
                        .set_cursor_grab(winit::window::CursorGrabMode::Locked)
                        .or_else(|_| native.set_cursor_grab(winit::window::CursorGrabMode::Confined))
                })
            });
            OS_CURSOR_GRABBED.store(true, Ordering::Release);
            gui.note(format!("FPS cursor lock at ({cx}, {cy}) physical pixels: {result:?}"));
        }
    }
    let want_grab = if want_os_grab { CursorGrabMode::Locked } else { CursorGrabMode::None };
    if cursor_options.grab_mode != want_grab {
        cursor_options.grab_mode = want_grab;
    }
    if !want_os_grab {
        release_os_cursor_clip();
    }
    let want_visible = !gui.hide_pointer && !want_fps_lock;
    if cursor_options.visible != want_visible {
        cursor_options.visible = want_visible;
        let line = format!(
            "pointer visibility -> {want_visible} (hands_off={}, hide_pointer={})",
            gui.hands_off, gui.hide_pointer
        );
        gui.note(line);
    }

    let step = ((frame.0[3] / gui.screen[1] as f32).round() as u32).max(1);
    if (want_visible || want_fps_lock)
        && (gui.is_added() || shown.key.as_ref().is_none_or(|(tag, scale)| *tag != gui.pointer || *scale != step))
    {
        let tag = gui.pointer.clone();
        shown.handle = load_pointer_image(&mut gui, &mut images, &tag, step);
        shown.key = Some((tag, step));
        if let Some(handle) = &shown.handle {
            commands.entity(entity).insert(CursorIcon::Custom(CustomCursor::Image(CustomCursorImage {
                handle: handle.clone(),
                hotspot: (0, 0),
                ..default()
            })));
        }
    }

    let marker = shown.handle.as_ref().filter(|_| want_fps_lock && (!modern || gui.hand.is_some()));
    let marker_image = marker.and_then(|handle| images.get(handle).map(|image| (handle, image)));
    if let Some((handle, image)) = marker_image {
        // Keep held items above the Modern aiming dot and prompts.
        let scale = window.scale_factor() * ui_scale.0;
        let margin = if modern {
            UiRect { left: Val::Px(14.0), top: Val::Px(-14.0 - image.height() as f32 / scale), ..default() }
        } else { UiRect::default() };
        let width = Val::Px(image.width() as f32 / scale);
        let height = Val::Px(image.height() as f32 / scale);
        if let Ok((mut visibility, mut image_node, mut node)) = crosshair.single_mut() {
            visibility.set_if_neq(Visibility::Visible);
            if image_node.image != *handle {
                image_node.image = handle.clone();
            }
            node.margin = margin;
            if node.width != width || node.height != height {
                node.width = width;
                node.height = height;
            }
        } else {
            commands.spawn((
                FpsCrosshair,
                ImageNode::new(handle.clone()),
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Percent(50.0),
                    top: Val::Percent(50.0),
                    margin,
                    width,
                    height,
                    ..default()
                },
                ZIndex(90),
                Pickable::IGNORE,
                Visibility::Visible,
            ));
        }
    } else if let Ok((mut visibility, _, _)) = crosshair.single_mut() {
        visibility.set_if_neq(Visibility::Hidden);
    }
}

/// Build the existing gameplay cursor at its usual scale for both displays.
fn load_pointer_image(gui: &mut Gui, images: &mut Assets<Image>, tag: &str, step: u32) -> Option<Handle<Image>> {
    let Some(file) = gui.file_of(tag) else {
        gui.note(format!("pointer {tag}: no file in the tag file; the system pointer stays"));
        return None;
    };
    gui.load_file(&file);
    let frames = gui.files.get(&file.to_ascii_lowercase())?.as_ref()?;
    let pic = frames.first().and_then(Pic::of)?;
    let (pw, ph) = (pic.width * step, pic.height * step);
    let mut rgba = vec![0u8; (pw * ph * 4) as usize];
    for y in 0..ph {
        for x in 0..pw {
            let index = pic.pixels[((y / step) * pic.width + x / step) as usize];
            if pic.see_through && index == 0 {
                continue;
            }
            let [r, g, b] = gui.palette[index as usize];
            let at = ((y * pw + x) * 4) as usize;
            rgba[at..at + 4].copy_from_slice(&[r, g, b, 255]);
        }
    }
    let mut image = Image::new(Extent3d { width: pw, height: ph, depth_or_array_layers: 1 }, TextureDimension::D2, rgba, TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::default());
    image.sampler = ImageSampler::nearest();
    let handle = images.add(image);
    gui.note(format!("pointer: {tag} ({file}, {}x{} drawn x{step}; click point at its top-left, stand-in Q110)", pic.width, pic.height));
    Some(handle)
}

/// 4c-9: where the engine actually put the bottom panels, in physical
/// pixels after its rounding (left, top, right, bottom) and the size of
/// the picture shown in each; each change in `gui.log`.
pub fn gui_layout_log(
    gui: Option<ResMut<Gui>>,
    nodes: Query<(&GuiPicture, &bevy::ui::ComputedNode, &bevy::ui::UiGlobalTransform, &ImageNode, &Visibility)>,
    images: Res<Assets<Image>>,
    mut last: Local<HashMap<&'static str, [i32; 6]>>,
    (change, mut seen): (Res<crate::world_build::WorldChange>, Local<u64>),
) {
    if crate::world_build::new_world(&change, &mut seen) {
        last.clear();
    }
    let Some(mut gui) = gui else { return };
    for (picture, computed, at, image, vis) in &nodes {
        let d = DRAWN[picture.0];
        if !matches!(d, Drawn::Panel(Panel::BottomLeft | Panel::Slots | Panel::Meters | Panel::BottomRight)) || *vis == Visibility::Hidden {
            continue;
        }
        let size = computed.size();
        let centre = at.affine().translation;
        let edges = [centre.x - size.x / 2.0, centre.y - size.y / 2.0, centre.x + size.x / 2.0, centre.y + size.y / 2.0];
        let texture = images.get(&image.image).map_or([0, 0], |i| [i.width(), i.height()]);
        let key = [edges[0].round() as i32, edges[1].round() as i32, edges[2].round() as i32, edges[3].round() as i32, texture[0] as i32, texture[1] as i32];
        if last.get(d.layout_id()) == Some(&key) {
            continue;
        }
        last.insert(d.layout_id(), key);
        let line = format!(
            "engine: {} at left {:.2} top {:.2} right {:.2} bottom {:.2} (physical px, {:.2}x{:.2}, unrounded {:.2}x{:.2}); picture {}x{}",
            d.layout_id(),
            edges[0],
            edges[1],
            edges[2],
            edges[3],
            size.x,
            size.y,
            computed.unrounded_size.x,
            computed.unrounded_size.y,
            texture[0],
            texture[1]
        );
        gui.note(line);
    }
}

/// `500.MSG` noun 0 verb 0 case `n` (the popup's texts), if read.
fn message_500(sim: &DoorSim, n: u32) -> Option<String> {
    sim.active.world.talk.book.files.get(&500).and_then(|(_, f)| f.lines.iter().find(|l| l.tuple.noun == 0 && l.tuple.verb == 0 && l.tuple.case as u32 == n)).map(|l| l.raw.clone())
}

fn queue_help_sound(sim: &mut DoorSim) {
    if std::mem::take(&mut sim.active.world.help.just_opened) {
        let (file, why) = match sim.active.world.help.open {
            Some(kq8_core::help::HelpPopup::Book { .. }) => {
                ("intrface.aud", "F1 help book opened (interface.md rule 56, Q199 b)")
            }
            _ => (POPUP_CLICK_SOUND, "help popup opened (interface.md rule 55, Q199 b)"),
        };
        sim.active.world.sounds.push(kq8_core::sound::Start::menu_one_shot(file, why.into()));
    }
}

fn queue_popup_click(sim: &mut DoorSim, why: &str) {
    sim.active.world.sounds.push(kq8_core::sound::Start::menu_one_shot(
        POPUP_CLICK_SOUND,
        format!("popup click: {why}"),
    ));
}

fn input_help(gui: &Gui, number: u32) -> Option<String> {
    let (controller, orbit, modern) = gui.input_help;
    let case = u8::try_from(number).ok()?;
    if controller { kq8_core::pad_help::text(case, orbit) }
    else if modern { kq8_core::modern_help::text(case) }
    else { None }
}

fn sync_help_popup(gui: &mut Gui, sim: &DoorSim, hp: kq8_core::help::HelpPopup, shared: &Shared) {
    use kq8_core::help::{HELP_BOOK_ENTRIES, HelpPopup, expand_key_placeholders, wrap_help_text};
    match hp {
        HelpPopup::Normal { text_number, show_checkbox } => {
            if let Some(p) = gui.popup.as_mut() {
                if let PopupKind::HelpNormal { text_number: tn, show_checkbox: sc, checked, .. } = &mut p.kind {
                    if *tn == text_number && *sc == show_checkbox {
                        *checked = sim.active.world.help.not_starting_help != 0;
                        return;
                    }
                }
            }
            let raw = input_help(gui, text_number).or_else(|| message_500(sim, text_number)).unwrap_or_else(|| format!("(missing 500.MSG #{text_number})"));
            let key_names = gui.resolve_movekey_names(sim);
            let lines = wrap_help_text(&expand_key_placeholders(&raw, &key_names));
            let ok = message_500(sim, 148).unwrap_or_else(|| "OK".into());
            let checkbox_label = message_500(sim, 147).unwrap_or_else(|| "Turn off Help Getting Started".into());
            let checked = sim.active.world.help.not_starting_help != 0;
            let msg = format!(
                "help: popup #{text_number} shown (checkbox={show_checkbox}, checked={checked}, ok={ok:?}): {lines:?}; the game pauses (interface.md rule 55)"
            );
            gui.popup = Some(PopupShown {
                lines,
                kind: PopupKind::HelpNormal { text_number, ok, show_checkbox, checkbox_label, checked, pressed_ok: false },
            });
            gui.panels.set(kq8_core::panels::Group::Popup, true, "help popup");
            gui.note(&msg);
            let places = gui.popup_text_places();
            gui.note(format!("popup: help text placed (layout px): {places:?}"));
            shared.log.lock().unwrap().summary(msg);
        }
        HelpPopup::Book { index } => {
            let highlight = match &gui.popup {
                Some(PopupShown { kind: PopupKind::HelpBook { index: cur, highlight, .. }, .. }) => {
                    if *cur == index {
                        return;
                    }
                    *highlight
                }
                _ => 0,
            };
            let text_number = HELP_BOOK_ENTRIES[index];
            let raw = input_help(gui, text_number).or_else(|| message_500(sim, text_number)).unwrap_or_else(|| format!("(missing 500.MSG #{text_number})"));
            let key_names = gui.resolve_movekey_names(sim);
            let lines = wrap_help_text(&expand_key_placeholders(&raw, &key_names));
            let close = message_500(sim, 155).unwrap_or_else(|| "Close".into());
            let btn_name = match highlight {
                0 => close.as_str(),
                1 => "<<",
                _ => ">>",
            };
            let msg = format!(
                "help: F1 book page {}/{} (#{text_number}, close={close:?}, highlight={highlight} {btn_name:?}): {lines:?}; the game pauses (interface.md rule 56)",
                index + 1,
                HELP_BOOK_ENTRIES.len()
            );
            gui.popup = Some(PopupShown {
                lines,
                kind: PopupKind::HelpBook { index, text_number, close, highlight, pressed: None },
            });
            gui.panels.set(kq8_core::panels::Group::Popup, true, "F1 help book");
            gui.note(&msg);
            let places = gui.popup_text_places();
            gui.note(format!("popup: F1 book text placed (layout px): {places:?}"));
            shared.log.lock().unwrap().summary(msg);
        }
    }
}

fn close_help_popup(gui: &mut Gui, sim: &mut DoorSim, shared: &Shared, how: &str) {
    sim.active.world.help.close();
    gui.popup = None;
    gui.panels.set(kq8_core::panels::Group::Popup, false, "help closed");
    let line = format!("help: closed ({how}); the game unpauses (interface.md rule 55)");
    gui.note(&line);
    shared.log.lock().unwrap().summary(line);
}

/// Every frame, also while the game is paused (M6 6e-6 / Batch 1 B1-7 / B1-F1):
/// the Portal yes/no popup, scripted/built-in `doPopup` tips, and the F1 Help Book.
#[allow(clippy::too_many_arguments)]
pub fn popup_step(
    pad: Option<Res<crate::gamepad_input::Pad>>,
    camera: Option<Res<crate::game_camera::GameCam>>,
    gui: Option<ResMut<Gui>>,
    sim: Option<ResMut<DoorSim>>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    window: Query<&Window, With<bevy::window::PrimaryWindow>>,
    frame: Res<ScreenFrame>,
    mut key_at: ResMut<KeyAt>,
    mut menu: Option<ResMut<crate::menu_view::MenuView>>,
    mut sound: Option<ResMut<crate::sound_view::SoundSim>>,
    change: Res<crate::world_build::WorldChange>,
    turbo: Option<Res<crate::audit_view::TurboMode>>,
    shared: Res<Shared>,
) {
    let (Some(mut gui), Some(mut sim)) = (gui, sim) else { return };
    let gui = &mut *gui;
    gui.input_help = (pad.as_deref().is_some_and(|p| p.active),
        camera.as_deref().is_some_and(|c| c.camera_style() != kq8_core::kq8r_settings::CameraStyle::Original),
        camera.as_deref().is_some_and(|c| c.modern_active()));
    if sim.active.world.portal_asking() {
        if !matches!(gui.popup.as_ref().map(|p| &p.kind), Some(PopupKind::Portal { .. })) {
            gui.popup = None;
        }
        if gui.popup.is_none() {
            let text = message_500(&sim, 114).unwrap_or_else(|| "You are about to load a new region. Are you sure you want to do that?".into());
            let yes = message_500(&sim, 29).unwrap_or_else(|| "Yes".into());
            let no = message_500(&sim, 14).unwrap_or_else(|| "No".into());
            let line = format!("popup: the Portal state's question opens: {:?}, buttons {:?} (left) and {:?} (right), {:?} highlighted (Q151); the game pauses, the sounds go on (world-change.md rule 26)", kq8_core::portal::popup_lines(&text), yes, no, yes);
            gui.popup = Some(PopupShown {
                lines: kq8_core::portal::popup_lines(&text),
                kind: PopupKind::Portal { yes, no, highlight: 0, pressed: None },
            });
            gui.panels.set(kq8_core::panels::Group::Popup, true, "the Portal state's question");
            gui.note(&line);
            let places = gui.popup_text_places();
            gui.note(format!("popup: text placed (layout px from the panel's top left; line boxes by Q151 d): {places:?}"));
            shared.log.lock().unwrap().summary(line);
        }
        let updates = sim.active.world.updates;
        // What was pressed: (what, how).
        let mut pressed: Vec<(&str, String)> = Vec::new();
        // `--key popup:...` (the updates don't move while paused).
        let (due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut key_at.0).into_iter().partition(|(name, n)| name.starts_with("popup:") && updates >= *n);
        key_at.0 = later;
        let mut test_words: Vec<String> = Vec::new();
        for (name, _) in due {
            test_words.push(name.trim_start_matches("popup:").to_ascii_lowercase());
        }
        for w in &test_words {
            pressed.push((w.as_str(), format!("test --key popup:{w}")));
        }
        for (key, what) in [(KeyCode::ArrowLeft, "left"), (KeyCode::ArrowRight, "right"), (KeyCode::Escape, "escape")] {
            if keys.just_pressed(key) {
                pressed.push((what, format!("{what} key")));
            }
        }
        let cursor = window.single().ok().and_then(|w| w.cursor_position());
        let over = cursor.and_then(|at| gui.popup_hit_at(frame.0, at));
        let in_popup = cursor.is_some_and(|at| gui.popup_contains(frame.0, at));
        if let Some(PopupShown { kind: PopupKind::Portal { highlight, pressed: p_pressed, .. }, .. }) = gui.popup.as_mut() {
            let enter = [KeyCode::Enter, KeyCode::NumpadEnter];
            if keys.any_just_pressed(enter) {
                *p_pressed = Some(*highlight);
                queue_popup_click(&mut sim, "Enter on Portal popup");
            }
            if buttons.just_pressed(MouseButton::Left) {
                if in_popup {
                    queue_popup_click(&mut sim, "mouse click on Portal popup");
                }
                if let Some(PopupHit::Button(k)) = over {
                    *p_pressed = Some(k);
                }
            }
            if keys.any_just_released(enter) {
                if *p_pressed == Some(*highlight) {
                    pressed.push(if *highlight == 0 { ("yes", "Enter let go on Yes".into()) } else { ("no", "Enter let go on No".into()) });
                }
                *p_pressed = None;
            }
            if buttons.just_released(MouseButton::Left) {
                if let Some(k) = p_pressed.filter(|k| over == Some(PopupHit::Button(*k))) {
                    pressed.push(if k == 0 { ("yes", "click on Yes (let go)".into()) } else { ("no", "click on No (let go)".into()) });
                }
                *p_pressed = None;
            }
        }
        let mut open_menu_after_no = false;
        for (what, how) in pressed {
            let Some(PopupShown { kind: PopupKind::Portal { yes, no, highlight, .. }, .. }) = gui.popup.as_mut() else { break };
            let answer = match what {
                "left" | "right" => {
                    let next = if what == "left" { 0 } else { 1 };
                    if next != *highlight {
                        *highlight = next;
                        queue_popup_click(&mut sim, "arrow key on Portal popup");
                    }
                    let line = format!("popup: {how}: {} highlighted", if *highlight == 0 { yes } else { no });
                    gui.note(&line);
                    None
                }
                "enter" => {
                    queue_popup_click(&mut sim, "test --key popup:enter");
                    Some(*highlight == 0)
                }
                "yes" => Some(true),
                "no" => Some(false),
                "escape" if sim.active.world.connor_hands_off => {
                    gui.note("popup: Escape: nothing (handsOff; Q151 b)");
                    None
                }
                "escape" => {
                    gui.note("popup: Escape: No, and opens the main menu (world-change.md rule 26)");
                    open_menu_after_no = true;
                    Some(false)
                }
                _ => None,
            };
            if let Some(yes) = answer {
                let lines = sim.active.portal_answer(yes, &how);
                let mut log = shared.log.lock().unwrap();
                for l in lines {
                    log.summary(format!("popup: {l}"));
                }
                drop(log);
                gui.popup = None;
                gui.panels.set(kq8_core::panels::Group::Popup, false, "answered");
                if open_menu_after_no {
                    if let Some(m) = menu.as_mut() {
                        m.request_open_from_gameplay(
                            &change.current,
                            "Escape on Portal Yes/No popup (world-change.md rule 26)",
                            sound.as_deref_mut(),
                            &shared,
                        );
                    }
                }
                break;
            }
        }
        return;
    }

    if matches!(gui.popup.as_ref().map(|p| &p.kind), Some(PopupKind::Portal { .. })) {
        gui.popup = None;
        gui.panels.set(kq8_core::panels::Group::Popup, false, "portal closed");
    }

    queue_help_sound(&mut sim);
    let updates = sim.active.world.updates;
    let mut test_key: Option<String> = None;
    let mut rest = Vec::with_capacity(key_at.0.len());
    for (name, n) in std::mem::take(&mut key_at.0) {
        let is_help = name.eq_ignore_ascii_case("f1") || name.to_ascii_lowercase().starts_with("help:");
        if test_key.is_none() && is_help && updates >= n {
            test_key = Some(name);
        } else {
            rest.push((name, n));
        }
    }
    key_at.0 = rest;

    let Some(was_open) = sim.active.world.help.open else {
        if gui.popup.take().is_some() {
            gui.panels.set(kq8_core::panels::Group::Popup, false, "help closed");
        }
        let open_f1 = if keys.just_pressed(KeyCode::F1) {
            Some("F1 key")
        } else if test_key.as_deref().is_some_and(|k| k.eq_ignore_ascii_case("f1")) {
            Some("test --key f1")
        } else {
            None
        };
        if let Some(how) = open_f1 {
            sim.active.world.help.open_book();
            queue_help_sound(&mut sim);
            gui.note(format!("help: F1 help book opened via {how} (interface.md rule 56)"));
            if let Some(hp) = sim.active.world.help.open {
                sync_help_popup(gui, &sim, hp, &shared);
            }
        }
        return;
    };

    if turbo.is_some_and(|t| t.0) {
        close_help_popup(gui, &mut sim, &shared, "turbo auto-dismiss");
        return;
    }
    sync_help_popup(gui, &sim, was_open, &shared);
    let cursor = window.single().ok().and_then(|w| w.cursor_position());
    let over = cursor.and_then(|at| gui.popup_hit_at(frame.0, at));
    let in_popup = cursor.is_some_and(|at| gui.popup_contains(frame.0, at));
    let enter = [KeyCode::Enter, KeyCode::NumpadEnter];
    let test_lower = test_key.as_deref().map(str::to_ascii_lowercase);
    let f1_close = keys.just_pressed(KeyCode::F1) || test_lower.as_deref() == Some("f1");
    let esc_close = keys.just_pressed(KeyCode::Escape);
    if esc_close {
        // Prevent `terrain_view::fly_input` from exiting on the same frame Escape closes help.
        keys.clear_just_pressed(KeyCode::Escape);
    }

    let mut note_line = None;
    let mut close_how = None;
    let mut page_delta = None;
    match gui.popup.as_mut().map(|p| &mut p.kind) {
        Some(PopupKind::HelpNormal { show_checkbox, checked, pressed_ok, .. }) => {
            if keys.any_just_pressed(enter) {
                *pressed_ok = true;
                queue_popup_click(&mut sim, "Enter on help popup");
            }
            if buttons.just_pressed(MouseButton::Left) {
                if in_popup {
                    queue_popup_click(&mut sim, "mouse click on help popup");
                }
                if over == Some(PopupHit::Button(0)) {
                    *pressed_ok = true;
                }
            }
            let check_how = if *show_checkbox && buttons.just_pressed(MouseButton::Left) && over == Some(PopupHit::Checkbox) {
                Some("click checkbox")
            } else if *show_checkbox && test_lower.as_deref() == Some("help:check") {
                queue_popup_click(&mut sim, "test --key help:check");
                Some("test --key help:check")
            } else {
                None
            };
            if let Some(how) = check_how {
                let mode = sim.active.world.help.toggle_starting_help();
                *checked = mode != 0;
                note_line = Some(format!("help: {how} -> notStartingHelp={mode} (interface.md rule 55)"));
            }
            if test_lower.as_deref() == Some("help:click") {
                queue_popup_click(&mut sim, "test --key help:click");
            }
            let ok_released = (keys.any_just_released(enter) && *pressed_ok)
                || (buttons.just_released(MouseButton::Left) && *pressed_ok && over == Some(PopupHit::Button(0)));
            if keys.any_just_released(enter) || buttons.just_released(MouseButton::Left) {
                *pressed_ok = false;
            }
            close_how = if ok_released {
                Some("OK / Enter")
            } else if f1_close {
                Some("F1")
            } else if esc_close {
                Some("Escape")
            } else if matches!(test_lower.as_deref(), Some("help:enter" | "help:ok" | "help:close")) {
                queue_popup_click(&mut sim, "test --key help:enter");
                Some("test --key help:enter")
            } else {
                None
            };
        }
        Some(PopupKind::HelpBook { close, highlight, pressed, .. }) => {
            if keys.any_just_pressed(enter) {
                *pressed = Some(*highlight);
                queue_popup_click(&mut sim, "Enter on F1 help book");
            }
            if buttons.just_pressed(MouseButton::Left) {
                if in_popup {
                    queue_popup_click(&mut sim, "mouse click on F1 help book");
                }
                if let Some(PopupHit::Button(k)) = over {
                    if k < 3 {
                        *pressed = Some(k);
                    }
                }
            }
            let mut activated = None;
            if keys.any_just_released(enter) {
                if *pressed == Some(*highlight) {
                    activated = Some(*highlight);
                }
                *pressed = None;
            }
            if buttons.just_released(MouseButton::Left) {
                if let Some(k) = pressed.filter(|k| over == Some(PopupHit::Button(*k))) {
                    activated = Some(k);
                }
                *pressed = None;
            }
            let move_dir = if keys.just_pressed(KeyCode::ArrowLeft) || test_lower.as_deref() == Some("help:left") {
                Some((-1isize, if keys.just_pressed(KeyCode::ArrowLeft) { "left key" } else { "test --key help:left" }))
            } else if keys.just_pressed(KeyCode::ArrowRight) || test_lower.as_deref() == Some("help:right") {
                Some((1isize, if keys.just_pressed(KeyCode::ArrowRight) { "right key" } else { "test --key help:right" }))
            } else {
                None
            };
            if let Some((dir, how)) = move_dir {
                let next = if dir < 0 { highlight.saturating_sub(1) } else { (*highlight + 1).min(2) };
                if next != *highlight {
                    *highlight = next;
                    queue_popup_click(&mut sim, how);
                    let label = match next {
                        0 => close.as_str(),
                        1 => "<<",
                        _ => ">>",
                    };
                    note_line = Some(format!("help: F1 book highlight ({how}) -> {next} {label:?} (B1-F1)"));
                }
            }
            match test_lower.as_deref() {
                Some("help:click") => queue_popup_click(&mut sim, "test --key help:click"),
                Some("help:enter") => {
                    queue_popup_click(&mut sim, "test --key help:enter");
                    activated = Some(*highlight);
                }
                Some("help:prev") => {
                    queue_popup_click(&mut sim, "test --key help:prev");
                    activated = Some(1);
                }
                Some("help:next") => {
                    queue_popup_click(&mut sim, "test --key help:next");
                    activated = Some(2);
                }
                Some("help:close" | "help:ok") => {
                    queue_popup_click(&mut sim, "test --key help:close");
                    activated = Some(0);
                }
                _ => {}
            }
            match activated {
                Some(1) => page_delta = Some(-1),
                Some(2) => page_delta = Some(1),
                Some(0) => close_how = Some("Close / Enter"),
                _ if f1_close => close_how = Some("F1"),
                _ if esc_close => close_how = Some("Escape"),
                _ => {}
            }
        }
        _ => {}
    }
    if let Some(note) = note_line {
        gui.note(&note);
        shared.log.lock().unwrap().summary(note);
    }
    if let Some(d) = page_delta {
        sim.active.world.help.page_book(d);
        if let Some(hp) = sim.active.world.help.open {
            sync_help_popup(gui, &sim, hp, &shared);
        }
    } else if let Some(how) = close_how {
        close_help_popup(gui, &mut sim, &shared, how);
    }
}

/// Whether `handsOff` should hide screen chrome (panels, spinning mask,
/// mouse pointer). Azriel's Hammer throw uses the "pointer kept" form
/// (`azriel-hammer.md` rule 3, Q148 e), which still blocks keys/clicks
/// (`gui.hands_off`) but leaves panels and pointer visible.
fn screen_hands_off(hands_off: bool, throwing_hammer: bool) -> bool {
    hands_off && !throwing_hammer
}

/// Shifts corner-anchored panels (and the sliding magic map) to the window's
/// left/right edges when widescreen HUD (`corners`) is enabled.
fn apply_corners_left(
    panel: Option<Panel>,
    left: f32,
    w: f32,
    corners: bool,
    frame_left: f32,
    window_w: f32,
    k: f32,
) -> f32 {
    if !corners {
        return left;
    }
    let window_left = -frame_left / k;
    let window_right = (window_w - frame_left) / k;
    match panel {
        Some(Panel::BottomLeft) => window_left,
        Some(Panel::Map) => left + window_left,
        Some(Panel::BottomRight) | None => window_right - w,
        _ => left,
    }
}

fn quest_click<'a>(visible: Option<&'a str>, held: Option<&'a str>, left: bool) -> Option<&'a str> {
    visible.or(if left { held } else { None })
}

#[cfg(test)]
mod tests {
    use super::{apply_corners_left, interface_pointer, screen_hands_off, GuiCover};
    use bevy::prelude::{Vec2, Window};
    use kq8_core::panels::{self, Panel};

    #[test]
    fn empty_quest_slot_only_returns_the_held_item_on_left_click() {
        use super::quest_click;
        assert_eq!(quest_click(None, Some("Paddle"), false), None);
        assert_eq!(quest_click(None, Some("Paddle"), true), Some("Paddle"));
        assert_eq!(quest_click(Some("Key"), Some("Paddle"), false), Some("Key"));
        assert_eq!(quest_click(None, None, true), None);
    }

    #[test]
    fn locked_cursor_cannot_click_inventory_at_its_old_position() {
        let mut window = Window { resolution: (800, 600).into(), ..Default::default() };
        let cover = GuiCover(vec![("inventory", [0.0, 0.9, 1.0, 1.0])]);
        let old_inventory_position = Vec2::new(200.0, 570.0);
        window.set_cursor_position(Some(old_inventory_position));

        assert_eq!(interface_pointer(&window, false), Some(old_inventory_position));
        assert_eq!(cover.panel_at(&window, false), Some("inventory"));
        assert_eq!(interface_pointer(&window, true), None);
        assert_eq!(cover.panel_at(&window, true), None);
        assert_eq!(window.cursor_position(), Some(old_inventory_position));

        window.set_cursor_position(Some(Vec2::new(400.0, 300.0)));
        assert_eq!(cover.panel_at(&window, false), None);
    }

    #[test]
    fn screen_hands_off_keeps_pointer_only_during_hammer_throw() {
        assert!(!screen_hands_off(false, false));
        assert!(screen_hands_off(true, false));
        assert!(!screen_hands_off(true, true));
        assert!(!screen_hands_off(false, true));
    }

    #[test]
    fn apply_corners_left_sticks_map_to_window_left_edge_on_widescreen() {
        let [sw, sh] = [800.0, 600.0];
        let map_rect = [0.0, 40.0, 260.0, 420.0];
        let map_w = map_rect[2] - map_rect[0];

        // 16:9 window (1920x1080): centred 4:3 frame is 1440x1080 at fl = 240, k = 1.8.
        let [fl, _, fw, _] = panels::screen_frame([1920.0, 1080.0]);
        let k = fw / sw;
        let open_left = panels::place(Panel::Map, map_rect, [sw, sh], 0.0).0;
        let mid_left = panels::place(Panel::Map, map_rect, [sw, sh], 0.5).0;
        let hidden_left = panels::place(Panel::Map, map_rect, [sw, sh], 1.0).0;

        // With widescreen HUD off, map stays on the centred 4:3 frame.
        assert!((apply_corners_left(Some(Panel::Map), open_left, map_w, false, fl, 1920.0, k) - open_left).abs() < 0.001);

        // With widescreen HUD on, map is flush at window pixel x = 0 when open,
        // and slides smoothly off the window's left edge.
        let shifted_open = apply_corners_left(Some(Panel::Map), open_left, map_w, true, fl, 1920.0, k);
        assert!((fl + shifted_open * k).abs() < 0.001);
        let shifted_mid = apply_corners_left(Some(Panel::Map), mid_left, map_w, true, fl, 1920.0, k);
        assert!((fl + shifted_mid * k - mid_left * k).abs() < 0.001);
        let shifted_hidden = apply_corners_left(Some(Panel::Map), hidden_left, map_w, true, fl, 1920.0, k);
        assert!(fl + (shifted_hidden + map_w) * k < 0.0);

        // On 4:3 window (fl = 0), corners=true is a no-op for the map.
        let [fl43, _, fw43, _] = panels::screen_frame([960.0, 720.0]);
        let k43 = fw43 / sw;
        assert!((apply_corners_left(Some(Panel::Map), open_left, map_w, true, fl43, 960.0, k43) - open_left).abs() < 0.001);
    }

    #[test]
    fn os_cursor_lock_helpers_respect_automated_flag_and_window_size() {
        use super::{
            os_cursor_lock_center, release_os_cursor_clip, should_grab_os_cursor,
            OsCursorClipGuard, OS_CURSOR_GRABBED,
        };
        use bevy::prelude::UVec2;
        use std::sync::atomic::Ordering;

        assert!(should_grab_os_cursor(true, true));
        assert!(!should_grab_os_cursor(true, false));
        assert!(!should_grab_os_cursor(false, true));
        assert!(!should_grab_os_cursor(false, false));

        assert_eq!(os_cursor_lock_center(UVec2::ZERO), None);
        assert_eq!(os_cursor_lock_center(UVec2::new(0, 720)), None);
        assert_eq!(os_cursor_lock_center(UVec2::new(960, 0)), None);
        assert_eq!(os_cursor_lock_center(UVec2::new(960, 720)), Some((480, 360)));

        OS_CURSOR_GRABBED.store(true, Ordering::Release);
        {
            let _guard = OsCursorClipGuard;
        }
        assert!(!OS_CURSOR_GRABBED.load(Ordering::Acquire));
        // Calling again when not grabbed is a safe no-op.
        release_os_cursor_clip();
        assert!(!OS_CURSOR_GRABBED.load(Ordering::Acquire));
    }

    #[test]
    fn gui_set_wide_mode_switches_screen_scale_and_clears_redraw_cache() {
        let root = std::env::temp_dir().join(format!("kq8_gui_wide_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("data")).unwrap();
        std::fs::write(root.join("Mask.exe"), b"").unwrap();
        let game = kq8_data::GameDir::open(&root).unwrap();
        let gui_root = kq8_data::gui::Control {
            tag: "UIDL".into(),
            version: 0,
            id: 0,
            flags: 0,
            rect: [0, 0, 640, 480],
            kind: kq8_data::gui::Kind::Dialog { caption: None, picture: None },
            dialogs: Vec::new(),
            controls: Vec::new(),
        };
        let mut gui = super::Gui {
            game,
            world: "Test".into(),
            gui_vol: None,
            tags: kq8_data::gui::Tags::parse("").0,
            root: gui_root,
            screen: [640, 480],
            scale: 1.0,
            palette: [[0; 3]; 256],
            files: std::collections::HashMap::new(),
            fonts: std::collections::HashMap::new(),
            panels: kq8_core::panels::Panels::new(&[]),
            popup: None,
            input_help: (false, false, false),
            meters: kq8_core::meters::Meters::default(),
            slot_types: [None, None, None],
            slot_files: [None, None, None],
            slot_items: [None, None, None],
            inv: super::InvView::default(),
            first_inv: true,
            quest_first: 0,
            restore_bars: None,
            pad_slots: Vec::new(),
            pad_marks: [None; 9],
            blinks: std::collections::HashMap::new(),
            description: None,
            hand: None,
            pointer: super::PLAY_POINTER.into(),
            flashes: [None; 3],
            level_flame: None,
            space_key: None,
            map_key: None,
            movekey_names: Vec::new(),
            map: None,
            corners: false,
            stats_events: None,
            hands_off: false,
            hide_pointer: false,
            status: Default::default(),
            last: std::collections::HashMap::from([("IDCTL_METERS", Vec::new())]),
            log: None,
        };

        assert!(!gui.set_wide_mode(false));
        assert!(gui.last.contains_key("IDCTL_METERS"));

        assert!(gui.set_wide_mode(true));
        assert_eq!(gui.screen, [800, 600]);
        assert!((gui.scale - 1.25).abs() < 1e-5);
        assert!(gui.last.is_empty());

        gui.last.insert("IDCTL_METERS", Vec::new());
        assert!(!gui.set_wide_mode(true));
        assert!(!gui.last.is_empty());

        assert!(gui.set_wide_mode(false));
        assert_eq!(gui.screen, [640, 480]);
        assert!((gui.scale - 1.0).abs() < 1e-5);
        assert!(gui.last.is_empty());

        let _ = std::fs::remove_dir_all(&root);
    }
}
