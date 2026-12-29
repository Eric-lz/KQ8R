//! The Modern third-person camera and its crosshair (M7 Step 4, ours;
//! docs/DESIGN.md). The original camera (`game_camera`) keeps running at 15
//! updates per second; this replaces what is drawn, every frame, and hands
//! its view back so scripts, cutscenes and saves start from it.

use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::prelude::*;
use bevy::window::{CursorIcon, CustomCursor, PrimaryWindow};
use kq8_core::camera::{view_direction, wrap};
use kq8_core::modern_camera::{Pose, Rig};

use crate::connor_view::ConnorSim;
use crate::door_view::{CrosshairTarget, DoorSim};
use crate::game_camera::{view_blockers, CameraChoice, GameCam};
use crate::gui_view::Gui;
use crate::log::Log;
use crate::terrain_view::{Buildings, GroundLookup, ObjectColliders, ViewBlockerSet};
use crate::to_bevy;

/// Seconds to glide from another camera's view to this one.
const BLEND_SECONDS: f32 = 0.35;
/// Another camera's heading this close to the last one here is the same view.
const SAME_VIEW: f32 = 0.3;
/// The crosshair looks for a target this often (seconds).
const TARGET_EVERY: f32 = 1.0 / 15.0;
/// At 100% Camera Sensitivity the view turns this much faster than
/// [`kq8_core::modern_camera::LOOK_PER_WINDOW`].
const LOOK_GAIN: f32 = 1.25;

/// What the rest of the viewer needs to know; kept on [`GameCam`].
#[derive(Debug, Clone, Copy, Default)]
pub struct Link {
    /// The player's 3rd-person camera is Modern.
    pub chosen: bool,
    /// It draws the view now.
    pub driving: bool,
    /// The player asked for the pointer (the bars' key or the middle button).
    pub pointer_free: bool,
    /// The view's heading.
    pub yaw: f32,
    /// Clicks start this far along the view line, past what stands between
    /// the camera and Connor.
    pub pick_start: f32,
    /// A save was just loaded: its view is a cut, taken over exactly.
    pub restored: bool,
}

#[derive(Resource)]
pub struct ModernCamera {
    rig: Rig,
    /// The mouse turned the view last frame.
    captured: bool,
    pose: Option<Pose>,
    blend: Option<(Transform, f32)>,
    /// A world just came in: its first view is a cut, not a glide.
    arriving: bool,
    /// Script shake, as (tilt, heading).
    shake: [f32; 2],
    shake_drawn: [f32; 2],
    target: CrosshairTarget,
    since_target: f32,
    since_log: f32,
    log: Option<Log>,
}

impl Default for ModernCamera {
    fn default() -> Self {
        ModernCamera {
            rig: Rig::default(),
            captured: false,
            pose: None,
            blend: None,
            arriving: true,
            shake: [0.0; 2],
            shake_drawn: [0.0; 2],
            target: CrosshairTarget::Nothing,
            since_target: 0.0,
            since_log: 0.0,
            log: Log::create("modern-camera").ok(),
        }
    }
}

impl ModernCamera {
    fn note(&mut self, line: String) {
        if let Some(log) = &mut self.log {
            log.detail(line);
        }
    }
}

