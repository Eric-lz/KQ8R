//! Adapted from ksavila/KQ8-REA at a6bc30c0. See docs/DESIGN.md.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Out: put the weapon away. Nothing out: draw the one put away last.
    DrawOrSheathe,
    /// Act on the crosshair target, weapon out or not, with the item in use.
    Interact,
    /// Select the healing item before or after the selected one (gamepad only).
    PreviousHealing,
    NextHealing,
    /// Use the selected healing item (gamepad only).
    UseHealing,
    /// Put the item in use back.
    PutBack,
}

impl Action {
    pub const ALL: [Action; 6] = [
        Action::DrawOrSheathe,
        Action::Interact,
        Action::PreviousHealing,
        Action::NextHealing,
        Action::UseHealing,
        Action::PutBack,
    ];

}
