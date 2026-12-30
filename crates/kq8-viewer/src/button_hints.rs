//! Draws the button hints (M8, ours; docs/DESIGN.md "M8 button hints"): a
//! button and a few words beside the crosshair, and a button alone on the
//! healing slot D-pad down would use. What they say comes from `kq8_core::hints`.

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use kq8_core::connor::Mode;
use kq8_core::gamepad::Button;
use kq8_core::hints::{self, Hint, Tone};

use crate::connor_view::ConnorSim;
use crate::door_view::DoorSim;
use crate::gui_view::Gui;
use crate::log::Log;
use crate::modern_aim::{Preview, CrosshairTarget};

/// A button's size: a share of the window's height, within limits (window
/// pixels).
const SIZE: f32 = 0.034;
const SIZE_LIMITS: [f32; 2] = [16.0, 44.0];
/// A line of hints, in button sizes.
const LINE: f32 = 1.35;
/// Around a button, in button sizes.
const MARGIN: f32 = 0.12;

/// The two beside the crosshair, then the healing item's.
const PLACES: usize = 3;
const HEALING: usize = 2;

#[derive(Component)]
pub struct HintRow {
    place: usize,
    /// What it was last built from.
    shown: Option<(Hint, f32)>,
}

#[derive(Resource)]
pub struct HintLog {
    log: Option<Log>,
    last: [Option<String>; PLACES],
}

impl Default for HintLog {
    fn default() -> Self { HintLog { log: Log::create("hints").ok(), last: Default::default() } }
}

/// Every frame, after the bars and the crosshair are placed.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    mut commands: Commands,
    pad: Option<Res<crate::gamepad_input::Pad>>,
    gui: Option<Res<Gui>>,
    scale: Res<bevy::ui::UiScale>,
    modern: Res<Preview>,
    (connor, doors): (Option<Res<ConnorSim>>, Option<Res<DoorSim>>),
    speech: Option<Res<crate::talk_view::Speech>>,
    window: Query<&Window, With<PrimaryWindow>>,
    camera: Query<&Camera, With<Camera3d>>,
    mut rows: Query<(Entity, &mut HintRow, &mut Node, &mut Visibility)>,
    mut log: ResMut<HintLog>,
) {
    if rows.is_empty() {
        for place in 0..PLACES { commands.spawn(row(place)); }
        return;
    }
    let mut wanted: [Option<(Hint, Vec2)>; PLACES] = Default::default();
    let update = connor.as_ref().map_or(0, |c| c.updates);
    let size = window.single().map_or(0.0, |w| (w.height() * SIZE).clamp(SIZE_LIMITS[0], SIZE_LIMITS[1]));
    if let (true, Some(gui), Some(connor), Some(doors)) = (pad.is_some_and(|p| p.active && p.inventory.is_none() && modern.visible), gui, connor, doors) {
        let w = &doors.active.world;
        let free = gui.allows_fps_lock() && !connor.hands_off && !matches!(connor.walker.mode, Mode::Dying | Mode::Dead) && w.conversation.is_none();
        if free && !w.connor_roping && connor.rock.is_none() {
            let target = match &modern.target { CrosshairTarget::InReach(name) => Some(name.as_str()), _ => None };
            let centre = camera.single().ok().and_then(|c| c.logical_viewport_rect()).map(|r| r.center());
            if let Some(centre) = centre {
                let from = centre / scale.0 + Vec2::new(18.0, 12.0);
                for (k, hint) in hints::at_crosshair(&doors.active, target).into_iter().take(HEALING).enumerate() {
                    wanted[k] = Some((hint, from + Vec2::new(0.0, k as f32 * size * LINE)));
                }
            }
        }
        // Captions stand where the slots' hint does.
        let caption = speech.is_some_and(|s| s.caption.is_some());
        if let (true, false, Some([x, top])) = (free, caption, gui.pad_marks[0].map(|[l,t,r,_]| [(l+r)/2.0,t])) {
            wanted[HEALING] = Some((hints::healing(), Vec2::new(x - size * (0.5 + MARGIN), top - size * LINE)));
        }
    }
    for (entity, mut row, mut node, mut visible) in &mut rows {
        let want = wanted[row.place].take();
        let line = want.as_ref().map(|(h, at)| format!("{} \"{}\" ({:?}) at ({:.0}, {:.0})", h.button.name(), h.label, h.tone, at.x, at.y));
        if log.last[row.place] != line {
            let what = ["crosshair 1", "crosshair 2", "healing"][row.place];
            if let Some(file) = &mut log.log { file.detail(format!("connor update {update}: {what}: {}", line.as_deref().unwrap_or("none"))); }
            log.last[row.place] = line;
        }
        visible.set_if_neq(if want.is_some() { Visibility::Inherited } else { Visibility::Hidden });
        let Some((hint, at)) = want else { continue };
        let (left, top) = (Val::Px(at.x.round()), Val::Px(at.y.round()));
        if node.left != left || node.top != top { (node.left, node.top) = (left, top); }
        if row.shown.as_ref() != Some(&(hint.clone(), size)) {
            commands.entity(entity).despawn_children().with_children(|p| fill(p, &hint, size));
            row.shown = Some((hint, size));
        }
    }
}

fn row(place: usize) -> impl Bundle {
    (
        Node { position_type: PositionType::Absolute, align_items: AlignItems::Center, border_radius: BorderRadius::all(Val::Px(6.0)), ..default() },
        BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.55)),
        Visibility::Hidden,
        HintRow { place, shown: None },
        Pickable::IGNORE, ZIndex(98),
    )
}

