//! What an Xbox-style controller does (M8, ours; docs/DESIGN.md "M8
//! gamepad"). Only the rules; the viewer reads the controller and carries
//! them out.

use crate::controls::Action;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button { A, B, X, Y, Lb, Rb, Lt, Rt, Up, Down, Left, Right, L3, R3, View, Start }

impl Button {
    pub const ALL: [Button; 16] = [
        Button::A, Button::B, Button::X, Button::Y, Button::Lb, Button::Rb, Button::Lt, Button::Rt,
        Button::Up, Button::Down, Button::Left, Button::Right, Button::L3, Button::R3, Button::View, Button::Start,
    ];

    /// Its name in the log and in `--key pad:NAME`.
    pub fn name(self) -> String { format!("{self:?}").to_ascii_lowercase() }

    pub fn named(word: &str) -> Option<Button> {
        Self::ALL.into_iter().find(|b| b.name().eq_ignore_ascii_case(word))
    }

    /// Its name for the player.
    pub fn label(self) -> &'static str {
        match self {
            Button::A => "A", Button::B => "B", Button::X => "X", Button::Y => "Y",
            Button::Lb => "LB", Button::Rb => "RB", Button::Lt => "LT", Button::Rt => "RT",
            Button::Up => "D-pad Up", Button::Down => "D-pad Down",
            Button::Left => "D-pad Left", Button::Right => "D-pad Right",
            Button::L3 => "L3", Button::R3 => "R3", Button::View => "View", Button::Start => "Start",
        }
    }
}

/// Where the player is, as far as the buttons are concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// Nothing listens (loading, another program in front).
    Away,
    /// `crosshair`: the Modern camera draws, so clicks have a target.
    Play { crosshair: bool },
    /// Play goes on while the player looks through the bars.
    Inventory { crosshair: bool },
    Map,
    /// A help page or the portal's question.
    Question,
    /// `choosing_key`: the Controls page takes the next key as the new one.
    Menu { choosing_key: bool },
    Film,
}

impl Place {
    /// A button held from one kind of place to another does nothing there.
    pub fn same_kind(self, other: Place) -> bool {
        self == other || (self.in_play().is_some() && other.in_play().is_some())
    }

    /// Whether Connor is played here, and then the `crosshair`.
    pub fn in_play(self) -> Option<bool> {
        match self {
            Place::Play { crosshair } | Place::Inventory { crosshair } => Some(crosshair),
            _ => None,
        }
    }

    /// The left stick moves the pointer.
    pub fn has_pointer(self) -> bool {
        matches!(self, Place::Map | Place::Question | Place::Menu { choosing_key: false })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuKey { Up, Down, Left, Right, Enter, Escape }

/// What a button causes. Those marked "held" last as long as the button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// Held: the key of this row of `movekeys.kq`.
    Row(usize),
    /// Once: a named action.
    Do(Action),
    /// Held: the left mouse button.
    Click,
    /// Held: the original's hold-to-interact key and the left mouse button.
    InteractClick,
    /// Held: a key of the menus.
    Key(MenuKey),
    /// Once: the question's "No", or the help page's way out.
    Dismiss,
    /// Once: the map's page before or after.
    MapPage(i32),
    /// Once: the item in use goes back; with none, the player looks through
    /// the bars.
    OpenInventory,
    /// Once: something in the bars.
    Inventory(Inventory),
    /// Once: as F2, into first person or back.
    FirstPerson,
}

/// Looking through the bars.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Inventory {
    /// Or, with an item in use, only put that back.
    Open,
    Close,
    /// To the next slot: right and down are positive.
    Step([i32; 2]),
    /// As a left click on the slot: a key item becomes the item in use or
    /// goes back, a healing item is used, a weapon is drawn.
    Use,
    /// As a right click: Connor describes what is in it.
    Describe,
}

/// Rows of `movekeys.kq`.
pub const FORWARD: usize = 0;
pub const BACK: usize = 1;
pub const RIGHT: usize = 2;
pub const LEFT: usize = 3;
pub const RUN: usize = 4;
pub const JUMP: usize = 5;
pub const SWAP_WEAPON: usize = 6;
pub const CENTRE: usize = 7;
pub const MAP: usize = 8;
pub const POWER: usize = 9;
pub const HOLD_TO_INTERACT: usize = 10;
pub const BOTTOM_BAR: usize = 12;

