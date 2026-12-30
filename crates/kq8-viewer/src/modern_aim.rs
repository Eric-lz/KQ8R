//! Center targeting and feedback adapted from ksavila/KQ8-REA 03bd0512.
use crate::gamepad_input::Pad;
use bevy::prelude::*;

#[derive(Default, Debug, PartialEq)]
pub enum CrosshairTarget {
    #[default]
    Nothing,
    TooFar(String),
    InReach(String),
    Enemy(String),
}

#[derive(Resource, Default)]
pub struct Preview {
    pub target: CrosshairTarget,
    pub visible: bool,
    pub sampled: Option<(u64, bool)>,
}

#[derive(Component)]
struct Mark(bool);
#[derive(Component)]
struct Hint;

pub fn install(app: &mut App) {
    app.init_resource::<Preview>()
        .add_systems(Startup, setup)
        .init_resource::<crate::button_hints::HintLog>()
        .add_systems(Update, (crate::button_hints::draw, draw).chain().after(crate::gui_view::pointer_draw))
        .add_systems(Update, crate::button_hints::slots.after(crate::gui_view::gui_draw));
}

fn setup(mut commands: Commands) {
    for (ring, size) in [(false, 4.0), (true, 24.0)] {
        commands.spawn((
            Mark(ring),
            Node {
                position_type: PositionType::Absolute,
                width: Val::Px(size),
                height: Val::Px(size),
                border: UiRect::all(Val::Px(if ring { 2.0 } else { 0.0 })),
                border_radius: BorderRadius::MAX,
                ..default()
            },
            BackgroundColor(Color::NONE),
            BorderColor::all(Color::WHITE),
            Pickable::IGNORE,
            ZIndex(94),
            Visibility::Hidden,
        ));
    }
    commands.spawn((
        Hint,
        Text::new(""),
        TextFont {
            font_size: FontSize::Px(15.0),
            ..default()
        },
        TextColor(Color::srgb(1.0, 0.89, 0.65)),
        Node {
            position_type: PositionType::Absolute,
            bottom: Val::Percent(16.0),
            left: Val::Percent(4.0),
            max_width: Val::Percent(92.0),
            padding: UiRect::axes(Val::Px(10.0), Val::Px(5.0)),
            ..default()
        },
        BackgroundColor(Color::srgba(0.03, 0.025, 0.02, 0.85)),
        Pickable::IGNORE,
        ZIndex(98),
        Visibility::Hidden,
    ));
}

fn draw(
    mut preview: ResMut<Preview>,
    pad: Res<Pad>,
    menu: Option<Res<crate::menu_view::MenuView>>,
    camera: Query<&Camera, With<Camera3d>>,
    ui_scale: Res<bevy::ui::UiScale>,
    gui: Option<Res<crate::gui_view::Gui>>,
    mut marks: Query<(
        &Mark,
        &mut Node,
        &mut Visibility,
        &mut BackgroundColor,
        &mut BorderColor,
    )>,
    mut hints: Query<(&mut Text, &mut Visibility), (With<Hint>, Without<Mark>)>,
) {
    let visible = std::mem::take(&mut preview.visible)
        && pad.inventory.is_none()
        && gui.as_deref().is_some_and(|g| g.allows_fps_lock());
    let center = camera
        .single()
        .ok()
        .and_then(|c| c.logical_viewport_rect())
        .map(|r| r.center() / ui_scale.0);
    let color = match &preview.target {
        CrosshairTarget::Nothing => None,
        CrosshairTarget::TooFar(_) => Some(Color::srgba(0.75, 0.75, 0.75, 0.65)),
        CrosshairTarget::InReach(_) => Some(Color::srgb(1.0, 0.82, 0.25)),
        CrosshairTarget::Enemy(_) => Some(Color::srgb(0.95, 0.2, 0.15)),
    };
    for (mark, mut node, mut vis, mut fill, mut border) in &mut marks {
        let show = visible && center.is_some() && (!mark.0 || color.is_some());
        vis.set_if_neq(if show { Visibility::Visible } else { Visibility::Hidden });
        if !show {
            continue;
        }
        let at = center.unwrap() - Vec2::splat(if mark.0 { 12.0 } else { 2.0 });
        node.left = Val::Px(at.x);
        node.top = Val::Px(at.y);
        if mark.0 {
            border.set_if_neq(BorderColor::all(color.unwrap()));
        } else {
            fill.set_if_neq(BackgroundColor(color.unwrap_or(Color::WHITE)));
        }
    }
    let prompt;
    let hint: &str = if !pad.hint.is_empty() {
        &pad.hint
    } else if visible && !pad.active && matches!(preview.target, CrosshairTarget::InReach(_)) {
        let key = menu.as_deref().map_or(69, |m| m.kq8r_settings.modern_keys[0]);
        prompt = format!("{}   Interact", kq8_core::submenus::bindable_key_info(key)
            .map_or_else(String::new, |(_,word)| word.to_uppercase()));
        &prompt
    } else {
        ""
    };
    for (mut text, mut vis) in &mut hints {
        vis.set_if_neq(if hint.is_empty() {
            Visibility::Hidden
        } else {
            Visibility::Visible
        });
        if text.0 != hint {
            text.0 = hint.to_owned();
        }
    }
}
