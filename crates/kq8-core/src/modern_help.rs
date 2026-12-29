//! Modern mouse and keyboard help adapted from ksavila/KQ8-REA a6bc30c0.
/// What popup `case` (`500.MSG`) says instead of the original's text;
/// `None`: the original's is right for this style too. A `^` stands for the
/// key of a `movekeys.kq` row, as in the original's texts
/// (see crate::help::expand_key_placeholders).
pub fn text(case: u8) -> Option<String> {
    Some(match case {
        127 => "CAMERA: Move the mouse to look around Connor. Turn the wheel to zoom in or out. [^7] brings the view back behind him.".into(),
        128 => "ROPE AND HOOK: Near a climbable place a hook icon shows at the lower right, with an arrow for up or down. Middle-click for the pointer and click the rope in the bottom bar ([^<]). Middle-click again, aim there and press [E].".into(),
        131 => "HEALTH ITEMS: Mushrooms, crystals and potions, for example. The keys [1] to [8] use them. Or middle-click for the pointer: a left click on one uses it, a right click describes it.".into(),
        132 => "INVENTORY: Middle-click to free the pointer. Move it to the top edge. Right-click to describe an item or left-click to take it. Middle-click again, aim and press [E] to use it. [X] puts it back.".into(),
        139 => "CAMERA TILT: Move the mouse forward or back to tilt the view up or down.".into(),
        140 => "COMBAT: [F] draws or puts away your weapon. [^6] switches weapons. Aim and left-click to attack.".into(),
        141 => "MOVING CONNOR: [^0] walks him the way you look, [^3] and [^2] to the sides, and [^1] steps back. [^4] switches between walking and running.".into(),
        144 => "To look at something or pick it up, aim at it and press [E]. This works with a weapon out too.".into(),
        145 => "ROPE AND HOOK: Your rope can be used in some places. Release the pointer and click the rope. Middle-click again, aim at the wall and press [E]. On the rope, [^0] and [^1] climb up and down.".into(),
        149 => "USING THINGS: You need not put your weapon away. Aim at something and press [E].".into(),
        _ => return None,
    })
}
