//! Enhanced Controls, adapted from ksavila/KQ8-REA controls_menu.rs.
use super::*;
use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollUnit};
use kq8_core::kq8r_menu::cursor_rects_for_row;
use kq8_core::kq8r_settings::{
    first_person_sensitivity_from_slider, first_person_sensitivity_to_slider,
};
use kq8_core::submenus::{bindable_key_info, slider_from_x};

const VISIBLE: usize = 13;
// Modern replaces the old Toggle Cursor row (10) with Interact.
const KEYS: [usize; 15] = [0, 1, 2, 3, 4, 5, 13, 14, 6, 11, 9, 15, 7, 8, 12];
const EXTRA: [&str; 3] = ["Interact", "Draw or Sheathe", "Put Item Back"];
const PAD: [(&str, &str); 18] = [
    ("Move", "Left Stick"),
    ("Look", "Right Stick"),
    ("Attack", "RT"),
    ("Power Attack", "LT + RT"),
    ("Jump", "A"),
    ("Interact", "X"),
    ("Draw or Sheathe", "Y"),
    ("Switch Weapon", "D-pad Up"),
    ("Choose Healing Item", "LB / RB"),
    ("Use Healing Item", "D-pad Down"),
    ("Inventory / Cancel", "B"),
    ("Run Toggle", "L3"),
    ("Center Camera", "R3"),
    ("First Person", "Double R3"),
    ("Map", "View"),
    ("Bottom Bar", "D-pad Right"),
    ("Menu", "Start"),
    ("Use / Describe Item", "A / X"),
];
const TRACK: [i32; 4] = [330, 67, 530, 77];
fn line(n: usize) -> [i32; 4] {
    let top = 60 + n as i32 * 24;
    [40, top, 600, top + 24]
}

#[derive(Default)]
pub(super) struct Controls {
    pad: bool,
    focus: usize, // sensitivity, tabs, bindings, back
    first: usize,
    dragging: bool,
    bar_grab: Option<f32>,
    wheel: f32,
}

impl Controls {
    fn count(&self) -> usize {
        if self.pad {
            PAD.len()
        } else {
            KEYS.len()
        }
    }
    fn back(&self) -> usize {
        self.count() + 2
    }
    fn reveal(&mut self) {
        self.first = self
            .first
            .clamp(
                self.focus.saturating_sub(VISIBLE + 1),
                self.focus.saturating_sub(2),
            )
            .min(self.count() - VISIBLE);
    }
    fn thumb(&self) -> [i32; 4] {
        let h = VISIBLE as i32 * 24;
        let length = h * VISIBLE as i32 / self.count() as i32;
        let y = line(2)[1] + (h - length) * self.first as i32 / (self.count() - VISIBLE) as i32;
        [594, y, 600, y + length]
    }
    fn scroll_to(&mut self, n: i32) {
        self.first = n.clamp(0, (self.count() - VISIBLE) as i32) as usize;
        if self.focus >= 2 && self.focus < self.back() {
            self.focus = self.focus.clamp(self.first + 2, self.first + VISIBLE + 1);
        }
    }
}