fn text(p: &mut ChildSpawnerCommands, words: &str, size: f32, color: Color) {
    p.spawn((
        Text::new(words), TextFont { font_size: FontSize::Px(size), ..default() }, TextColor(color),
        TextLayout::no_wrap(),
        Node { margin: UiRect::horizontal(Val::Px(size * 0.35)), ..default() },
    ));
}

fn fill(p: &mut ChildSpawnerCommands, hint: &Hint, size: f32) {
    let color = match hint.tone {
        Tone::Ready => Color::WHITE,
        Tone::Waiting => Color::srgb(0.62, 0.62, 0.62),
    };
    button(p, hint.button, size);
    if !hint.label.is_empty() { text(p, &hint.label, size * 0.66, color); }
}

/// The button as on an Xbox controller, drawn from plain shapes.
fn button(p: &mut ChildSpawnerCommands, button: Button, size: f32) {
    let dark = Color::srgb(0.12, 0.12, 0.13);
    let (letter, color) = match button {
        Button::A => ("A", Color::srgb(0.42, 0.78, 0.29)),
        Button::B => ("B", Color::srgb(0.92, 0.30, 0.27)),
        Button::X => ("X", Color::srgb(0.30, 0.62, 0.95)),
        Button::Y => ("Y", Color::srgb(0.96, 0.78, 0.20)),
        Button::Lb => ("LB", Color::WHITE),
        Button::Rb => ("RB", Color::WHITE),
        Button::Lt => ("LT", Color::WHITE),
        Button::Rt => ("RT", Color::WHITE),
        Button::L3 => ("L3", Color::WHITE),
        Button::R3 => ("R3", Color::WHITE),
        Button::View => ("View", Color::WHITE),
        Button::Start => ("Menu", Color::WHITE),
        Button::Up | Button::Down | Button::Left | Button::Right => return d_pad(p, button, size),
    };
    let round = letter.len() == 1;
    p.spawn((
        Node {
            width: if round { Val::Px(size) } else { Val::Auto }, height: Val::Px(size), min_width: Val::Px(size),
            border: UiRect::all(Val::Px((size * 0.09).max(1.0))),
            border_radius: if round { BorderRadius::MAX } else { BorderRadius::all(Val::Px(size * 0.25)) },
            padding: if round { UiRect::ZERO } else { UiRect::horizontal(Val::Px(size * 0.2)) },
            margin: UiRect::all(Val::Px(size * MARGIN)),
            align_items: AlignItems::Center, justify_content: JustifyContent::Center,
            ..default()
        },
        BackgroundColor(dark), BorderColor::all(color),
    )).with_children(|p| {
        p.spawn((Text::new(letter), TextFont { font_size: FontSize::Px(size * 0.62), ..default() }, TextColor(color), TextLayout::no_wrap()));
    });
}

/// A cross with the pressed arm lit.
fn d_pad(p: &mut ChildSpawnerCommands, arm: Button, size: f32) {
    let third = size / 3.0;
    let part = move |left: f32, top: f32, width: f32, height: f32| Node {
        position_type: PositionType::Absolute, left: Val::Px(left), top: Val::Px(top), width: Val::Px(width), height: Val::Px(height),
        border_radius: BorderRadius::all(Val::Px(size * 0.06)), ..default()
    };
    let grey = Color::srgb(0.42, 0.42, 0.45);
    let (left, top) = match arm {
        Button::Up => (third, 0.0),
        Button::Left => (0.0, third),
        Button::Right => (2.0 * third, third),
        _ => (third, 2.0 * third),
    };
    p.spawn(Node { width: Val::Px(size), height: Val::Px(size), margin: UiRect::all(Val::Px(size * MARGIN)), ..default() }).with_children(|p| {
        p.spawn((part(third, 0.0, third, size), BackgroundColor(grey)));
        p.spawn((part(0.0, third, size, third), BackgroundColor(grey)));
        p.spawn((part(left, top, third, third), BackgroundColor(Color::WHITE)));
    });
}

#[derive(Component)]
pub struct SlotMark(usize);

/// The selected item gets a gold border. Darken the other filled healing slots.
pub fn slots(mut commands: Commands, gui: Option<Res<Gui>>,
    mut marks: Query<(&SlotMark, &mut Node, &mut Visibility)>) {
    if marks.is_empty() {
        for i in 0..9 {
            commands.spawn((
                SlotMark(i), ZIndex(89), Pickable::IGNORE, Visibility::Hidden,
                Node { position_type: PositionType::Absolute,
                    border: UiRect::all(Val::Px(if i == 0 { 2.0 } else { 0.0 })), ..default() },
                BorderColor::all(Color::srgb(1.0, 0.82, 0.25)),
                BackgroundColor(if i == 0 { Color::NONE } else { Color::srgba(0.0,0.0,0.0,0.38) }),
            ));
        }
    }
    for (mark, mut node, mut vis) in &mut marks {
        let rect = gui.as_ref().and_then(|g| g.pad_marks[mark.0]);
        vis.set_if_neq(if rect.is_some() { Visibility::Inherited } else { Visibility::Hidden });
        if let Some([l,t,r,b]) = rect {
            node.left = Val::Px(l);
            node.top = Val::Px(t);
            node.width = Val::Px(r-l);
            node.height = Val::Px(b-t);
        }
    }
}
