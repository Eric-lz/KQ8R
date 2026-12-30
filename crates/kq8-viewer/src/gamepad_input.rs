//! Controller reading and key translation from ksavila/KQ8-REA (a6bc30c0).
use bevy::prelude::*;
use kq8_core::gamepad::{self, Button, MenuKey};

/// The controllers' state, all of them taken together.
#[derive(Default)]
struct Reading {
    down: Vec<Button>,
    left: [f32; 2],
    right: [f32; 2],
}

fn engine_button(button: Button) -> GamepadButton {
    match button {
        Button::A => GamepadButton::South,
        Button::B => GamepadButton::East,
        Button::X => GamepadButton::West,
        Button::Y => GamepadButton::North,
        Button::Lb => GamepadButton::LeftTrigger,
        Button::Rb => GamepadButton::RightTrigger,
        Button::Lt => GamepadButton::LeftTrigger2,
        Button::Rt => GamepadButton::RightTrigger2,
        Button::Up => GamepadButton::DPadUp,
        Button::Down => GamepadButton::DPadDown,
        Button::Left => GamepadButton::DPadLeft,
        Button::Right => GamepadButton::DPadRight,
        Button::L3 => GamepadButton::LeftThumb,
        Button::R3 => GamepadButton::RightThumb,
        Button::View => GamepadButton::Select,
        Button::Start => GamepadButton::Start,
    }
}

impl Reading {
    fn add(&mut self, pad: &Gamepad, before: &[Button]) {
        for button in Button::ALL {
            let engine = engine_button(button);
            let travel = pad.get(engine).unwrap_or(0.0);
            let down = match button {
                Button::Lt | Button::Rt => gamepad::trigger_down(before.contains(&button), travel),
                // A whole tap can fall between two frames.
                _ => pad.pressed(engine) || pad.just_pressed(engine),
            };
            if down && !self.down.contains(&button) {
                self.down.push(button);
            }
        }
        for (mine, stick) in [(&mut self.left, pad.left_stick()), (&mut self.right, pad.right_stick())] {
            if stick.length() > mine[0].hypot(mine[1]) {
                *mine = stick.to_array();
            }
        }
    }
}

fn menu_key(key: MenuKey) -> KeyCode {
    match key {
        MenuKey::Up => KeyCode::ArrowUp,
        MenuKey::Down => KeyCode::ArrowDown,
        MenuKey::Left => KeyCode::ArrowLeft,
        MenuKey::Right => KeyCode::ArrowRight,
        MenuKey::Enter => KeyCode::Enter,
        MenuKey::Escape => KeyCode::Escape,
    }
}

use crate::connor_view::ConnorSim;
use crate::door_view::DoorSim;
use crate::game_camera::{CameraChoice, GameCam};
use crate::gui_view::{BarAction, BarActions, Gui};
use crate::menu_view::{vk_to_keycode, MenuView};
use bevy::window::PrimaryWindow;
use kq8_core::controls::Action;
use kq8_core::gamepad::{Effect, Inventory, Place};
use kq8_core::kq8r_settings::CameraStyle;
use kq8_core::weapons::{Ask, WeaponMode};

#[derive(Resource, Default)]
pub struct Pad {
    before: Vec<Button>,
    script: Vec<(Button, u64)>,
    frame: u64,
    generation: u64,
    last_r3: Option<f64>,
    previous_place: Option<Place>,
    pub active: bool,
    pub look: Vec2,
    pub walk: Option<gamepad::Walk>,
    pub attack: bool,
    pub interact: bool,
    pub inventory: Option<usize>,
    healing: usize,
    pub healing_slot: Option<usize>,
    pub hint: String,
    pointer: bool,
    virtual_keys: Vec<KeyCode>,
    virtual_click: bool,
    dragging_map: bool,
}