impl MenuView {
    pub(super) fn render_controls(&self) -> gui_draw::Canvas {
        let page = &self.controls;
        let mut pieces = vec![];
        self.push_submenu_bg(&mut pieces, SUBMENU_BG_PICTURE);
        if let Some(font) = self.fonts.get(&TITLE_FONT.to_ascii_lowercase()) {
            pieces.push(Piece::Text {
                rect: MOVE_TITLE_RECT,
                font,
                justification: 0xC,
                text: "Controls".into(),
            });
        }
        let sensitivity = self.kq8r_settings.first_person_sensitivity;
        self.push_slider(
            &mut pieces,
            TRACK,
            first_person_sensitivity_to_slider(sensitivity),
        );
        crate::menu_enhanced::slider_percent(self, &mut pieces, line(0), sensitivity, true);
        if let Some(font) = self.fonts.get(&OPT_FONT.to_ascii_lowercase()) {
            pieces.push(Piece::Text {
                rect: [40, 60, 310, 84],
                font,
                justification: 0xA,
                text: "Camera Sensitivity".into(),
            });
            for (pad, rect, label) in [
                (false, [40, 84, 318, 108], "Keyboard"),
                (true, [322, 84, 600, 108], "Gamepad"),
            ] {
                let text = label.to_string();
                pieces.push(if page.pad == pad {
                    Piece::Text {
                        rect,
                        font,
                        justification: 0xC,
                        text,
                    }
                } else {
                    Piece::TextDithered {
                        rect,
                        font,
                        justification: 0xC,
                        text,
                    }
                });
            }
            for n in 0..VISIBLE {
                let i = page.first + n;
                let [_, t, _, b] = line(n + 2);
                let (label, value) = if page.pad {
                    (PAD[i].0.into(), PAD[i].1.into())
                } else {
                    let row = KEYS[i];
                    let (name, key) = if row < MOVE_KEY_COUNT {
                        (
                            self.submenu_texts.move_rows[row].clone(),
                            self.movekeys_state.file.bindings[row].name_tag.clone(),
                        )
                    } else {
                        let vk = self.kq8r_settings.modern_keys[row - MOVE_KEY_COUNT];
                        (
                            EXTRA[row - MOVE_KEY_COUNT].into(),
                            bindable_key_info(vk).map(|k| k.0).unwrap_or_default(),
                        )
                    };
                    let value = if self.movekeys_state.invalid_key_row == Some(row) {
                        self.submenu_texts.invalid_key.clone()
                    } else if self.movekeys_state.capturing == Some(row) {
                        self.submenu_texts.press_desired_key.clone()
                    } else {
                        self.submenu_texts.resolve_tag(&key).to_owned()
                    };
                    (name, value)
                };
                pieces.push(Piece::Text {
                    rect: [40, t, 315, b],
                    font,
                    justification: 0xA,
                    text: label,
                });
                pieces.push(Piece::Text {
                    rect: [328, t, 586, b],
                    font,
                    justification: 0x9,
                    text: value,
                });
            }
        }
        if let Some(font) = self.fonts.get(&ITEM_FONT.to_ascii_lowercase()) {
            pieces.push(Piece::Text {
                rect: move_label_rect(MOVE_KEY_COUNT),
                font,
                justification: 0xC,
                text: self.submenu_texts.back_to_options.clone(),
            });
        }
        let rect = match page.focus {
            0 | 1 => line(page.focus),
            f if f == page.back() => move_label_rect(MOVE_KEY_COUNT),
            f => line(f - page.first),
        };
        self.push_submenu_cursors(&mut pieces, cursor_rects_for_row(rect));
        pieces.reverse();
        let mut out = gui_draw::draw([0, 0], [640, 480], 1.0, &pieces, &self.palette);
        out.fill([594, 108, 600, 420], [66, 57, 39], 1.0);
        out.fill(page.thumb(), [220, 184, 96], 1.0);
        out
    }

    fn bind_control(&mut self, row: usize, vk: u32, sub: &mut Vec<SubmenuAction>) {
        let duplicate = self
            .kq8r_settings
            .modern_keys
            .iter()
            .enumerate()
            .any(|(i, &k)| k == vk && i + MOVE_KEY_COUNT != row)
            || self
                .movekeys_state
                .file
                .bindings
                .iter()
                .enumerate()
                .any(|(i, b)| i != row && b.vk == vk);
        if duplicate
            || vk_to_keycode(vk) == Some(KeyCode::KeyZ)
            || bindable_key_info(vk).is_none()
            || vk_to_keycode(vk).is_none()
        {
            self.movekeys_state.invalid_key_row = Some(row);
            sub.push(SubmenuAction::PlaySound("click.aud"));
        } else if row < MOVE_KEY_COUNT {
            sub.extend(self.movekeys_state.press_vk(vk));
        } else {
            self.kq8r_settings.modern_keys[row - MOVE_KEY_COUNT] = vk;
            self.movekeys_state.capturing = None;
            self.movekeys_state.invalid_key_row = None;
            sub.push(SubmenuAction::PlaySound("intrface.aud"));
            self.note(format!("Modern binding {row} -> {vk}"));
        }
    }

