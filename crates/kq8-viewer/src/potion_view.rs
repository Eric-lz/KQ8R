//! What the potions show on Connor (M5 5g; `docs/behaviour/potions.md`).
//!
//! 5g-4, the shield's orbits (rule 20): while `INVITEM_Invulnerable`
//! runs, the shapes of `orbit1.kq`–`orbit3.kq` (each `invulnfx.kqs`,
//! see-through 165 of 256, no shadow; start angles 0, 2.09, −2.09)
//! circle Connor: centre his model part `body` lowered by 820 and raised
//! by `orbitZoffset`, at `orbitRadius`, turned by `orbitStepAngZ` every
//! update from `orbitStartAngZ`; removed when the shield ends. Their
//! places each update go to `items.log`. **The user's check
//! (2026-10-21):** three shields, their flat side facing out (each shape
//! turned its orbit angle + a quarter turn). **Ours:** without a `body`
//! part in the frame his feet are the centre.
//!
//! 5g-5, Connor's look (rules 25, 30): while Strength runs, every material
//! of his model drawn with his body skin (`con0.bmp`, the skin list's
//! entry for no bits) shows the Strength entry (`coniron.bmp`); his
//! normal skin comes back at the end. His face pictures are the face
//! list's set for his bits (helmet 1, temple armour 2, Clarity 4,
//! Strength 8: an item of that type applied); a missing combination
//! takes the entry with most of the wanted bits ("Do not reproduce" 3).
//! Not built: the first-person arms (`armconfx.bmp`, no first person
//! yet).
//!
//! H-1, the armour he wears: his body skin is the skin list's entry for
//! the bits of the armour applied to him (`ConnerSkinList`: item N is
//! bit 2^N, `con4.bmp` for gloves and boots, ...), as the face list's
//! (`potions.md` rules 25, 29 "his skin ... changes (armour ...)", 30);
//! a missing combination takes the entry with most of the bits ("Do not
//! reproduce" 3, ours for the skin list, Q184). Strength's entry wins
//! over any armour (rule 25), and also replaces an armour picture a
//! model carries itself (the temple armour's `con65.bmp`).
//!
//! 5g-7, `KQObject::dither` (rule 31: the keep wall "becomes
//! see-through"; the look: `objects.md` "Dithered objects", Q144): mode 1
//! keeps 1 texel in 4 of each texture (every 4th in a row, the next row
//! shifted by 2), mode 2 none removed; both with the colour key (black
//! texels not drawn) and full brightness, until `dither 0`.

use std::collections::BTreeMap;

use bevy::prelude::*;

use crate::connor_view::ConnorSim;
use crate::door_view::DoorSim;
use crate::item_view::Parts;
use crate::object_light::{see_through, ObjectMaterial};
use bevy::asset::AssetId;
use crate::terrain_view::bevy_transform_from;

// Use the skin actually found after the game's fallback rules.
#[cfg(feature = "path-tracing")]
pub(crate) fn metal_response(name: &str, skins: &kq8_data::characters::SkinList, invisible: bool) -> Vec2 {
    if invisible { return Vec2::ZERO; }
    if let Some(weapon) = crate::path_tracing::gear_pbr::weapon_metal_response(name) {
        return weapon;
    }
    if name.eq_ignore_ascii_case("coniron.bmp") {
        return Vec2::new(0.55, 0.);
    }
    let Some((_, bits)) = skins.entries.iter().find(|(skin, _)| skin.eq_ignore_ascii_case(name)) else {
        return Vec2::ZERO;
    };
    let has = |item| skins.bit_of(item).is_some_and(|bit| bits & bit != 0);
    if has("TempleArmor") {
        Vec2::new(0.45, 0.35)
    } else if has("Strength") {
        Vec2::new(0.55, 0.)
    } else if has("BronzePlate") {
        Vec2::new(0.12, 0.28)
    } else if has("PlateMail") || has("FullArmor") {
        Vec2::new(0.42, 0.)
    } else if has("ChainMailSuit") || has("ChainMailShirt") {
        Vec2::new(0.21, 0.)
    } else if has("Helmet") {
        Vec2::new(0.28, 0.)
    } else if has("ChainMailGloves") {
        Vec2::new(0.18, 0.)
    } else {
        Vec2::ZERO
    }
}