pub fn install(app: &mut App, keys: &mut Vec<(String, u64)>) {
    let mut pad = Pad::default();
    keys.retain(|(name, frame)| {
        if let Some(button) = name.strip_prefix("pad:").and_then(Button::named) {
            pad.script.push((button, *frame));
            false
        } else {
            true
        }
    });
    app.insert_resource(pad)
        .add_systems(
            Update,
            read.after(crate::gui_view::fit_screen)
                .before(crate::menu_view::menu_step)
                .before(crate::game_camera::camera_input),
        )
        .add_systems(Last, remove_virtual_input);
}

// Add only keys that are not already physically down. Remove them before
// the next frame's real input events, retaining edges for the menu controls.
fn overlay<T: Copy + Eq + std::hash::Hash + Send + Sync + 'static>(
    input: &mut ButtonInput<T>,
    previous: &[T],
    desired: &[T],
) -> Vec<T> {
    let mut added = Vec::new();
    for &key in previous {
        if !desired.contains(&key) && !input.pressed(key) {
            input.press(key);
            input.clear_just_pressed(key);
            input.release(key);
        }
    }
    for &key in desired {
        if !input.pressed(key) {
            input.press(key);
            if previous.contains(&key) {
                input.clear_just_pressed(key);
            }
            added.push(key);
        }
    }
    added
}

fn remove_virtual_input(
    pad: Res<Pad>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut mouse: ResMut<ButtonInput<MouseButton>>,
) {
    for &k in &pad.virtual_keys {
        keys.reset(k);
    }
    if pad.virtual_click {
        mouse.reset(MouseButton::Left);
    }
}

impl Pad {
    fn actions(&mut self, reading: Reading, place: Place, now: f64) -> Vec<Effect> {
        let changed = self.previous_place.is_some_and(|p| !p.same_kind(place));
        if changed {
            self.last_r3 = None;
            self.pointer = false;
        }
        self.previous_place = Some(place);
        let mut out = Vec::new();
        for &b in &reading.down {
            if self.before.contains(&b) {
                continue;
            }
            if matches!(b, Button::Down | Button::Up | Button::Left | Button::Right) {
                self.pointer = false;
            }
            if b == Button::R3 && place.in_play().is_some() {
                if self.last_r3.take().is_some_and(|t| now - t <= gamepad::TWICE_WITHIN) {
                    out.push(Effect::FirstPerson);
                    continue;
                }
                self.last_r3 = Some(now);
            }
            if let Some(action) = gamepad::effect(b, place, self.pointer) {
                out.push(action);
            }
        }
        self.before = reading.down;
        out
    }
}

fn step_index(index: usize, change: i32, count: usize) -> usize {
    (index as i32 + change).rem_euclid(count.max(1) as i32) as usize
}