/// Before the other camera input: who draws, and turning.
#[allow(clippy::too_many_arguments)]
pub fn input(
    mut modern: ResMut<ModernCamera>,
    game: Option<ResMut<GameCam>>,
    connor: Option<Res<ConnorSim>>,
    gui: Option<Res<Gui>>,
    choice: Res<CameraChoice>,
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    (motion, scroll): (Res<AccumulatedMouseMotion>, Res<AccumulatedMouseScroll>),
    map_drag: Res<crate::gui_view::MapDrag>,
    window: Query<&Window, With<PrimaryWindow>>,
    camera: Query<&Transform, With<Camera3d>>,
    (change, mut seen): (Res<crate::world_build::WorldChange>, Local<u64>),
) {
    let m = &mut *modern;
    m.arriving |= crate::world_build::new_world(&change, &mut seen);
    let (Some(mut game), Some(connor)) = (game, connor) else { return };
    m.arriving |= std::mem::take(&mut game.modern.restored);
    let was = game.modern.driving && !m.arriving;
    let driving = choice.game && game.free_for_modern();
    if driving && !was {
        let (_, mut tilt, mut heading) = game.drawn();
        let arriving = std::mem::take(&mut m.arriving);
        if !arriving {
            // The original camera aims at Connor himself, not past his
            // shoulder: taking its angles each time would add up.
            tilt = m.rig.tilt;
            if wrap(heading - m.rig.yaw).abs() < SAME_VIEW {
                heading = m.rig.yaw;
            }
        }
        m.rig.take_over(heading, tilt);
        m.pose = None;
        m.blend = camera.single().ok().filter(|_| !arriving).map(|t| (*t, 0.0));
        m.note(format!("connor update {}: the Modern camera takes over, heading {heading:.3}{}", connor.updates, if arriving { " (new world or loaded game)" } else { "" }));
    } else if was && !driving {
        m.note(format!("connor update {}: another camera draws (a script, another view or the setting)", connor.updates));
    }
    game.modern.driving = driving;
    if !driving {
        m.captured = false;
        return;
    }

    if let Some(gui) = &gui {
        // Runs after the bars took their key.
        if gui.bar_key_pressed(&keys) {
            game.modern.pointer_free = gui.panels.bottom_shown();
        }
    }
    if buttons.just_pressed(MouseButton::Middle) {
        game.modern.pointer_free = !game.modern.pointer_free;
    }
    // The pointer's lock is `gui_view::pointer_draw`'s, shared with first person.
    let captured = game.is_fps_locked() && !game.modern.pointer_free;
    let taken = captured && !m.captured;
    if captured != m.captured {
        m.captured = captured;
        m.note(format!("connor update {}: the mouse {}", connor.updates, if captured { "turns the view (crosshair)" } else { "moves the pointer" }));
    }
    if !connor.hands_off {
        let dragging = game.modern.pointer_free && buttons.pressed(MouseButton::Right) && map_drag.0.is_none();
        // The movement that arrives as the mouse is taken is the pointer's jump.
        if (captured && !taken) || dragging {
            if let Ok(w) = window.single() {
                let gain = LOOK_GAIN * game.look_sensitivity() as f32 / 100.0;
                let share = motion.delta / w.height().max(1.0) * gain;
                m.rig.look(share.x, share.y);
            }
        }
        let notches = match scroll.unit {
            MouseScrollUnit::Line => scroll.delta.y,
            MouseScrollUnit::Pixel => scroll.delta.y / 48.0,
        };
        if notches != 0.0 && map_drag.0.is_none() && gui.as_ref().is_none_or(|g| g.allows_fps_lock()) {
            m.rig.zoom_by(notches.clamp(-5.0, 5.0));
            m.note(format!("connor update {}: the wheel zooms by {notches}, distance asked {:.0}", connor.updates, m.rig.zoom));
        }
        if game.centre_pressed(&keys) {
            m.rig.centre_behind(connor.walker.heading);
        }
    }
    game.modern.yaw = m.rig.yaw;
}

/// Right after the original camera's update: put it where this one is.
pub fn hand_over(mut modern: ResMut<ModernCamera>, game: Option<ResMut<GameCam>>) {
    let Some(mut game) = game.filter(|g| g.modern.driving) else { return };
    let Some(p) = modern.pose.clone() else { return };
    if let Some(shake) = game.adopt(p.eye, p.tilt, p.heading) {
        modern.shake = shake;
    }
}