#[cfg(all(test, feature = "path-tracing"))]
#[test]
fn metal_response_follows_visible_gear() {
    let skins = kq8_data::characters::SkinList {
        items: ["LeatherArmor", "PlateMail", "ChainMailShirt"].map(|s| format!("INVITEM_{s}")).to_vec(),
        entries: vec![("hide".into(), 1), ("plate".into(), 2), ("mail".into(), 4)],
    };
    let steel = |name| metal_response(name, &skins, false).x;
    assert!(steel("ldysword.bmp") > steel("plate") && steel("plate") > steel("mail"));
    assert!(steel("mail") > 0.);
    assert!(steel("weapons4.bmp") > 0. && steel("shield.bmp") > 0.);
    for name in ["hide", "con0.bmp", "cf0.bmp", "fireswrd.bmp", "f_arrow.bmp"] {
        assert_eq!(steel(name), 0.);
    }
    assert_eq!(metal_response("plate", &skins, true), Vec2::ZERO);
}

// Stock con18 PlateMail scale-relief map (delegated to `gear_pbr::armor_pbr_pixels`).
#[cfg(feature = "path-tracing")]
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn plate_pixels(rgba: &[u8]) -> Vec<u8> {
    crate::path_tracing::gear_pbr::armor_pbr_pixels("con18.bmp", 256, 256, rgba, &Default::default())
        .unwrap_or_else(|| vec![0u8; 256 * 256 * 4])
}

/// What the potions change on Connor's model (5g-5, 5g-6).
pub struct ConnorLooks {
    /// Every material of his model: its texture file (lower case) and its
    /// own picture.
    materials: Vec<(Handle<ObjectMaterial>, String, Option<Handle<Image>>)>,
    body_skin: Option<String>,
    iron: Option<(String, Handle<Image>)>,
    /// H-1: the skin list and its armour pictures (lower case).
    skins: kq8_data::characters::SkinList,
    armour: BTreeMap<String, Handle<Image>>,
    #[cfg(feature = "path-tracing")]
    enhanced: bool,
    #[cfg(feature = "path-tracing")]
    upscaled: BTreeMap<String, Handle<Image>>,
    #[cfg(feature = "path-tracing")]
    pbr_maps: BTreeMap<String, Option<Handle<Image>>>,
    /// The skin list entry drawn for his body skin now (`None`: the body
    /// skin itself).
    skin: Option<String>,
    /// FP-3: first-person arm skin list (`ConnerFpSkinList`, `armcon*.bmp`).
    fp_skins: kq8_data::characters::SkinList,
    fp_body_skin: Option<String>,
    fp_iron: Option<(String, Handle<Image>)>,
    fp_armour: BTreeMap<String, Handle<Image>>,
    fp_skin: Option<String>,
    faces: kq8_data::characters::SkinList,
    face_sets: BTreeMap<String, Vec<Option<Handle<Image>>>>,
    /// The `I_` pictures of this world by his texture's name (5g-6).
    ghosts: BTreeMap<String, Handle<Image>>,
    /// The mesh copies made so far, by the picture they copy (5g-6).
    meshes: std::collections::HashMap<AssetId<Image>, Handle<Image>>,
    /// Shown now: the Strength skin, the face set, the Invisible look.
    iron_on: bool,
    /// The face set asked for last, and the one shown (a set with no
    /// pictures here leaves the last one shown).
    face: Option<String>,
    face_shown: Option<String>,
    invisible: bool,
    /// Materials were added (M6 6c-2): the next look step redoes them all.
    redo: bool,
    /// `makeTranslucent Connor` (characters.md rule 22): the opacity drawn
    /// now, and each material's alpha and blending at opacity 1.
    opacity_shown: f32,
    full: std::collections::HashMap<AssetId<ObjectMaterial>, (f32, AlphaMode)>,
}

impl ConnorLooks {
    #[cfg(feature = "path-tracing")]
    pub fn is_invisible(&self) -> bool {
        self.invisible
    }

    #[cfg(feature = "path-tracing")]
    fn upscaled_for(
        &mut self,
        name: &str,
        base: Option<Handle<Image>>,
        images: &mut Assets<Image>,
    ) -> Option<Handle<Image>> {
        if !self.enhanced {
            return base;
        }
        let key = name.to_ascii_lowercase();
        let is_body = crate::path_tracing::gear_pbr::is_connor_body_texture(&key);
        if !is_body {
            // Weapon textures are already upscaled 2× on load in `animation_materials`.
            return base;
        }
        if let Some(cached) = self.upscaled.get(&key) {
            return Some(cached.clone());
        }
        let Some(handle) = base else { return None };
        let Some(img) = images.get(&handle) else { return Some(handle) };
        let (w, h) = (img.width(), img.height());
        if w > 256 || h > 256 {
            self.upscaled.insert(key, handle.clone());
            return Some(handle);
        }
        let base_len = (w as usize) * (h as usize) * 4;
        let Some(rgba) = img.data.as_deref().and_then(|d| d.get(..base_len)) else {
            return Some(handle);
        };
        let (uw, uh, pixels) = crate::path_tracing::gear_pbr::upscale_4x(w, h, rgba);
        let up = images.add(crate::object_light::texture_image(
            uw,
            uh,
            pixels,
            bevy::image::ImageAddressMode::Repeat,
        ));
        self.upscaled.insert(key, up.clone());
        Some(up)
    }