#[allow(clippy::too_many_arguments)]
fn read(
    mut pad: ResMut<Pad>,
    pads: Query<&Gamepad>,
    time: Res<Time<Real>>,
    mut window: Query<&mut Window, With<PrimaryWindow>>,
    (mut keys, mut buttons, motion): (
        ResMut<ButtonInput<KeyCode>>,
        ResMut<ButtonInput<MouseButton>>,
        Res<bevy::input::mouse::AccumulatedMouseMotion>,
    ),
    menu: Option<Res<MenuView>>,
    mut gui: Option<ResMut<Gui>>,
    mut sim: Option<ResMut<DoorSim>>,
    mut connor: Option<ResMut<ConnorSim>>,
    mut camera: Option<ResMut<GameCam>>,
    choice: Option<Res<CameraChoice>>,
    mut bar: Option<ResMut<BarActions>>,
    change: Res<crate::world_build::WorldChange>,
    (movie, debug): (
        Option<Res<crate::movie_view::MoviePlayer>>,
        Res<crate::debug_menu::DebugMenu>,
    ),
    shared: Res<crate::Shared>,
) {
    let Some(menu) = menu else { return };
    let Ok(mut window) = window.single_mut() else { return };
    let pad = &mut *pad;
    if crate::world_build::new_world(&change, &mut pad.generation) {
        pad.inventory = None;
        pad.healing = 0;
        pad.walk = None;
        pad.last_r3 = None;
    }
    pad.frame += 1;
    let mut reading = Reading::default();
    for device in &pads {
        reading.add(device, &pad.before);
    }
    let mut scripted = false;
    pad.script.retain(|&(button, frame)| {
        if frame > pad.frame {
            return true;
        }
        scripted = true;
        if !reading.down.contains(&button) {
            reading.down.push(button);
        }
        false
    });
    let focused = window.focused || scripted;
    let left = gamepad::pull(reading.left);
    let right = gamepad::pull(reading.right);
    let was_active = pad.active;
    if (pads.is_empty() && pad.script.is_empty() && !scripted)
        || !focused
        || keys.get_just_pressed().next().is_some()
        || buttons.get_just_pressed().next().is_some()
        || motion.delta.length_squared() > 1.0
    {
        pad.active = false;
    }
    if focused && (left != [0.; 2] || right != [0.; 2] || reading.down.iter().any(|b| !pad.before.contains(b))) {
        pad.active = true;
    }
    if was_active != pad.active {
        shared
            .log
            .lock()
            .unwrap()
            .detail(format!("gamepad active = {}", pad.active));
    }
    let modern = camera.as_deref().is_some_and(GameCam::modern_active);
    let map = gui
        .as_deref()
        .is_some_and(|g| g.panels.shown(kq8_core::panels::Panel::Map));
    let place = if !focused || debug.open || menu.is_capturing_thumbnail() {
        Place::Away
    } else if movie.as_deref().is_some_and(|m| m.is_playing()) {
        Place::Film
    } else if menu.state.open {
        Place::Menu {
            choosing_key: menu.movekeys_state.capturing.is_some(),
        }
    } else if !change.is_playing() || sim.is_none() || !choice.as_deref().is_some_and(|c| c.game) {
        Place::Away
    } else if gui.as_deref().is_some_and(|g| g.popup.is_some())
        || sim
            .as_deref()
            .is_some_and(|s| s.active.world.help_open() || s.active.world.portal_asking())
    {
        Place::Question
    } else if connor.as_deref().is_none_or(|c| c.hands_off) {
        Place::Away
    } else if map {
        Place::Map
    } else if pad.inventory.is_some() && pad.active {
        Place::Inventory { crosshair: true }
    } else {
        Place::Play { crosshair: true }
    };
    if !pad.active || place.in_play().is_none() {
        pad.inventory = None;
    }
    let dt = time.delta_secs().min(0.1);
    if place.has_pointer() && left != [0.; 2] {
        let [x, y] = gamepad::finer(left);
        let at = window.cursor_position().unwrap_or(window.size() * 0.5);
        let pos = (at + Vec2::new(x, -y) * window.height() * dt)
            .clamp(Vec2::ZERO, (window.size() - Vec2::ONE).max(Vec2::ZERO));
        window.set_cursor_position(Some(pos));
        pad.pointer = true;
    }
    if place == Place::Map {
        let zoom = i32::from(reading.down.contains(&Button::Rt)) - i32::from(reading.down.contains(&Button::Lt));
        if right != [0.; 2] || zoom != 0 {
            if let Some(s) = sim.as_deref_mut() {
                let world = &mut s.active.world;
                if let Some(map) = world.map.as_mut() {
                    let [x, y] = gamepad::finer(right);
                    map.view.pan(f64::from(-x * dt * 240.), f64::from(y * dt * 240.));
                    map.view
                        .zoom(f64::from(zoom) * f64::from(dt) * kq8_core::magic_map::ZOOM_DOUBLING);
                    world.map_view = map.view;
                }
            }
        }
    }
    let mut effects = pad.actions(reading, place, time.elapsed_secs_f64());
    let mut virtual_keys = Vec::new();
    pad.dragging_map &= place == Place::Map && pad.before.contains(&Button::A);
    let mut click = pad.dragging_map;
    let row_key = |row: usize| {
        menu.movekeys_state
            .file
            .bindings
            .get(row)
            .and_then(|b| vk_to_keycode(b.vk))
    };
    pad.hint.clear();
    pad.healing_slot = None;
    pad.look = Vec2::ZERO;
    pad.attack = false;
    pad.interact = false;
    let play = matches!(place, Place::Play { .. });
    let mut walk = None;
    if play {
        let cam = camera.as_deref();
        let orbit =
            cam.is_some_and(|c| c.modern_active() || (c.following && !c.is_first_person() && c.camera_style() == CameraStyle::Enhanced));
        let armed = sim
            .as_deref()
            .is_some_and(|s| s.active.world.weapon_mode != WeaponMode::None);
        if orbit
            && connor
                .as_deref()
                .is_some_and(|c| c.can_steer_by_view())
        {
            walk = gamepad::walk(left, armed, pad.walk);
            if walk.is_some() != pad.walk.is_some() {
                if let Some(c) = connor.as_deref_mut() {
                    c.walker.key_event(kq8_core::connor::MoveKey::Forward, walk.is_some());
                }
            }
        } else {
            virtual_keys.extend(gamepad::movement_rows(left).into_iter().filter_map(row_key));
        }
        pad.look = Vec2::from_array(gamepad::look_speed(right)) * dt;
        if pad.before.contains(&Button::Lt) {
            virtual_keys.push(KeyCode::ShiftLeft);
        }
        if modern {
            for (alias, row) in [
                (KeyCode::KeyW, gamepad::FORWARD),
                (KeyCode::KeyS, gamepad::BACK),
                (KeyCode::KeyA, gamepad::LEFT),
                (KeyCode::KeyD, gamepad::RIGHT),
            ] {
                if keys.pressed(alias) && !menu.kq8r_settings.modern_keys.iter().any(|&k| vk_to_keycode(k) == Some(alias)) && !(0..13).any(|i| row_key(i) == Some(alias)) {
                    virtual_keys.extend(row_key(row));
                }
            }
        }
        if modern && cam.is_some_and(|c| c.is_fps_locked()) {
            for (vk, action) in menu.kq8r_settings.modern_keys.into_iter()
                .zip([Action::Interact, Action::DrawOrSheathe, Action::PutBack]) {
                let Some(key) = vk_to_keycode(vk) else { continue };
                if keys.just_pressed(key)
                    && !(0..13).any(|i| i != gamepad::HOLD_TO_INTERACT && row_key(i) == Some(key))
                {
                    effects.push(Effect::Do(action));
                }
            }
        }
        if pad.active && cam.is_some_and(|c| modern || c.is_enhanced_1p_active()) {
            if let Some(c) = camera.as_deref_mut() {
                c.fps_free_cursor = false;
            }
        }
    }
    pad.walk = walk;
    // The title menu has no world and therefore no inventory queue.
    let mut queued = Vec::new();
    let mut slots = Vec::new();
    if pad.active && place.in_play().is_some() {
        if let Some(s) = sim.as_deref() {
            slots = (0..8)
                .filter(|&k| kq8_core::connor_inventory::slot_item(&s.active.world, k).is_some())
                .collect();
        }
    }
    pad.healing = pad.healing.min(slots.len().saturating_sub(1));
    let mut items = Vec::new();
    if pad.inventory.is_some() || effects.contains(&Effect::OpenInventory) {
        if let Some(g) = gui.as_deref() {
            items = g.controller_items();
        }
    }
    for effect in effects {
        shared
            .log
            .lock()
            .unwrap()
            .detail(format!("controls {place:?} -> {effect:?}"));
        let how = "controller or Modern controls".to_owned();
        match effect {
            Effect::Key(key) => virtual_keys.push(menu_key(key)),
            Effect::Dismiss => virtual_keys.push(KeyCode::Escape),
            Effect::Click if place.in_play().is_none() => {
                click = true;
                pad.dragging_map = place == Place::Map;
            }
            Effect::Click => pad.attack = true,
            Effect::InteractClick | Effect::Do(Action::Interact) => pad.interact = true,
            Effect::FirstPerson => {
                if let Some(c) = camera.as_deref_mut() {
                    c.pressed_fp = true;
                }
            }
            Effect::Row(gamepad::MAP) => {
                if let Some(g) = gui.as_deref_mut() {
                    g.toggle_map(&how);
                }
            }
            Effect::Row(gamepad::BOTTOM_BAR) => {
                if let Some(g) = gui.as_deref_mut() {
                    g.panels.toggle_bottom(&how);
                }
            }
            Effect::Row(gamepad::POWER) => (),
            Effect::Row(row) => virtual_keys.extend(row_key(row)),
            Effect::MapPage(by) => {
                if let Some(s) = sim.as_deref_mut() {
                    s.active.world.map_page(by, &how);
                }
            }
            Effect::Do(Action::DrawOrSheathe) => {
                if let Some(c) = connor.as_deref_mut() {
                    let ask = if c.set_mode == WeaponMode::None {
                        Ask::Draw
                    } else {
                        Ask::Away
                    };
                    c.weapon_keys.push((ask, how));
                }
            }
            Effect::Do(Action::PreviousHealing | Action::NextHealing) => {
                let by = if effect == Effect::Do(Action::PreviousHealing) {
                    -1
                } else {
                    1
                };
                pad.healing = step_index(pad.healing, by, slots.len());
                if let Some(g) = gui.as_deref_mut() { g.show_healing(); }
            }
            Effect::Do(Action::UseHealing) => {
                if let Some(&slot) = slots.get(pad.healing) {
                    queued.push(BarAction::Key { slot, how });
                }
            }
            Effect::OpenInventory | Effect::Do(Action::PutBack) | Effect::Inventory(Inventory::Open) => {
                if let Some(item) = sim.as_deref().and_then(|s| s.active.world.hand.clone()) {
                    queued.push(BarAction::Item { item, left: true, how });
                } else if effect != Effect::Do(Action::PutBack) {
                    pad.inventory = Some(0);
                }
            }
            Effect::Inventory(Inventory::Close) => pad.inventory = None,
            Effect::Inventory(Inventory::Step([x, y])) => {
                let from = pad.inventory.unwrap_or(0);
                pad.inventory = Some(gui.as_deref()
                    .and_then(|g| g.next_controller_item(&items, from, [x,y]))
                    .unwrap_or_else(|| step_index(from, x + y, items.len())));
            }
            Effect::Inventory(action) => {
                let left = action == Inventory::Use;
                if let Some(item) = pad.inventory.and_then(|i| items.get(i)).cloned() {
                    queued.push(BarAction::Item { item, left, how });
                    if left {
                        pad.inventory = None;
                    }
                }
            }
        }
    }
    if pad.active {
        pad.healing_slot = slots.get(pad.healing).copied();
        pad.hint = match place {
            Place::Play { .. } | Place::Inventory { .. } => {
                if let Some(index) = pad.inventory {
                    let index = index.min(items.len().saturating_sub(1));
                    pad.inventory = Some(index);
                    let item = items
                        .get(index)
                        .and_then(|name| sim.as_deref()?.active.world.items.get(name))
                        .map(|o| o.kind.trim_start_matches("INVITEM_"))
                        .unwrap_or("Empty");
                    format!("Inventory   < {item} >    D-pad Select    A Use    X Describe    B Close")
                } else {
                    String::new()
                }
            }
            Place::Menu { choosing_key: false } | Place::Question => {
                "D-pad Navigate    A Confirm    B Back    Left stick Pointer".into()
            }
            Place::Map => {
                "Left stick Point    A Select    Right stick Pan    LT/RT Zoom    LB/RB Page    B Close".into()
            }
            _ => String::new(),
        };
    }
    if let Some(bar) = bar.as_deref_mut() {
        bar.0.extend(queued);
    }
    pad.virtual_keys = overlay(&mut keys, &pad.virtual_keys, &virtual_keys);
    let left_button = [MouseButton::Left];
    pad.virtual_click = !overlay(
        &mut buttons,
        if pad.virtual_click { &left_button } else { &[] },
        if click { &left_button } else { &[] },
    )
    .is_empty();
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAY: Place = Place::Play { crosshair: true };

    #[test]
    fn simulated_controller_uses_engine_buttons_and_sticks() {
        let mut device = Gamepad::default();
        device.digital_mut().press(GamepadButton::West);
        device.analog_mut().set(GamepadButton::RightTrigger2, 0.6);
        device.analog_mut().set(GamepadAxis::LeftStickY, 0.9);
        device.analog_mut().set(GamepadAxis::RightStickX, -0.7);
        let mut reading = Reading::default();
        reading.add(&device, &[]);
        assert!(gamepad::walk(gamepad::pull(reading.left), false, None).is_some());
        assert!(gamepad::look_speed(gamepad::pull(reading.right))[0] < 0.);
        let mut pad = Pad::default();
        assert_eq!(
            pad.actions(reading, PLAY, 0.),
            [Effect::Do(Action::Interact), Effect::Click]
        );
        let mut next = Reading::default();
        next.add(&device, &pad.before);
        assert!(pad.actions(next, PLAY, 0.1).is_empty());
    }

    #[test]
    fn held_confirm_cannot_jump_or_select_an_item_on_transition() {
        let mut pad = Pad::default();
        let held = || Reading {
            down: vec![Button::A],
            ..default()
        };
        assert_eq!(
            pad.actions(held(), Place::Menu { choosing_key: false }, 0.),
            [Effect::Key(MenuKey::Enter)]
        );
        assert!(pad.actions(held(), PLAY, 0.1).is_empty());
        assert!(pad
            .actions(held(), Place::Inventory { crosshair: true }, 0.2)
            .is_empty());
        pad.actions(Reading::default(), PLAY, 0.3);
        assert_eq!(pad.actions(held(), PLAY, 0.4), [Effect::Row(gamepad::JUMP)]);
    }

    #[test]
    fn double_r3_is_cancelled_by_loss_of_focus() {
        let mut pad = Pad::default();
        let tap = || Reading {
            down: vec![Button::R3],
            ..default()
        };
        assert_eq!(pad.actions(tap(), PLAY, 0.), [Effect::Row(gamepad::CENTRE)]);
        pad.actions(Reading::default(), Place::Away, 0.1);
        assert_eq!(pad.actions(tap(), PLAY, 0.2), [Effect::Row(gamepad::CENTRE)]);
        pad.actions(Reading::default(), PLAY, 0.3);
        assert_eq!(pad.actions(tap(), PLAY, 0.4), [Effect::FirstPerson]);
    }

    #[test]
    fn virtual_input_has_one_press_and_release_and_respects_real_keys() {
        let mut input = ButtonInput::default();
        let key = KeyCode::ArrowUp;
        let prev = overlay(&mut input, &[], &[key]);
        assert!(input.just_pressed(key));
        input.reset(key);
        let prev = overlay(&mut input, &prev, &[key]);
        assert!(input.pressed(key) && !input.just_pressed(key));
        input.reset(key);
        assert!(overlay(&mut input, &prev, &[]).is_empty());
        assert!(input.just_released(key));
        input.clear();
        input.press(key);
        assert!(overlay(&mut input, &[], &[key]).is_empty());
        assert!(input.pressed(key));
    }

    #[test]
    fn inventory_cycles_with_empty_and_single_item_lists() {
        assert_eq!(step_index(0, -1, 0), 0);
        assert_eq!(step_index(0, 1, 1), 0);
        assert_eq!(step_index(0, -1, 4), 3);
        assert_eq!(step_index(3, 1, 4), 0);
    }
}
