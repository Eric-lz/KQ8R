//! Controller reading and key translation from ksavila/KQ8-REA (a6bc30c0).
use bevy::prelude::*;
use kq8_core::gamepad::{self, Button, MenuKey};

/// The controllers' state, all of them taken together.
#[derive(Default)]
struct Reading {
    down: Vec<Button>,
    left: [f32; 2],
    right: [f32; 2],
    triggers: [f32; 2],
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
                Button::Lt | Button::Rt => {
                    let side = usize::from(button == Button::Rt);
                    self.triggers[side] = self.triggers[side].max(travel);
                    gamepad::trigger_down(before.contains(&button), travel)
                }
                // A whole tap can fall between two frames.
                _ => pad.pressed(engine) || pad.just_pressed(engine),
            };
            if down && !self.down.contains(&button) { self.down.push(button); }
        }
        for (mine, stick) in [(&mut self.left, pad.left_stick()), (&mut self.right, pad.right_stick())] {
            if stick.length() > mine[0].hypot(mine[1]) { *mine = stick.to_array(); }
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