    #[cfg(feature = "path-tracing")]
    fn pbr_map_for(
        &mut self,
        name: &str,
        base: Option<&Handle<Image>>,
        images: &mut Assets<Image>,
    ) -> Option<Handle<Image>> {
        if !self.enhanced {
            return None;
        }
        let key = name.to_ascii_lowercase();
        if let Some(cached) = self.pbr_maps.get(&key) {
            return cached.clone();
        }
        let generated = base.and_then(|handle| {
            let img = images.get(handle)?;
            let width = img.width();
            let height = img.height();
            let base_len = (width as usize) * (height as usize) * 4;
            let rgba = img.data.as_deref()?.get(..base_len)?;
            let pixels = if crate::path_tracing::gear_pbr::is_weapon_pbr(&key) {
                crate::path_tracing::gear_pbr::weapon_pbr_pixels(&key, width, height, rgba)
            } else {
                crate::path_tracing::gear_pbr::armor_pbr_pixels(&key, width, height, rgba, &self.skins)
            }?;
            let map = crate::object_light::linear_texture_image(
                width,
                height,
                pixels,
                bevy::image::ImageAddressMode::Repeat,
            );
            Some(images.add(map))
        });
        self.pbr_maps.insert(key, generated.clone());
        generated
    }

    pub fn new(l: crate::load::PotionLooks, materials: Vec<(Handle<ObjectMaterial>, String, Option<Handle<Image>>)>, images: &mut Assets<Image>, _enhanced: bool) -> Self {
        let mut image = |look: crate::load::Look| match look {
            crate::load::Look::Texture { width, height, rgba, .. } => Some(images.add(crate::object_light::texture_image(width, height, rgba, bevy::image::ImageAddressMode::Repeat))),
            _ => None,
        };
        let iron = l.iron.and_then(|(n, look)| Some((n.to_ascii_lowercase(), image(look)?)));
        let armour = l.armour.into_iter().filter_map(|(n, look)| Some((n, image(look)?))).collect();
        let fp_iron = l.fp_iron.and_then(|(n, look)| Some((n.to_ascii_lowercase(), image(look)?)));
        let fp_armour = l.fp_armour.into_iter().filter_map(|(n, look)| Some((n, image(look)?))).collect();
        let face_sets = l.face_sets.into_iter().map(|(n, set)| (n, set.into_iter().map(|s| s.and_then(&mut image)).collect())).collect();
        let ghosts = l.ghosts.into_iter().filter_map(|(n, look)| Some((n, image(look)?))).collect();
        ConnorLooks {
            materials,
            body_skin: l.body_skin.map(|s| s.to_ascii_lowercase()),
            iron,
            skins: l.skins,
            armour,
            #[cfg(feature = "path-tracing")]
            enhanced: _enhanced,
            #[cfg(feature = "path-tracing")]
            upscaled: Default::default(),
            #[cfg(feature = "path-tracing")]
            pbr_maps: Default::default(),
            skin: None,
            fp_skins: l.fp_skins,
            fp_body_skin: l.fp_body_skin.map(|s| s.to_ascii_lowercase()),
            fp_iron,
            fp_armour,
            fp_skin: None,
            faces: l.faces,
            face_sets,
            ghosts,
            meshes: Default::default(),
            iron_on: false,
            face: None,
            face_shown: None,
            invisible: false,
            redo: false,
            opacity_shown: 1.0,
            full: Default::default(),
        }
    }

    /// M6 6c-2: the materials of a weapon set loaded while playing, and the
    /// `I_` pictures of its textures; the next look step gives them the
    /// looks shown now (Strength, Invisible, the face set).
    pub fn add(&mut self, materials: Vec<(Handle<ObjectMaterial>, String, Option<Handle<Image>>)>, ghosts: Vec<(String, crate::load::Look)>, images: &mut Assets<Image>) {
        self.materials.extend(materials);
        for (n, look) in ghosts {
            if let crate::load::Look::Texture { width, height, rgba, .. } = look {
                self.ghosts.entry(n).or_insert_with(|| images.add(crate::object_light::texture_image(width, height, rgba, bevy::image::ImageAddressMode::Repeat)));
            }
        }
        self.redo = true;
    }

