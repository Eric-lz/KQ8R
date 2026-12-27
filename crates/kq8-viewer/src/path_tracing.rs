//! Experimental, load-time diffuse lighting of Daventry's terrain.
//! The normal ground renderer owns both the result and the comparison map.
use crate::{light_view, load, Log, Shared};
use bevy::prelude::*;
use kq8_data::{lightmap::LightMap, lights::Lights};
use kq8_pt_lab::scene::Vertex;
use std::time::Instant;

fn paint(look: &load::Look) -> Option<[f32; 4]> {
    let rgb = match look {
        load::Look::Color(c) => c.map(f32::from),
        load::Look::Texture { rgba, .. } => {
            let mut sum = [0.; 3];
            let mut count = 0;
            for p in rgba.chunks_exact(4).step_by((rgba.len() / 4096).max(1)) {
                // Cutout surfaces would cast rectangular shadows.
                if p[3] < 250 {
                    return None;
                }
                for k in 0..3 {
                    sum[k] += p[k] as f32;
                }
                count += 1;
            }
            sum.map(|s| s / count.max(1) as f32)
        }
        load::Look::Missing(_) => return None,
    };
    let [r, g, b] = rgb.map(|x| (x / 255.).powf(2.2).clamp(0.04, 0.85));
    Some([r, g, b, 0.])
}

fn add(vertices: &mut Vec<Vertex>, triangle: [[f32; 3]; 3], rgb: [f32; 4]) {
    let [a, b, c] = triangle.map(Vec3::from);
    if (b - a).cross(c - a).length_squared() > 0.001 {
        vertices.extend(triangle.map(|[x, y, z]| [[x, y, z, 0.], rgb]));
    }
}

fn packed(light: [f32; 4]) -> u16 {
    // The existing ground shader reads four-bit screen-space channels.
    let [r, g, b, _] = light.map(|c| (15. * c.clamp(0., 1.).powf(1. / 2.2)).round() as u16);
    (g << 12) | (r << 8) | (g << 4) | b
}

pub fn bake(
    name: &str,
    api: &str,
    ground: &load::Ground,
    objects: &load::Objects,
    lights: &Lights,
    log: &mut Log,
) -> Option<LightMap> {
    if !name.eq_ignore_ascii_case("Daventry") {
        log.summary(format!(
            "PT: {name} uses original maps (Daventry prototype only)"
        ));
        return None;
    }
    let started = Instant::now();
    let sun = lights
        .suns
        .first()
        .and_then(|s| (-Vec3::from(s.aim)).try_normalize())?;
    let mut vertices = Vec::new();
    for group in &ground.groups {
        let rgb = paint(&group.look).unwrap_or([0.17, 0.18, 0.12, 0.]);
        for t in &group.triangles {
            add(&mut vertices, t.positions, rgb);
        }
    }
    let terrain = vertices.len() / 3;
    for (placement, index, unused) in &objects.placed {
        let (_, shape) = &objects.shapes[*index];
        if *unused || !placement.drawn() || placement.opacity() < 1. || shape.surfaces.is_empty() {
            continue;
        }
        let transform = placement.transform();
        for group in &shape.groups {
            let Some(rgb) = paint(&group.look) else {
                continue;
            };
            for t in &group.triangles {
                add(&mut vertices, t.positions.map(|p| transform.apply(p)), rgb);
            }
        }
    }
    let walls = vertices.len() / 3 - terrain;
    if terrain == 0 || walls == 0 {
        log.summary("PT: missing terrain or buildings, keeping original map");
        return None;
    }
    let extent = (ground.light.side - 1) as f32 * ground.light.spacing;
    let side = 2049;
    let spacing = extent / (side - 1) as f32;
    log.summary(format!(
        "PT: {name} {api} terrain={terrain} wall triangles={walls} sun={sun:?} spacing={spacing}"
    ));
    let samples = |i: usize| {
        let x = ((i % side) as f32 * spacing).min(extent - 1.);
        let y = ((i / side) as f32 * spacing).min(extent - 1.);
        let (z, [nx, ny, nz]) = ground
            .terrain
            .height_at(x, y)
            .map_or((0., [0., 0., 1.]), |h| (h.height, h.normal));
        [[x, y, z, 0.], [nx, ny, nz, 0.]]
    };
    // Some backends report device startup failures through a panic.
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        kq8_pt_lab::bake(&vertices, sun.to_array(), api, side * side, samples)
    }));
    let (gpu, pixels) = match result {
        Ok(Ok(ok)) => ok,
        Ok(Err(e)) => {
            log.summary(format!("PT: fallback to original map: {e}"));
            return None;
        }
        Err(_) => {
            log.summary("PT: GPU initialization or tracing failed, using original map");
            return None;
        }
    };
    let mut map = LightMap::with_size(side, spacing);
    let mut indirect = 0usize;
    let mut range = (15, 0);
    for (i, p) in pixels.into_iter().enumerate() {
        let value = packed(p);
        let red = (value >> 8) & 15;
        range = (range.0.min(red), range.1.max(red));
        indirect += usize::from(p[3] > 0.);
        map.set(i % side, i / side, value);
    }
    log.summary(format!("PT: {gpu} baked {side}x{side} red={range:?} indirect hits={indirect} took {} ms, ] compares",started.elapsed().as_millis()));
    Some(map)
}

pub fn toggle(
    keys: Res<ButtonInput<KeyCode>>,
    mut scheduled: ResMut<crate::gui_view::KeyAt>,
    sim: Option<Res<crate::connor_view::ConnorSim>>,
    mut light: ResMut<light_view::GroundLight>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<crate::ground_haze::GroundMaterial>>,
    shared: Res<Shared>,
) {
    let test = sim.and_then(|s| {
        scheduled
            .0
            .iter()
            .position(|(k, n)| k.eq_ignore_ascii_case("pt") && s.updates >= *n)
    });
    if let Some(index) = test {
        scheduled.0.remove(index);
    }
    if !keys.just_pressed(KeyCode::BracketRight) && test.is_none() {
        return;
    }
    let Some(on) = light.swap_trace() else {
        return;
    };
    let handle = light.image(&mut images);
    if let Some(mut image) = images.get_mut(&handle) {
        *image = light_view::light_image(&light.map);
    }
    let (scale, side) = light.lookup();
    for (_, m) in materials.iter_mut() {
        m.settings.light_inv_spacing = scale;
        m.settings.light_side = side;
    }
    shared
        .log
        .lock()
        .unwrap()
        .summary(format!("PT: comparison traced={on} side={side}"));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn comparison_keeps_dynamic_map_pair() {
        let map = |n| LightMap::with_size(n, 100.);
        let mut l = light_view::GroundLight::new(map(2), map(3), light_view::LightMode::X1, true);
        l.install_trace(map(4));
        l.toggle_dynamic();
        assert_eq!(l.map.side, 4);
        assert_eq!(l.swap_trace(), Some(false));
        assert_eq!(l.map.side, 3);
        l.toggle_dynamic();
        assert_eq!(l.map.side, 2);
        assert_eq!(l.swap_trace(), Some(true));
        assert_eq!(l.map.side, 4);
        assert_eq!(packed([1., 0., 0., 0.]), 0x0f00);
    }
}
