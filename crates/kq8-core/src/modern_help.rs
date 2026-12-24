//! The help popups' texts for keyboard and mouse with the Modern style (M8,
//! ours; docs/DESIGN.md "M8 help texts for the Modern style with keyboard and
//! mouse"). The wording is ours.

/// The keys of the Modern style's own actions; `None`: it has none now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnKeys {
    pub draw: Option<u8>,
    pub put_back: Option<u8>,
}

/// What popup `case` (`500.MSG`) says instead of the original's text;
/// `None`: the original's is right for this style too. A `^` stands for the
/// key of a `movekeys.kq` row, as in the original's texts
/// (`starting_help::expand_bindings`). `name`: what a key is called.
pub fn text(case: u8, keys: OwnKeys, mut name: impl FnMut(u8) -> String) -> Option<String> {
    Some(match case {
        127 => "CAMERA: Move the mouse to look around Connor. Hold [^9] and turn the wheel to zoom in or out. [^7] brings the view back behind him.".into(),
        128 => "ROPE AND HOOK: Near a climbable place a hook icon shows at the lower right, with an arrow for up or down. Middle-click for the pointer and click the rope in the bottom bar ([^<]). Middle-click again, aim there and press [^:].".into(),
        131 => "HEALTH ITEMS: Mushrooms, crystals and potions, for example. The keys [1] to [8] use them. Or middle-click for the pointer: a left click on one uses it, a right click describes it.".into(),
        132 => {
            let back = keys.put_back.map_or(String::new(), |k| format!(" [{}] puts it back.", name(k)));
            format!("INVENTORY: With no weapon out, middle-click for the pointer and move it to the top edge. Right-click an item to hear about it, left-click to take it. Middle-click again, aim and press [^:] to use it.{back}")
        }
        139 => "CAMERA TILT: Move the mouse forward or back to tilt the view up or down.".into(),
        140 => {
            let draw = keys.draw.map_or(String::new(), |k| format!(" [{}] draws it or puts it away.", name(k)));
            format!("COMBAT: Press [^6] to draw your weapon, and again to switch to another one.{draw} Aim at your opponent and left-click to attack.")
        }
        141 => "MOVING CONNOR: [^0] walks him the way you look, [^3] and [^2] to the sides, and [^1] steps back. [^4] switches between walking and running.".into(),
        144 => "To look at something or pick it up, aim at it and press [^:]. This works with a weapon out too.".into(),
        145 => "ROPE AND HOOK: Your rope can be used in some places. Middle-click for the pointer and click the rope. Middle-click again, aim at the wall and press [^:]. On the rope, [^0] and [^1] climb up and down.".into(),
        149 => "USING THINGS: You need not put your weapon away. Aim at something and press [^:].".into(),
        _ => return None,
    })
}