    /// Rule 29: a copy of `pic` with 3 of every 4 pixels see-through, one
    /// kept every 4 along a row, shifted by 2 on each next row (the
    /// pattern of the game's own `I_` pictures); made once per picture.
    fn mesh(&mut self, images: &mut Assets<Image>, pic: &Handle<Image>) -> Option<Handle<Image>> {
        if let Some(m) = self.meshes.get(&pic.id()) {
            return Some(m.clone());
        }
        let src = images.get(pic)?;
        let (w, h) = (src.width(), src.height());
        let base_len = (w as usize) * (h as usize) * 4;
        let mut rgba = src.data.as_deref()?.get(..base_len)?.to_vec();
        for y in 0..h {
            for x in 0..w {
                if (x + 2 * y) % 4 != 0 {
                    rgba[((y * w + x) * 4 + 3) as usize] = 0;
                }
            }
        }
        let m = images.add(crate::object_light::texture_image(w, h, rgba, bevy::image::ImageAddressMode::Repeat));
        self.meshes.insert(pic.id(), m.clone());
        Some(m)
    }
}

#[derive(Resource)]
pub struct OrbitDraw {
    /// Each orbit file's keys and its model.
    orbits: Vec<(kq8_data::characters::OrbitKeys, Parts)>,
    /// Each orbit drawn now and its angle (same order).
    drawn: Vec<(Entity, f32)>,
}

/// At load: the orbits' keys and their model (see-through by its file).
pub fn spawn_orbit(commands: &mut Commands, orbits: Vec<(kq8_data::characters::OrbitKeys, Option<usize>)>, built: &[Parts], materials: &mut Assets<ObjectMaterial>) {
    let orbits = orbits
        .into_iter()
        .map(|(k, slot)| {
            let opacity = if k.translucency >= 256.0 { 1.0 } else { (k.translucency / 255.0).clamp(0.0, 1.0) };
            let parts = slot.and_then(|s| built.get(s)).map(|p| p.iter().map(|(m, mat)| (m.clone(), see_through(materials, mat, opacity))).collect()).unwrap_or_default();
            (k, parts)
        })
        .collect();
    commands.insert_resource(OrbitDraw { orbits, drawn: Vec::new() });
}

/// Rule 20 (Q145 c): the shape faces along its offset with the angle + a
/// half turn (as a bolt flying from the shield toward Connor's centre).
/// With the angle from world +y this is the same turn as the user checked
/// on 2026-10-21 (the angle from +x + a quarter turn: the flat side out).
const ORBIT_FACING: f32 = std::f32::consts::PI;

/// Every update: the orbits appear with the shield, move, and go.
pub fn orbit_step(mut commands: Commands, sim: Option<ResMut<DoorSim>>, connor: Option<Res<ConnorSim>>, draw: Option<ResMut<OrbitDraw>>, mut transforms: Query<&mut Transform>) {
    let (Some(mut sim), Some(mut draw)) = (sim, draw) else { return };
    let draw = &mut *draw;
    let w = &mut sim.active.world;
    let shield = w.potions.iter().any(|r| r.effect == kq8_core::potions::Effect::Shield);
    let updates = w.updates;
    if !shield {
        if !draw.drawn.is_empty() {
            for (e, _) in draw.drawn.drain(..) {
                commands.entity(e).despawn();
            }
            w.item_log.push(format!("update {updates}: the shield's orbits are removed (potions.md rule 20)"));
        }
        return;
    }
    let Some(c) = connor else { return };
    let (body, how) = match c.part_now("body") {
        Some(p) => (p, "his part 'body'"),
        None => (c.mover.position, "no part 'body' in this frame: his feet"),
    };
    let first = draw.drawn.is_empty();
    let mut places = Vec::new();
    for (n, (k, parts)) in draw.orbits.iter().enumerate() {
        let angle = match draw.drawn.get(n) {
            Some((_, a)) => a + k.step_angle[2],
            None => k.start_angle[2],
        };
        let at = kq8_core::potions::orbit_place(body, k.radius, k.z_offset, angle);
        let t = bevy_transform_from(kq8_data::objects::rotation([0.0, 0.0, angle + ORBIT_FACING]), at);
        match draw.drawn.get_mut(n) {
            Some((e, a)) => {
                if let Ok(mut tr) = transforms.get_mut(*e) {
                    *tr = t;
                }
                *a = angle;
            }
            None => {
                let e = commands.spawn((t, Visibility::Inherited, crate::terrain_view::ObjectName(format!("orbit{}", n + 1)))).id();
                for (mesh, material) in parts {
                    let part = commands.spawn((Mesh3d(mesh.clone()), MeshMaterial3d(material.clone()))).id();
                    commands.entity(e).add_child(part);
                }
                draw.drawn.push((e, angle));
            }
        }
        places.push(format!("orbit{} ({:.0}, {:.0}, {:.0}) angle {angle:.2}", n + 1, at[0], at[1], at[2]));
    }
    if first {
        w.item_log.push(format!("update {updates}: the shield's orbits appear: {} (potions.md rule 20)", draw.orbits.len()));
    }
    w.item_log.push(format!("update {updates}: {}; centre {how} at ({:.0}, {:.0}, {:.0}) - 820 + z offset; each turned its angle + a half turn (potions.md rule 20, Q145 c)", places.join(", "), body[0], body[1], body[2]));
}