/// `by_pointer`: the stick moved the pointer after the last D-pad press, so A
/// clicks there.
pub fn effect(button: Button, place: Place, by_pointer: bool) -> Option<Effect> {
    use Button::*;
    use Effect::*;
    Some(match place {
        Place::Away => return None,
        Place::Inventory { crosshair } => match button {
            A => Effect::Inventory(self::Inventory::Use),
            X => Effect::Inventory(self::Inventory::Describe),
            B => Effect::Inventory(self::Inventory::Close),
            Up => Effect::Inventory(self::Inventory::Step([0, -1])),
            Down => Effect::Inventory(self::Inventory::Step([0, 1])),
            Left => Effect::Inventory(self::Inventory::Step([-1, 0])),
            Right => Effect::Inventory(self::Inventory::Step([1, 0])),
            _ => return effect(button, Place::Play { crosshair }, by_pointer),
        },
        Place::Play { crosshair } => match button {
            A => Row(JUMP),
            B => OpenInventory,
            X if crosshair => Do(Action::Interact),
            X => InteractClick,
            Y => Do(Action::DrawOrSheathe),
            Lb => Do(Action::PreviousHealing),
            Rb => Do(Action::NextHealing),
            Lt => Row(POWER),
            Rt => Click,
            Up => Row(SWAP_WEAPON),
            Down => Do(Action::UseHealing),
            // Key items are chosen in the inventory.
            Left => return None,
            Right => Row(BOTTOM_BAR),
            L3 => Row(RUN),
            R3 => Row(CENTRE),
            View => Row(MAP),
            Start => Key(MenuKey::Escape),
        },
        Place::Map => match button {
            A => Click,
            B | View => Row(MAP),
            Lb => MapPage(-1),
            Rb => MapPage(1),
            Start => Key(MenuKey::Escape),
            _ => return None,
        },
        // Which key is chosen must stay the player's: no button may be it.
        Place::Menu { choosing_key: true } => match button {
            B | Start => Key(MenuKey::Escape),
            _ => return None,
        },
        Place::Question | Place::Menu { .. } => match button {
            A if by_pointer => Click,
            A => Key(MenuKey::Enter),
            B if place == Place::Question => Dismiss,
            B | Start => Key(MenuKey::Escape),
            Up => Key(MenuKey::Up),
            Down => Key(MenuKey::Down),
            Left => Key(MenuKey::Left),
            Right => Key(MenuKey::Right),
            _ => return None,
        },
        Place::Film => match button {
            A => Key(MenuKey::Enter),
            B | Start => Key(MenuKey::Escape),
            _ => return None,
        },
    })
}

/// Pressed twice in play it changes to first person and back.
pub const FIRST_PERSON: Button = Button::R3;
/// The second press comes at most this long after the first, seconds.
pub const TWICE_WITHIN: f64 = 0.35;

/// What the second of two quick presses does instead of `effect`. The first
/// one has already acted: waiting for a second would delay it every time.
pub fn effect_twice(button: Button, place: Place) -> Option<Effect> {
    (button == FIRST_PERSON && place.in_play().is_some()).then_some(Effect::FirstPerson)
}

/// The button that causes this in play, for the player to read.
pub fn button_for(wanted: Effect, crosshair: bool) -> Option<&'static str> {
    Button::ALL.into_iter().find(|b| effect(*b, Place::Play { crosshair }, false) == Some(wanted)).map(Button::label)
}

/// Travel of a stick that counts as none: at rest it is never quite in the
/// middle.
pub const DEAD: f32 = 0.24;
const FULL: f32 = 0.95;
const TRIGGER_ON: f32 = 0.4;
const TRIGGER_OFF: f32 = 0.25;
/// Looking at full travel, radians per second: sideways, up and down.
const LOOK: [f32; 2] = [2.4, 1.5];

/// A stick's reading (right, up) without its dead zone: the same direction,
/// length 0 to 1.
pub fn pull(raw: [f32; 2]) -> [f32; 2] {
    let length = raw[0].hypot(raw[1]);
    if !length.is_finite() || length <= DEAD { return [0.0; 2]; }
    let share = ((length - DEAD) / (FULL - DEAD)).min(1.0) / length;
    raw.map(|v| v * share)
}

/// Small movements finer: the length squared.
pub fn finer(pulled: [f32; 2]) -> [f32; 2] {
    let length = pulled[0].hypot(pulled[1]);
    pulled.map(|v| v * length)
}

/// How fast the view turns, radians per second: (right, down).
pub fn look_speed(pulled: [f32; 2]) -> [f32; 2] {
    let [x, y] = finer(pulled);
    [x * LOOK[0], -y * LOOK[1]]
}

