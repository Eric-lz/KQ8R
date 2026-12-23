//! Which button does what right now (M8, ours; docs/DESIGN.md "M8 button
//! hints"). Reads the game and changes nothing; the viewer draws it.
use crate::active::Active;
use crate::chest::ChestState;
use crate::door::DoorState;
use crate::gamepad::Button;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Ready,
    /// The button is right, but nothing is in reach yet.
    Waiting,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hint {
    pub button: Button,
    /// Empty: the button alone.
    pub label: String,
    pub tone: Tone,
}

impl Hint {
    fn new(button: Button, label: impl Into<String>, tone: Tone) -> Self {
        Hint { button, label: label.into(), tone }
    }
}

/// What Interact does to `target` with nothing in hand.
fn verb(a: &Active, target: &str) -> Option<&'static str> {
    let w = &a.world;
    Some(if w.conv_infos.iter().any(|f| f.partner().eq_ignore_ascii_case(target)) {
        "Talk"
    } else if w.items.index(target).is_some() {
        "Pick up"
    } else if let Some(i) = w.chest_index(target) {
        match w.chests[i].chest.state {
            ChestState::Closed => "Open",
            ChestState::Open => "Take",
            ChestState::Empty => return None,
        }
    } else if w.door_index(target).is_some_and(|i| matches!(w.doors[i].door.state, DoorState::Closed | DoorState::Closing)) {
        "Open"
    } else {
        "Interact"
    })
}

/// Beside the crosshair (rules 1-3): only for what the player aims at or has
/// taken in hand, never what to try next. `target`: what Interact would act on,
/// if it is in reach.
pub fn at_crosshair(a: &Active, target: Option<&str>) -> Vec<Hint> {
    let w = &a.world;
    let Some(held) = w.hand.as_ref().and_then(|h| w.items.get(h)) else {
        return target.and_then(|t| verb(a, t)).map(|v| Hint::new(Button::X, v, Tone::Ready)).into_iter().collect();
    };
    let category = w.items.kind(&held.kind).map_or("", |k| k.category.as_str());
    let refuses = target.is_some_and(|t| w.items.index(t).is_some() || w.chest_index(t).is_some());
    let mut hints = Vec::new();
    if category == crate::rope::ROPE_CATEGORY {
        hints.push(Hint::new(Button::X, "Use", Tone::Ready));
    } else if category == "Rock" {
        hints.push(Hint::new(Button::Rt, "Throw", Tone::Ready));
    } else if !refuses {
        let tone = if target.is_some() { Tone::Ready } else { Tone::Waiting };
        hints.push(Hint::new(Button::X, "Use", tone));
    }
    hints.push(Hint::new(Button::B, "Cancel", Tone::Ready));
    hints
}

/// On the slot D-pad down uses (rule 4): its art says the rest.
pub fn healing() -> Hint { Hint::new(Button::Down, "", Tone::Ready) }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controls::Action;
    use crate::gamepad::{effect, Effect, Place};
    use crate::item::Place as At;
    use crate::item::Items;

    fn active(carried: &[&str]) -> (Active, Vec<String>) {
        let rows = [
            ("INVITEM_Mushroom", 1, "HealthItem", "none"), ("INVITEM_RopeAndHook", 0, "Rope", "IDBMA_CURS"),
            ("INVITEM_Rock", 1, "Rock", "IDBMA_CURS"), ("INVITEM_SilverCoins", 1, "Money", "IDBMA_CURS"),
            ("INVITEM_Scroll", 0, "QuestItem", "IDBMA_CURS"), ("INVITEM_Candle", 0, "QuestItem", "IDBMA_CURS"),
            ("INVITEM_Sealed", 0, "QuestItem", "none"), ("INVITEM_KeepKey", 0, "QuestItem", "IDBMA_CURS"),
        ];
        let mut text = format!("[InventoryItemTypeList]\nnumItems={}\n", rows.len());
        for (n, (name, stacks, category, cursor)) in rows.iter().enumerate() {
            text.push_str(&format!("item{n}=\tKQInventoryItemType\t{name}\t1\t0\t0\t0\t0\t0\t{stacks}\t{category}\tIDBMP_X\t1 0 0 1\tNoModeChange\t0\t1\tnone\tnone\tnone\tx.kqs\t{cursor}\t1\t256\n"));
        }
        let mut a = Active::new(Default::default(), vec![], vec![], ["Connor".to_string()], Vec::<(String, Vec<u8>)>::new());
        a.world.items = Items::new(kq8_data::items::ItemTypes::parse(text.as_bytes()).0, []);
        a.world.connor_at = Some([1.0, 2.0, 3.0]);
        let names = carried.iter().map(|kind| {
            let place = At::World { position: [0.0; 3], angles: [0.0; 3] };
            let name = a.world.items.make(kind, 1, place).unwrap().name.clone();
            crate::connor_inventory::receive(&mut a.world, &name, None, "test");
            name
        }).collect();
        (a, names)
    }

    fn said(a: &Active, target: Option<&str>) -> Vec<(Button, String, Tone)> {
        at_crosshair(a, target).into_iter().map(|h| (h.button, h.label, h.tone)).collect()
    }

    #[test]
    fn every_hinted_button_does_what_its_hint_says() {
        let play = Place::Play { crosshair: true };
        assert_eq!(effect(Button::X, play, false), Some(Effect::Do(Action::Interact)));
        assert_eq!(effect(Button::Rt, play, false), Some(Effect::Click));
        assert_eq!(effect(Button::B, play, false), Some(Effect::OpenInventory));
        assert_eq!(effect(healing().button, play, false), Some(Effect::Do(Action::UseHealing)));
    }

    #[test]
    fn the_item_in_use_decides_the_hint() {
        let (mut a, n) = active(&["KeepKey", "RopeAndHook", "Rock", "SilverCoins"]);
        let back = (Button::B, "Cancel".to_string(), Tone::Ready);
        assert!(said(&a, None).is_empty(), "nothing in hand, nothing to do");

        a.world.hand = Some(n[0].clone());
        assert_eq!(said(&a, None), [(Button::X, "Use".into(), Tone::Waiting), back.clone()]);
        assert_eq!(said(&a, Some("keepdrr"))[0], (Button::X, "Use".into(), Tone::Ready));
        let lying = a.world.items.make("Candle", 1, At::World { position: [0.0; 3], angles: [0.0; 3] }).unwrap().name.clone();
        assert_eq!(said(&a, Some(&lying)), [back.clone()], "things on the ground accept no item");

        a.world.hand = Some(n[1].clone());
        assert_eq!(said(&a, None), [(Button::X, "Use".into(), Tone::Ready), back.clone()]);
        a.world.hand = Some(n[2].clone());
        assert_eq!(said(&a, None), [(Button::Rt, "Throw".into(), Tone::Ready), back]);

        a.world.hand = None;
        assert_eq!(said(&a, Some(&lying)), [(Button::X, "Pick up".into(), Tone::Ready)]);
        a.world.rope.status = crate::rope::Status::Bottom;
        assert!(said(&a, None).is_empty(), "a rope place does not give away the rope");
    }
}