/// Every update (5g-5, 5g-6): Connor's body skin, face set and the
/// Invisible look follow the potions; worked out again whenever one of
/// them changes (rule 29: the textures are converted again when his skin
/// or face changes). Each change in `connor.log` and `items.log`.
pub fn look_step(
    sim: Option<ResMut<DoorSim>>,
    connor: Option<ResMut<ConnorSim>>,
    mut materials: ResMut<Assets<ObjectMaterial>>,
    mut images: ResMut<Assets<Image>>,
    #[cfg(feature = "path-tracing")] tuning: Option<Res<crate::path_tracing::plate::PlateTuning>>,
) {
    let (Some(mut sim), Some(mut c)) = (sim, connor) else { return };
    let c = &mut *c;
    let w = &mut sim.active.world;
    let updates = w.updates;
    // A file edit only changes material uniforms. Leave potion and skin
    // state alone, including during a save reload or a weapon switch.
    #[cfg(feature = "path-tracing")]
    if let Some(settings) = tuning.as_ref().filter(|t| t.is_changed()) {
        for (handle, _, _) in &c.looks.materials {
            if materials.get(handle).is_some_and(|m| m.plate_map.is_some()) {
                materials.get_mut(handle).unwrap().settings.plate_tuning = settings.0;
            }
        }
    }
    let strength = w.potions.iter().any(|r| r.effect == kq8_core::potions::Effect::Strength);
    let invisible = w.connor_invisible();
    let bits = kq8_core::potions::list_bits(w, &c.looks.faces.items);
    let wanted = c.looks.faces.best(bits).map(str::to_ascii_lowercase);
    // H-1: the body skin for the armour applied (Strength's bit left out:
    // its entry wins over any armour, rule 25).
    let strength_bit = c.looks.skins.bit_of("INVITEM_Strength").unwrap_or(0);
    let skin_bits = kq8_core::potions::list_bits(w, &c.looks.skins.items) & !strength_bit;
    let skin = if strength {
        c.looks.iron.as_ref().map(|(n, _)| n.clone())
    } else {
        c.looks.skins.best(skin_bits).map(str::to_ascii_lowercase)
    }
    .filter(|s| c.looks.body_skin.as_ref() != Some(s));
    // FP-3: first-person arm skin list (`ConnerFpSkinList`, `armcon*.bmp`).
    let fp_strength_bit = c.looks.fp_skins.bit_of("INVITEM_Strength").unwrap_or(0);
    let fp_skin_bits = kq8_core::potions::list_bits(w, &c.looks.fp_skins.items) & !fp_strength_bit;
    let fp_skin = if strength {
        c.looks.fp_iron.as_ref().map(|(n, _)| n.clone())
    } else {
        c.looks.fp_skins.best(fp_skin_bits).map(str::to_ascii_lowercase)
    }
    .filter(|s| c.looks.fp_body_skin.as_ref() != Some(s));
    if strength == c.looks.iron_on && wanted == c.looks.face && invisible == c.looks.invisible && skin == c.looks.skin && fp_skin == c.looks.fp_skin && !c.looks.redo {
        return;
    }
    c.looks.redo = false;
    let mut lines = Vec::new();
    if strength != c.looks.iron_on {
        lines.push(match (&c.looks.body_skin, &c.looks.iron) {
            (Some(skin), Some((iron, _))) if strength => format!("strength: his skin {skin} drawn as {iron} (potions.md rule 25)"),
            (Some(skin), Some(_)) => format!("strength over: his skin {skin} back (potions.md rule 25)"),
            _ => "strength: no body skin or Strength skin known; his skin unchanged".to_string(),
        });
    }
    if skin != c.looks.skin && !strength {
        let found = skin.as_ref().is_none_or(|s| c.looks.armour.contains_key(s));
        lines.push(format!(
            "skin list bits {skin_bits}: body skin drawn as {}{} (H-1)",
            skin.as_deref().or(c.looks.body_skin.as_deref()).unwrap_or("?"),
            if found { "" } else { ", not in this world: his own skin kept" }
        ));
    }
    if fp_skin != c.looks.fp_skin && !strength {
        let found = fp_skin.as_ref().is_none_or(|s| c.looks.fp_armour.contains_key(s));
        lines.push(format!(
            "fp skin list bits {fp_skin_bits}: arm skin drawn as {}{} (FP-3)",
            fp_skin.as_deref().or(c.looks.fp_body_skin.as_deref()).unwrap_or("?"),
            if found { "" } else { ", not in this world: his own arm skin kept" }
        ));
    }
    if invisible != c.looks.invisible {
        let what = if invisible { "I_ pictures where this world has them, else mesh copies; the holes cut out" } else { "his own pictures back" };
        lines.push(format!("invisible {}: {what} (potions.md rule 29)", if invisible { "on" } else { "off" }));
    }
    // Rule 29: every material, from its picture as it would be shown.
    let (mut ghosted, mut meshed, mut plain) = (0, 0, 0);
    let list = c.looks.materials.clone();
    for (h, texture, own) in &list {
        if c.face.contains(h) {
            continue;
        }
        let body = c.looks.body_skin.as_ref() == Some(texture);
        let fp_body = c.looks.fp_body_skin.as_ref() == Some(texture);
        let (name, base) = match (&c.looks.iron, &skin, &c.looks.fp_iron, &fp_skin) {
            (_, _, Some((fp_iron, img)), _) if strength && (fp_body || c.looks.fp_armour.contains_key(texture)) => (fp_iron.clone(), Some(img.clone())),
            (_, _, _, Some(s)) if fp_body && c.looks.fp_armour.contains_key(s) => (s.clone(), c.looks.fp_armour.get(s).cloned()),
            (Some((iron, img)), _, _, _) if strength && (body || c.looks.armour.contains_key(texture)) => (iron.clone(), Some(img.clone())),
            (_, Some(s), _, _) if body && c.looks.armour.contains_key(s) => (s.clone(), c.looks.armour.get(s).cloned()),
            _ => (texture.clone(), own.clone()),
        };
        #[cfg(feature = "path-tracing")]
        let shown_base = if !invisible {
            c.looks.upscaled_for(&name, base.clone(), &mut images)
        } else {
            base.clone()
        };
        #[cfg(not(feature = "path-tracing"))]
        let shown_base = base.clone();
        let pic = if !invisible {
            plain += 1;
            shown_base.clone()
        } else if let Some(g) = c.looks.ghosts.get(&name) {
            ghosted += 1;
            Some(g.clone())
        } else {
            meshed += 1;
            base.clone().and_then(|b| c.looks.mesh(&mut images, &b))
        };
        #[cfg(feature = "path-tracing")]
        let pbr_map = if !invisible {
            c.looks.pbr_map_for(&name, shown_base.as_ref(), &mut images)
        } else {
            None
        };
        if let Some(mut m) = materials.get_mut(h) {
            m.texture = pic;
            m.settings.cutout = u32::from(invisible);
            #[cfg(feature = "path-tracing")]
            {
                m.settings.metal = if c.looks.enhanced { metal_response(&name, &c.looks.skins, invisible) } else { Vec2::ZERO };
                if let Some(settings) = &tuning { m.settings.plate_tuning = settings.0; }
                m.plate_map = pbr_map;
            }
        }
    }
    lines.push(if invisible { format!("{ghosted} materials with an I_ picture, {meshed} with a mesh copy") } else { format!("{plain} materials with their plain pictures") });
    // Rule 30: the face set (a mesh of it while Invisible runs).
    let found = wanted.as_ref().and_then(|f| c.looks.face_sets.get(f).filter(|s| s.iter().any(Option::is_some)).cloned());
    match &found {
        Some(_) => lines.push(format!("face list bits {bits}: face set {} (potions.md rule 30)", wanted.as_deref().unwrap_or("?"))),
        None => lines.push(format!("face list bits {bits}: face set {wanted:?} has no pictures in this world; the set stays (potions.md rule 30)")),
    }
    if found.is_some() {
        c.looks.face_shown = wanted.clone();
    }
    c.looks.face = wanted;
    let set = found.or_else(|| c.looks.face_shown.as_ref().and_then(|f| c.looks.face_sets.get(f).cloned()));
    if let Some(set) = set {
        c.lip_images = if invisible { set.iter().map(|p| p.as_ref().and_then(|p| c.looks.mesh(&mut images, p))).collect() } else { set };
    }
    let mouth = if c.mouth > 7 { 0 } else { c.mouth as usize };
    let img = c.lip_images.get(mouth).cloned().flatten();
    for h in &c.face {
        if let Some(mut m) = materials.get_mut(h) {
            if img.is_some() {
                m.texture = img.clone();
            }
            m.settings.cutout = u32::from(invisible);
        }
    }
    c.looks.iron_on = strength;
    c.looks.skin = skin;
    c.looks.fp_skin = fp_skin;
    c.looks.invisible = invisible;
    let line = format!("{}; mouth {mouth} shown", lines.join("; "));
    c.log.detail(format!("connor update {}: {line}", c.updates));
    w.item_log.push(format!("update {updates}: {line}"));
}