/// A trigger as a button; it lets go lower than it acts, so it can't flutter.
pub fn trigger_down(was: bool, travel: f32) -> bool {
    travel > if was { TRIGGER_OFF } else { TRIGGER_ON }
}

/// Connor's way in the view: 0 is away from the player, left positive.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Walk {
    pub angle: f32,
    /// He walks backward, facing the other way.
    pub back: bool,
}

/// Only with a weapon out does he back away. The two limits keep him from
/// changing his mind while the stick points straight sideways.
pub fn walk(pulled: [f32; 2], weapon_out: bool, before: Option<Walk>) -> Option<Walk> {
    if pulled == [0.0; 2] { return None; }
    let angle = (-pulled[0]).atan2(pulled[1]);
    let limit = if before.is_some_and(|w| w.back) { 100.0f32 } else { 115.0 };
    Some(Walk { angle, back: weapon_out && angle.abs() > limit.to_radians() })
}

/// The movement rows the stick stands for where he does not walk by the
/// view: one, or two on a diagonal.
pub fn movement_rows(pulled: [f32; 2]) -> Vec<usize> {
    let length = pulled[0].hypot(pulled[1]);
    if length == 0.0 { return Vec::new(); }
    let [x, y] = pulled.map(|v| v / length);
    let part = (std::f32::consts::FRAC_PI_8).sin();
    [(y > part, FORWARD), (y < -part, BACK), (x > part, RIGHT), (x < -part, LEFT)]
        .into_iter().filter(|(on, _)| *on).map(|(_, row)| row).collect()
}