    pub(super) fn controls_command(
        &mut self,
        cmd: &str,
        sub: &mut Vec<SubmenuAction>,
        enh: &mut Vec<EnhancedAction>,
    ) {
        self.last_drawn_key = None;
        if let Some(row) = self.movekeys_state.capturing {
            if matches!(cmd, "escape" | "vk:27") {
                self.movekeys_state.capturing = None;
                self.movekeys_state.invalid_key_row = None;
            } else if let Some(vk) = cmd.strip_prefix("vk:").and_then(|n| n.parse().ok()) {
                self.bind_control(row, vk, sub);
            }
            return;
        }
        let page = &mut self.controls;
        let delta = if matches!(cmd, "up" | "left") { -1 } else { 1 };
        match cmd {
            "up" | "down" => {
                page.focus =
                    (page.focus as i32 + delta).rem_euclid(page.back() as i32 + 1) as usize;
                page.reveal();
                enh.push(EnhancedAction::PlaySound("click.aud"));
                let (focus, first) = (page.focus, page.first);
                self.note(format!("Controls focus {focus}, first {first}"));
            }
            "left" | "right" if page.focus == 0 => {
                self.set_controls_gain(
                    self.kq8r_settings.first_person_sensitivity + delta * 5,
                    enh,
                );
            }
            "tab" | "left" | "right" | "keyboard" | "gamepad" | "enter"
                if cmd != "enter" || page.focus == 1 =>
            {
                let prev = page.pad;
                page.pad = match cmd {
                    "left" | "keyboard" => false,
                    "right" | "gamepad" => true,
                    _ => !page.pad,
                };
                page.focus = 1;
                page.first = 0;
                let pad = page.pad;
                if pad != prev {
                    enh.push(EnhancedAction::PlaySound("intrface.aud"));
                }
                self.note(format!(
                    "Controls tab: {}",
                    if pad { "Gamepad" } else { "Keyboard" }
                ));
            }
            "escape" | "close" | "back" => sub.extend(self.movekeys_state.press_escape()),
            "enter" if page.focus == page.back() => sub.extend(self.movekeys_state.press_escape()),
            "enter" if !page.pad && page.focus >= 2 => {
                let row = KEYS[page.focus - 2];
                self.movekeys_state.selected = row;
                self.movekeys_state.capturing = Some(row);
                enh.push(EnhancedAction::PlaySound("intrface.aud"));
            }
            _ => {}
        }
    }

    fn set_controls_gain(&mut self, gain: i32, enh: &mut Vec<EnhancedAction>) {
        let value = gain.clamp(25, 200);
        if value != self.kq8r_settings.first_person_sensitivity {
            self.kq8r_settings.first_person_sensitivity = value;
            enh.push(EnhancedAction::SetFirstPersonSensitivity(value));
        }
    }