/// Every update: `makeTranslucent Connor <n>` (`characters.md` rule 22):
/// every material of his model at n / 255, at once (`objects.md`
/// "See-through objects" rule 2), as for characters. Dead City's Shadow
/// fight (`ShadBat.cs`) uses it: the Shadow is part of his model there.
/// Materials added later (a weapon set) get it on the next change.
pub fn translucent_step(sim: Option<Res<DoorSim>>, connor: Option<ResMut<ConnorSim>>, mut materials: ResMut<Assets<ObjectMaterial>>) {
    let (Some(sim), Some(mut c)) = (sim, connor) else { return };
    let Some(n) = sim.active.world.connor_translucency else { return };
    let opacity = if n >= 256.0 { 1.0 } else { (n / 255.0).clamp(0.0, 1.0) };
    let c = &mut *c;
    let added = c.looks.materials.iter().any(|(h, _, _)| !c.looks.full.contains_key(&h.id()));
    if opacity == c.looks.opacity_shown && !added {
        return;
    }
    let mut changed = 0;
    for (h, _, _) in &c.looks.materials {
        let Some(mut m) = materials.get_mut(h) else { continue };
        let (alpha, mode) = *c.looks.full.entry(h.id()).or_insert((m.settings.base_colour.w, m.alpha_mode));
        m.settings.base_colour.w = alpha * opacity;
        m.alpha_mode = if opacity < 1.0 { AlphaMode::Blend } else { mode };
        changed += 1;
    }
    c.log.detail(format!("connor update {}: makeTranslucent {n}: opacity {:.3} -> {opacity:.3} on {changed} material(s) (characters.md rule 22)", c.updates, c.looks.opacity_shown));
    c.looks.opacity_shown = opacity;
}

