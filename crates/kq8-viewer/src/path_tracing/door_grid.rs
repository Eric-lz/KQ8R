//! Extra lighting samples on the broad faces of a moving door.
use bevy::math::Vec3;
use kq8_pt_lab::{
    Sample,
    sunlight::{DOOR_GRID_KEY, DOOR_GRID_MARKER, DOOR_GRID_SIDE, MODEL_WIDTH},
};

const POINTS: usize = DOOR_GRID_SIDE * DOOR_GRID_SIDE;

// Adjacent faces of a box have coincident positions but separate normals.
// A single sample at a position must also count any sloped face sharing it.
fn corner(samples: &[Sample], position: Vec3, normal: Vec3) -> Option<usize> {
    let mut matches = samples
        .iter()
        .enumerate()
        .filter(|(_, s)| Vec3::from_slice(&s[0]) == position);
    let (first, _) = matches.next()?;
    if matches.next().is_none() {
        return Some(first);
    }
    let mut aligned = samples.iter().enumerate().filter(|(_, s)| {
        Vec3::from_slice(&s[0]) == position && Vec3::from_slice(&s[1]).dot(normal) > 0.9999
    });
    let (index, _) = aligned.next()?;
    aligned.next().is_none().then_some(index)
}

pub(super) fn append(samples: &mut Vec<Sample>, triangles: &[[f32; 3]]) -> usize {
    let capacity = (MODEL_WIDTH as usize).saturating_sub(samples.len()) / POINTS;
    if capacity == 0 {
        return 0;
    }
    let mut uses = vec![0; samples.len()];
    let mut faces = Vec::new();
    for tri in triangles.chunks_exact(3) {
        let positions = [0, 1, 2].map(|i| Vec3::from(tri[i]));
        let [a, b, c] = positions;
        let normal = (b - a).cross(c - a).normalize_or_zero();
        let indices = positions.map(|p| corner(samples, p, normal));
        for &index in indices.iter().flatten() {
            uses[index] += 1;
        }
        if let [Some(i), Some(j), Some(k)] = indices {
            faces.push([i, j, k]);
        }
    }

    let mut count = 0;
    for (face, tri) in faces.iter().enumerate() {
        // The two diagonal endpoints occur twice, the outer corners once.
        let Some(start) = tri.iter().position(|&i| uses[i] == 1) else {
            continue;
        };
        let [a, b, c] = [0, 1, 2].map(|k| tri[(start + k) % 3]);
        if uses[b] != 2 || uses[c] != 2 || b == c {
            continue;
        }
        let Some(other) = faces[face + 1..]
            .iter()
            .find(|f| f.contains(&b) && f.contains(&c))
        else {
            continue;
        };
        let Some(&d) = other.iter().find(|&&i| i != b && i != c) else {
            continue;
        };
        if uses[d] != 1 {
            continue;
        }
        let [origin, right, top, opposite] = [a, b, c, d].map(|i| Vec3::from_slice(&samples[i][0]));
        let u = right - origin;
        let v = top - origin;
        if u.length() < 3.
            || v.length() < 3.
            || (origin + u + v).distance(opposite) > 0.01
            || u.normalize().dot(v.normalize()).abs() > 0.001
        {
            continue;
        }
        let normal = u.cross(v).normalize();
        if ![a, b, c, d]
            .iter()
            .all(|&i| Vec3::from_slice(&samples[i][1]).dot(normal) > 0.9999)
        {
            continue;
        }

        let base = samples.len() as f32;
        for (index, x, y) in [(a, 0., 0.), (b, 1., 0.), (c, 0., 1.), (d, 1., 1.)] {
            let key = samples[index][0][3];
            samples[index] = [[-base, x, y, key], [0., 0., 0., DOOR_GRID_MARKER]];
        }
        for y in 0..DOOR_GRID_SIDE {
            for x in 0..DOOR_GRID_SIDE {
                let p = origin + (u * x as f32 + v * y as f32) / (DOOR_GRID_SIDE - 1) as f32;
                let seed = (y * DOOR_GRID_SIDE + x) as f32;
                samples.push([
                    p.extend(DOOR_GRID_KEY).to_array(),
                    normal.extend(seed).to_array(),
                ]);
            }
        }
        count += 1;
        if count == capacity {
            break;
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel() -> (Vec<Sample>, Vec<[f32; 3]>) {
        let origin = Vec3::new(1300., 111., -2750.);
        let u = Vec3::new(4., 0., -3.);
        let v = Vec3::Y * 17.;
        let n = u.cross(v).normalize();
        let corners = [origin, origin + u, origin + v, origin + u + v];
        let samples = corners
            .iter()
            .enumerate()
            .map(|(i, &p)| {
                [
                    p.extend((4 - i) as f32).to_array(),
                    n.extend(i as f32).to_array(),
                ]
            })
            .collect();
        let triangles = [1, 2, 0, 2, 1, 3].map(|i| corners[i].to_array());
        (samples, triangles.to_vec())
    }

    #[test]
    fn rotated_door_grid_preserves_keys_and_tracks_the_pose() {
        let (mut samples, triangles) = panel();
        let old = samples.clone();
        assert_eq!(append(&mut samples, &triangles), 1);
        assert_eq!(samples.len(), 4 + POINTS);
        for i in 0..4 {
            let (u, v) = (i % 2, i / 2);
            assert_eq!(
                samples[i],
                [
                    [-4., u as f32, v as f32, old[i][0][3]],
                    [0., 0., 0., DOOR_GRID_MARKER]
                ]
            );
            let point = samples[4 + (v * DOOR_GRID_SIDE + u) * (DOOR_GRID_SIDE - 1)];
            assert_eq!(Vec3::from_slice(&point[0]), Vec3::from_slice(&old[i][0]));
        }
        for (seed, sample) in samples[4..].iter().enumerate() {
            assert_eq!(sample[0][3], DOOR_GRID_KEY);
            assert_eq!(sample[1][3], seed as f32);
            assert!(Vec3::from_slice(&sample[1]).distance(Vec3::from_slice(&old[0][1])) < 1e-5);
        }
    }

    #[test]
    fn door_grid_falls_back_without_room_or_a_complete_isolated_rectangle() {
        let (samples, triangles) = panel();
        let mut full = samples.clone();
        full.resize(MODEL_WIDTH as usize - POINTS + 1, [[0.; 4]; 2]);
        let before = full.clone();
        assert_eq!(append(&mut full, &triangles), 0);
        assert_eq!(full, before);

        let mut irregular = triangles.clone();
        irregular[5][1] += 1.;
        let mut shared = triangles.clone();
        shared.extend([triangles[2], [0.; 3], [1.; 3]]);
        for faces in [&triangles[..3], &irregular, &shared] {
            let mut row = samples.clone();
            assert_eq!(append(&mut row, faces), 0);
            assert_eq!(row, samples);
        }
        let mut mixed = samples.clone();
        mixed[0][1] = [0., 1., 0., 0.];
        assert_eq!(append(&mut mixed, &triangles), 0);
    }
}