    pub(super) fn controls_input(
        &mut self,
        keys: &mut ButtonInput<KeyCode>,
        buttons: &ButtonInput<MouseButton>,
        cursor: Option<[f32; 2]>,
        scroll: &AccumulatedMouseScroll,
        sub: &mut Vec<SubmenuAction>,
        enh: &mut Vec<EnhancedAction>,
    ) {
        if self.movekeys_state.capturing.is_some() {
            if let Some(vk) = just_pressed_vk(keys) {
                keys.clear_just_pressed(KeyCode::Escape);
                self.controls_command(&format!("vk:{vk}"), sub, enh);
            }
            return;
        }
        for (key, cmd) in [
            (KeyCode::ArrowUp, "up"),
            (KeyCode::ArrowDown, "down"),
            (KeyCode::ArrowLeft, "left"),
            (KeyCode::ArrowRight, "right"),
            (KeyCode::Tab, "tab"),
            (KeyCode::Enter, "enter"),
            (KeyCode::NumpadEnter, "enter"),
            (KeyCode::Escape, "escape"),
        ] {
            if keys.just_pressed(key) {
                if key == KeyCode::Escape {
                    keys.clear_just_pressed(key);
                }
                self.controls_command(cmd, sub, enh);
                return;
            }
        }
        let page = &mut self.controls;
        if !buttons.pressed(MouseButton::Left) {
            page.dragging = false;
            page.bar_grab = None;
        }
        page.wheel -= scroll.delta.y
            / if scroll.unit == MouseScrollUnit::Pixel {
                32.0
            } else {
                1.0
            };
        if page.wheel.abs() >= 1.0 {
            page.scroll_to(page.first as i32 + page.wheel as i32);
            page.wheel = page.wheel.fract();
            self.last_drawn_key = None;
        }
        let Some([x, y]) = cursor else { return };
        if buttons.just_pressed(MouseButton::Left) && (40.0..600.0).contains(&x) {
            self.last_drawn_key = None;
            if (60.0..84.0).contains(&y) {
                page.focus = 0;
                page.dragging = (330.0..=530.0).contains(&x);
            } else if (84.0..108.0).contains(&y) {
                return self.controls_command(
                    if x >= 320.0 { "gamepad" } else { "keyboard" },
                    sub,
                    enh,
                );
            } else if (108.0..420.0).contains(&y) {
                if x >= 588.0 {
                    let [_, top, _, bottom] = page.thumb();
                    page.bar_grab = Some(if (top..bottom).contains(&(y as i32)) {
                        y - top as f32
                    } else {
                        (bottom - top) as f32 / 2.0
                    });
                } else {
                    page.focus = 2 + page.first + ((y - 108.0) / 24.0) as usize;
                    return self.controls_command("enter", sub, enh);
                }
            } else if (430.0..470.0).contains(&y) {
                return self.controls_command("back", sub, enh);
            }
        }
        if page.dragging {
            self.set_controls_gain(first_person_sensitivity_from_slider(slider_from_x(x)), enh);
        } else if let Some(offset) = page.bar_grab {
            let [_, top, _, bottom] = page.thumb();
            let t = (y - offset - 108.0) / (312 - bottom + top) as f32;
            page.scroll_to((t * (page.count() - VISIBLE) as f32).round() as i32);
            self.last_drawn_key = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrollbar_tracks_both_lists_and_clamps_selection() {
        for pad in [false, true] {
            let mut page = Controls {
                pad,
                focus: 2,
                ..Default::default()
            };
            assert_eq!(page.thumb()[1], 108);
            page.scroll_to(100);
            assert_eq!(page.thumb()[3], 420);
            assert_eq!(page.first, page.count() - VISIBLE);
            assert_eq!(page.focus, page.first + 2);
            page.focus = 0;
            page.reveal();
            assert_eq!(page.first, 0);
            page.focus = page.back() - 1;
            page.reveal();
            assert_eq!(page.thumb()[3], 420);
        }
    }

    #[test]
    fn controls_commands_emit_expected_menu_sounds() {
        let root = std::env::temp_dir().join(format!("kq8_controls_sound_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("data")).unwrap();
        std::fs::write(root.join("Mask.exe"), b"").unwrap();
        let game = GameDir::open(&root).unwrap();
        let mut log = Log::create("controls_sound_test").unwrap();
        let mut menu = MenuView::load(&game, true, GameMode::Enhanced, Kq8rSettings::default(), &mut log);
        menu.controls = Controls::default();

        // Moving focus Up/Down plays click.aud.
        let (mut sub, mut enh) = (Vec::new(), Vec::new());
        menu.controls_command("down", &mut sub, &mut enh);
        assert_eq!(enh, vec![EnhancedAction::PlaySound("click.aud")]);
        assert!(sub.is_empty());

        // Switching tab plays intrface.aud; repeating same tab is silent.
        enh.clear();
        menu.controls_command("gamepad", &mut sub, &mut enh);
        assert_eq!(enh, vec![EnhancedAction::PlaySound("intrface.aud")]);
        enh.clear();
        menu.controls_command("gamepad", &mut sub, &mut enh);
        assert!(enh.is_empty());
        menu.controls_command("keyboard", &mut sub, &mut enh);
        assert_eq!(enh, vec![EnhancedAction::PlaySound("intrface.aud")]);

        // Activating a binding row enters capture mode and plays intrface.aud.
        menu.controls.focus = 2;
        enh.clear();
        menu.controls_command("enter", &mut sub, &mut enh);
        assert!(menu.movekeys_state.capturing.is_some());
        assert_eq!(enh, vec![EnhancedAction::PlaySound("intrface.aud")]);

        // Invalid key (reserved Esc/F2/Z) plays click.aud matching MoveKeysState::press_vk.
        sub.clear();
        menu.controls_command("vk:90", &mut sub, &mut enh); // 'Z'
        assert!(sub.contains(&SubmenuAction::PlaySound("click.aud")));

        // Valid Modern binding (row >= MOVE_KEY_COUNT) plays intrface.aud.
        menu.movekeys_state.capturing = Some(MOVE_KEY_COUNT);
        sub.clear();
        let free_vk = 0x59; // 'Y'
        menu.controls_command(&format!("vk:{free_vk}"), &mut sub, &mut enh);
        assert_eq!(menu.kq8r_settings.modern_keys[0], free_vk);
        assert!(menu.movekeys_state.capturing.is_none());
        assert!(sub.contains(&SubmenuAction::PlaySound("intrface.aud")));

        let _ = std::fs::remove_dir_all(&root);
    }
}