/// The name of a door's, chest's or scripted object's body, for `dither`
/// only (Q144).
#[derive(Component)]
pub struct DitherName(pub String);

/// The parts drawn dithered now, with their own material, mode and the
/// material put on (5g-7), and the textures made for it, by source texture
/// and mode.
#[derive(Default)]
pub struct Dithered {
    names: BTreeMap<String, u8>,
    parts: BTreeMap<Entity, (Handle<ObjectMaterial>, u8, Handle<ObjectMaterial>)>,
    textures: BTreeMap<(AssetId<Image>, u8), Handle<Image>>,
    made: BTreeMap<(AssetId<ObjectMaterial>, u8), Handle<ObjectMaterial>>,
    /// Parts dithered again after their drawing put their own material
    /// back at a new frame (rule 8), since the last log line: counted, not
    /// logged one by one (a looping object does it every frame).
    again: u64,
}

/// `objects.md` "Dithered objects" rules 3-4 (Q144): texel (x, y) is not
/// drawn in `mode` 1 unless x + 2 × (y mod 2) is a multiple of 4 (about 1
/// in 4 kept, a screen-door laid on the texture); in both modes a pure
/// black texel is not drawn (the colour key).
pub fn dither_rgba(rgba: &mut [u8], width: usize, mode: u8) {
    for (k, t) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (k % width.max(1), k / width.max(1));
        let screen = mode == 1 && (x + 2 * (y % 2)) % 4 != 0;
        if screen || t[..3] == [0, 0, 0] {
            *t = [0, 0, 0, 0];
        }
    }
}

/// `own` drawn in dither `mode` (1 or 2): its texture rewritten (made once
/// per texture and mode), the colour key on (texels with no alpha cut
/// out) and full brightness.
fn dithered_material(materials: &mut Assets<ObjectMaterial>, images: &mut Assets<Image>, made: &mut BTreeMap<(AssetId<Image>, u8), Handle<Image>>, own: &Handle<ObjectMaterial>, mode: u8) -> Handle<ObjectMaterial> {
    let Some(mut m) = materials.get(own).cloned() else { return own.clone() };
    if let Some(tex) = m.texture.clone() {
        let key = (tex.id(), mode);
        let made_now = match made.get(&key) {
            Some(h) => Some(h.clone()),
            None => images.get(&tex).cloned().and_then(|mut image| {
                let width = image.texture_descriptor.size.width as usize;
                dither_rgba(image.data.as_mut()?, width, mode);
                let h = images.add(image);
                made.insert(key, h.clone());
                Some(h)
            }),
        };
        if let Some(h) = made_now {
            m.texture = Some(h);
        }
    }
    m.settings.cutout = 1;
    m.settings.lighting = 0;
    materials.add(m)
}