/// After the original camera's drawing: the Modern view, and what the
/// crosshair points at.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    mut modern: ResMut<ModernCamera>,
    game: Option<ResMut<GameCam>>,
    connor: Option<Res<ConnorSim>>,
    doors: Option<Res<DoorSim>>,
    lookup: Option<Res<GroundLookup>>,
    (buildings, blockers, objects): (Option<Res<Buildings>>, Option<Res<ViewBlockerSet>>, Option<Res<ObjectColliders>>),
    keys: Res<ButtonInput<KeyCode>>,
    (time, fixed): (Res<Time>, Res<Time<Fixed>>),
    mut camera: Query<&mut Transform, With<Camera3d>>,
) {
    let m = &mut *modern;
    let (Some(mut game), Some(connor), Some(lookup)) = (game, connor, lookup) else { return };
    if !game.modern.driving {
        return;
    }
    let Ok(mut transform) = camera.single_mut() else { return };
    let dt = time.delta_secs();
    let base = connor.drawn_position(fixed.overstep_fraction());
    let view = view_blockers(&lookup.0, buildings.as_deref(), blockers.as_deref(), doors.as_deref());
    let pose = m.rig.place(base, game.farthest(), dt, &view);
    game.modern.yaw = pose.heading;
    game.modern.pick_start = pose.pick_start;
    // The shake arrives 15 times a second; smooth the steps.
    let t = 1.0 - (-30.0 * dt).exp();
    for k in 0..2 {
        m.shake_drawn[k] += (m.shake[k] - m.shake_drawn[k]) * t;
    }
    let dir = view_direction(pose.tilt + m.shake_drawn[0], pose.heading + m.shake_drawn[1]);
    let eye = Vec3::from(to_bevy(pose.eye, [0.0; 3]));
    let ahead = Vec3::from(to_bevy(dir, [0.0; 3]));
    let mut now = Transform::from_translation(eye).looking_to(ahead, Vec3::Y);
    if let Some((from, spent)) = m.blend.take() {
        let spent = spent + dt;
        if spent < BLEND_SECONDS {
            let x = spent / BLEND_SECONDS;
            let x = x * x * (3.0 - 2.0 * x);
            now.translation = from.translation.lerp(now.translation, x);
            now.rotation = from.rotation.slerp(now.rotation, x);
            m.blend = Some((from, spent));
        }
    }
    *transform = now;

    m.since_target += dt;
    if m.since_target >= TARGET_EVERY {
        m.since_target = 0.0;
        let target = match &doors {
            Some(doors) if !game.modern.pointer_free => {
                let origin = std::array::from_fn(|k| pose.eye[k] + dir[k] * pose.pick_start);
                let ctrl = keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]);
                doors.crosshair_target(origin, dir, &connor, ctrl, objects.as_deref().map_or(&[][..], |o| &o.0[..]), buildings.as_deref().map_or(&[][..], |b| &b.0[..]))
            }
            _ => CrosshairTarget::Nothing,
        };
        if target != m.target {
            m.note(format!("connor update {}: crosshair {:?} -> {target:?}", connor.updates, m.target));
            m.target = target;
        }
    }
    m.since_log += dt;
    if m.since_log >= 1.0 {
        m.since_log = 0.0;
        let ground = lookup.0.height_at(pose.eye[0], pose.eye[1]).map_or("none".into(), |g| format!("{:.0}", pose.eye[2] - g.height));
        let inside = view.inside_building(pose.eye).unwrap_or_else(|| "-".into());
        m.note(format!(
            "connor update {}: eye ({:.0}, {:.0}, {:.0}), {ground} above ground, heading {:.3}, tilt {:.3}, distance {:.0}, blocked by {}, inside {inside}; Connor at ({:.0}, {:.0}), heading off view {:.3}, captured {}",
            connor.updates,
            pose.eye[0],
            pose.eye[1],
            pose.eye[2],
            pose.heading,
            pose.tilt,
            pose.distance,
            pose.blocked.as_deref().unwrap_or("-"),
            base[0],
            base[1],
            wrap(connor.walker.heading - pose.heading - std::f32::consts::PI),
            m.captured
        ));
    }
    m.pose = Some(pose);
}

/// The crosshair's parts.
#[derive(Component, Clone, Copy, PartialEq)]
pub enum Mark {
    Dot,
    Ring,
    Held,
}