/// The slot the outline goes to from slot `from`, `way` (right, down)
/// from it; `slots` are rectangles (left, top, right, bottom). Sideways it
/// stays in its bar, up and down it prefers what is nearest.
pub fn next_slot(slots: &[[f32; 4]], from: usize, way: [i32; 2]) -> Option<usize> {
    let middle = |r: &[f32; 4]| [(r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0];
    let at = middle(slots.get(from)?);
    let sideways = way[0] != 0;
    slots.iter().enumerate().filter(|(k, _)| *k != from).filter_map(|(k, r)| {
        let to = middle(r);
        let gone = [to[0] - at[0], to[1] - at[1]];
        let (along, across) = if sideways { (gone[0] * way[0] as f32, gone[1].abs()) } else { (gone[1] * way[1] as f32, gone[0].abs()) };
        let height = r[3] - r[1];
        let near = if sideways { along > 1.0 && across < height * 3.0 } else { along > height / 2.0 };
        near.then_some((k, along + across))
    }).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(k, _)| k)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};

    #[test]
    fn every_button_acts_in_play_and_only_once() {
        let play = Place::Play { crosshair: true };
        let free = [Button::Left];
        let all: Vec<Effect> = Button::ALL.into_iter().filter(|b| !free.contains(b)).map(|b| effect(b, play, false).unwrap()).collect();
        for (i, e) in all.iter().enumerate() { assert!(!all[..i].contains(e), "{e:?} twice"); }
        // The named actions have no other way in from a controller.
        let by_inventory = [Action::PutBack];
        for action in Action::ALL.into_iter().filter(|a| !by_inventory.contains(a)) { assert!(all.contains(&Effect::Do(action)), "{action:?}"); }
        assert_eq!(effect(Button::B, play, false), Some(Effect::OpenInventory));
        for b in Button::ALL { assert_eq!(Button::named(&b.name()), Some(b)); }
    }

    #[test]
    fn a_button_means_what_its_place_says() {
        let menu = Place::Menu { choosing_key: false };
        assert_eq!(effect(Button::A, menu, false), Some(Effect::Key(MenuKey::Enter)));
        assert_eq!(effect(Button::A, menu, true), Some(Effect::Click));
        assert_eq!(effect(Button::B, Place::Question, false), Some(Effect::Dismiss));
        assert_eq!(effect(Button::X, Place::Play { crosshair: false }, false), Some(Effect::InteractClick));
        let choosing = Place::Menu { choosing_key: true };
        for b in Button::ALL {
            assert_eq!(effect(b, Place::Away, false), None);
            let left = effect(b, choosing, false);
            assert!(left.is_none() || left == Some(Effect::Key(MenuKey::Escape)), "{b:?} would become the key");
        }
        assert!(Place::Play { crosshair: true }.same_kind(Place::Play { crosshair: false }));
        assert!(!menu.same_kind(Place::Question) && !choosing.has_pointer());
    }

    #[test]
    fn only_r3_twice_in_play_is_first_person() {
        for b in Button::ALL {
            for place in [Place::Play { crosshair: true }, Place::Play { crosshair: false }, Place::Inventory { crosshair: true }] {
                assert_eq!(effect_twice(b, place), (b == Button::R3).then_some(Effect::FirstPerson), "{b:?}");
            }
            for place in [Place::Away, Place::Map, Place::Question, Place::Menu { choosing_key: false }, Place::Film] {
                assert_eq!(effect_twice(b, place), None, "{b:?} in {place:?}");
            }
        }
    }

    #[test]
    fn the_bars_take_the_d_pad_a_and_b_and_leave_the_rest_to_play() {
        let (bars, play) = (Place::Inventory { crosshair: true }, Place::Play { crosshair: true });
        for b in Button::ALL {
            let here = effect(b, bars, false).unwrap();
            let taken = matches!(b, Button::A | Button::B | Button::X | Button::Up | Button::Down | Button::Left | Button::Right);
            assert_eq!(matches!(here, Effect::Inventory(_)), taken, "{b:?}");
            if !taken { assert_eq!(Some(here), effect(b, play, false)); }
        }
        assert!(bars.same_kind(play) && !bars.has_pointer());
    }

    #[test]
    fn the_outline_goes_along_a_bar_and_across_to_the_other() {
        let slot = |x: f32, y: f32| [x, y, x + 30.0, y + 30.0];
        // Three at the top, four at the bottom, the last a little higher.
        let slots = [slot(0.0, 0.0), slot(40.0, 0.0), slot(400.0, 0.0), slot(0.0, 400.0), slot(200.0, 400.0), slot(240.0, 400.0), slot(500.0, 380.0)];
        assert_eq!(next_slot(&slots, 0, [1, 0]), Some(1));
        assert_eq!(next_slot(&slots, 1, [1, 0]), Some(2), "over a gap");
        assert_eq!(next_slot(&slots, 2, [1, 0]), None, "not down to the other bar");
        assert_eq!(next_slot(&slots, 5, [1, 0]), Some(6));
        assert_eq!(next_slot(&slots, 1, [0, 1]), Some(3));
        assert_eq!(next_slot(&slots, 6, [0, -1]), Some(2));
        assert_eq!(next_slot(&slots, 4, [0, 1]), None);
        assert_eq!(next_slot(&slots, 9, [0, 1]), None);
    }

    #[test]
    fn sticks_and_triggers_ignore_rest_and_reach_full() {
        assert_eq!(pull([0.1, -0.2]), [0.0; 2]);
        assert_eq!(pull([f32::NAN, 0.0]), [0.0; 2]);
        assert!((pull([0.0, 1.0])[1] - 1.0).abs() < 1e-6);
        let corner = pull([1.0, 1.0]);
        assert!((corner[0].hypot(corner[1]) - 1.0).abs() < 1e-6, "a corner is no faster");
        assert!(pull([0.25, 0.0])[0] < 0.02, "no jump at the dead zone's edge");
        let [right, down] = look_speed(pull([0.0, 1.0]));
        assert!(right == 0.0 && down < 0.0, "stick up looks up");
        assert!(!trigger_down(false, 0.3) && trigger_down(true, 0.3) && trigger_down(false, 0.5) && !trigger_down(true, 0.2));
    }

    #[test]
    fn the_stick_points_connor_and_backs_him_away_only_with_a_weapon() {
        let to = |x: f32, y: f32, armed, before| walk([x, y], armed, before).unwrap();
        assert_eq!(walk([0.0; 2], true, None), None);
        assert!((to(-1.0, 0.0, false, None).angle - FRAC_PI_2).abs() < 1e-6, "left is positive");
        assert!((to(0.5, 0.5, false, None).angle + FRAC_PI_4).abs() < 1e-6);
        let toward = to(0.0, -1.0, false, None);
        assert!((toward.angle.abs() - PI).abs() < 1e-6 && !toward.back);
        let backing = to(0.0, -1.0, true, None);
        assert!(backing.back);
        // 107 degrees: between the limits, so it stays what it was.
        let (x, y) = (107.0f32.to_radians().sin(), 107.0f32.to_radians().cos());
        assert!(!to(x, y, true, None).back && to(x, y, true, Some(backing)).back);
    }

    #[test]
    fn away_from_the_modern_camera_the_stick_is_the_movement_keys() {
        assert!(movement_rows([0.0; 2]).is_empty());
        assert_eq!(movement_rows([0.1, 0.9]), [FORWARD]);
        assert_eq!(movement_rows([-0.3, -0.3]), [BACK, LEFT]);
        assert_eq!(movement_rows([1.0, 0.2]), [RIGHT]);
    }
}