/// A drawn part for `dither_step`: its own name if any, its parent, its
/// material.
type DitherPart = (Entity, Option<&'static crate::terrain_view::ObjectName>, Option<&'static ChildOf>, &'static mut MeshMaterial3d<ObjectMaterial>);

/// Every drawn frame, after the drawing (5g-7): objects `KQObject::dither`ed
/// (or with `dithered=`) are drawn in their mode; `dither 0` brings their
/// own materials back. Rule 8: a chest's or animated object's drawing puts
/// a part's own material back at every new frame of a movement (the user's
/// look: the Wizard's chest lost its pattern while it opened), so the
/// parts whose material just changed are looked at again; all of them when
/// the dithered names change or a new world starts.
#[allow(clippy::too_many_arguments)]
pub fn dither_step(
    sim: Option<Res<DoorSim>>,
    mut parts: Query<DitherPart>,
    names: Query<(Option<&crate::terrain_view::ObjectName>, Option<&DitherName>, Option<&ChildOf>)>,
    mut materials: ResMut<Assets<ObjectMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut state: Local<Dithered>,
    shared: Res<crate::Shared>,
    (change, mut seen): (Res<crate::world_build::WorldChange>, Local<u64>),
) {
    // A new world's objects have their own materials (M6 6e-2).
    let mut all = false;
    if crate::world_build::new_world(&change, &mut seen) {
        *state = Dithered::default();
        all = true;
    }
    let Some(sim) = sim else { return };
    let wanted = &sim.active.world.dithered;
    all |= *wanted != state.names;
    // Nothing dithered and nothing to put back: nothing to look at (parts
    // that appear later, a chest shown by Reveal, are caught below).
    if wanted.is_empty() && state.parts.is_empty() {
        return;
    }
    let (mut on, mut off, mut again) = (0, 0, 0);
    let Dithered { parts: done, textures, made, .. } = &mut *state;
    for (e, own_name, parent, mut m) in &mut parts {
        if !all && !m.is_changed() {
            continue;
        }
        // The part's own name, else its body's: the parent (plain objects,
        // the old drawing) or the grandparent (the compact drawing's slots
        // under their root).
        let named = |e: Entity| names.get(e).ok().and_then(|(o, d, _)| o.map(|o| &o.0).or(d.map(|d| &d.0)));
        let up = |e: Entity| names.get(e).ok().and_then(|(_, _, c)| c.map(ChildOf::parent));
        let parent = parent.map(ChildOf::parent);
        let Some(name) = own_name.map(|o| &o.0).or_else(|| parent.and_then(named)).or_else(|| parent.and_then(up).and_then(named)) else { continue };
        // Mode 3 changes no materials (rule 1).
        let mode = wanted.get(&name.to_ascii_lowercase()).copied().filter(|&v| v == 1 || v == 2).unwrap_or(0);
        // Rule 8: a new movement may put the part's own material back (the
        // drawing swaps it): taken as its own, dithered again below.
        let redrawn = done.get(&e).is_some_and(|(_, _, put)| *put != m.0);
        if redrawn {
            done.remove(&e);
        }
        if done.get(&e).map_or(0, |(_, v, _)| *v) == mode {
            continue;
        }
        if let Some((own, ..)) = done.remove(&e) {
            m.0 = own;
            off += 1;
        }
        if mode != 0 {
            let own = m.0.clone();
            m.0 = made.entry((own.id(), mode)).or_insert_with(|| dithered_material(&mut materials, &mut images, textures, &own, mode)).clone();
            done.insert(e, (own, mode, m.0.clone()));
            if redrawn {
                again += 1;
            } else {
                on += 1;
            }
        }
    }
    state.again += again;
    if on + off > 0 || *wanted != state.names {
        state.names = wanted.clone();
        let again = std::mem::take(&mut state.again);
        shared.log.lock().unwrap().summary(format!("dither: {wanted:?} now; {on} parts drawn dithered or colour-keyed, {off} back to their own; {again} re-dithered after a new frame since the last line (objects.md \"Dithered objects\" rule 8, Q144)"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dithering_keeps_one_texel_in_four_rows_shifted_by_two() {
        // objects.md "Dithered objects" rule 3 (Q144): a 4 x 2 texture,
        // all grey but one black texel.
        let mut t: Vec<u8> = [[9u8, 9, 9, 255]; 8].concat();
        t[4 * 4..4 * 4 + 3].copy_from_slice(&[0, 0, 0]);
        let mut one = t.clone();
        dither_rgba(&mut one, 4, 1);
        let alpha: Vec<u8> = one.chunks(4).map(|p| p[3]).collect();
        assert_eq!(alpha, vec![255, 0, 0, 0, 0, 0, 255, 0], "row 0 keeps x 0, row 1 keeps x 2");
        let mut two = t.clone();
        dither_rgba(&mut two, 4, 2);
        let alpha: Vec<u8> = two.chunks(4).map(|p| p[3]).collect();
        assert_eq!(alpha, vec![255, 255, 255, 255, 0, 255, 255, 255], "justTrans: only the black texel");
    }
}