const DOT: f32 = 4.0;
const RING: f32 = 24.0;
const HELD: f32 = 32.0;

pub fn setup(mut commands: Commands) {
    let node = |size: f32, border: f32| Node {
        position_type: PositionType::Absolute,
        width: Val::Px(size),
        height: Val::Px(size),
        border: UiRect::all(Val::Px(border)),
        border_radius: BorderRadius::MAX,
        ..default()
    };
    let common = || (ZIndex(90), Pickable::IGNORE, Visibility::Hidden);
    commands.spawn((node(DOT, 0.0), BackgroundColor(Color::WHITE), common(), Mark::Dot));
    commands.spawn((node(RING, 2.0), BorderColor::all(Color::WHITE), common(), Mark::Ring));
    commands.spawn((Node { position_type: PositionType::Absolute, ..default() }, ImageNode::default(), common(), Mark::Held));
}

/// While the game does not run (menus, films, loading): no crosshair.
pub fn hide_crosshair(mut marks: Query<&mut Visibility, With<Mark>>) {
    for mut v in &mut marks {
        v.set_if_neq(Visibility::Hidden);
    }
}

pub fn draw_crosshair(
    modern: Res<ModernCamera>,
    game: Option<Res<GameCam>>,
    gui: Option<Res<Gui>>,
    camera: Query<&Camera, With<Camera3d>>,
    icon: Query<&CursorIcon, With<PrimaryWindow>>,
    images: Res<Assets<Image>>,
    mut marks: Query<(&Mark, &mut Node, &mut Visibility, &mut BackgroundColor, &mut BorderColor, Option<&mut ImageNode>)>,
) {
    let centre = camera.single().ok().and_then(|c| c.logical_viewport_rect()).map(|r| r.center());
    let shown = modern.captured && game.is_some_and(|g| g.modern.driving && g.is_fps_locked());
    let ring = match modern.target {
        CrosshairTarget::Nothing => None,
        CrosshairTarget::TooFar(_) => Some(Color::srgba(0.75, 0.75, 0.75, 0.6)),
        CrosshairTarget::InReach(_) => Some(Color::srgb(1.0, 0.82, 0.25)),
        CrosshairTarget::Enemy(_) => Some(Color::srgb(0.95, 0.2, 0.15)),
    };
    for (mark, mut node, mut visible, mut fill, mut border, image) in &mut marks {
        let (mut on, mut corner) = (shown, Vec2::ZERO);
        match mark {
            Mark::Dot => {
                corner = Vec2::splat(-DOT / 2.0);
                fill.set_if_neq(BackgroundColor(ring.unwrap_or(Color::srgba(1.0, 1.0, 1.0, 0.8))));
            }
            Mark::Ring => {
                corner = Vec2::splat(-RING / 2.0);
                on &= ring.is_some();
                if let Some(c) = ring {
                    border.set_if_neq(BorderColor::all(c));
                }
            }
            Mark::Held => {
                on &= gui.as_ref().is_some_and(|g| g.holds_item());
                let held = icon.single().ok().and_then(|i| match i {
                    CursorIcon::Custom(CustomCursor::Image(i)) => Some(i.handle.clone()),
                    _ => None,
                });
                if let (true, Some(handle), Some(mut image)) = (on, held, image) {
                    corner = Vec2::splat(RING / 2.0);
                    let size = images.get(&handle).map_or(Vec2::splat(HELD), |i| i.size_f32());
                    let size = size * (HELD / size.max_element().max(1.0));
                    (node.width, node.height) = (Val::Px(size.x), Val::Px(size.y));
                    if image.image != handle {
                        image.image = handle;
                    }
                } else {
                    on = false;
                }
            }
        }
        if let (true, Some(c)) = (on, centre) {
            let at = c + corner;
            if node.left != Val::Px(at.x) || node.top != Val::Px(at.y) {
                (node.left, node.top) = (Val::Px(at.x), Val::Px(at.y));
            }
        }
        visible.set_if_neq(if on && centre.is_some() { Visibility::Inherited } else { Visibility::Hidden });
    }
}
