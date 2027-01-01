//! Stock CastleD building-only visibility survey. All positions use game units.
use super::{Log, Vec3, load, paint};
use std::collections::BTreeMap;

struct Face {
    origin: Vec3,
    first: Vec3,
    second: Vec3,
    material: i32,
    opaque: bool,
}

impl Face {
    // Two-sided ray intersection, including triangle edges.
    fn distance(&self, point: Vec3, direction: Vec3) -> Option<f32> {
        let cross = direction.cross(self.second);
        let determinant = self.first.dot(cross);
        if determinant.abs() < 1e-6 {
            return None;
        }
        let offset = point - self.origin;
        let u = offset.dot(cross) / determinant;
        let other = offset.cross(self.first);
        let v = direction.dot(other) / determinant;
        let distance = self.second.dot(other) / determinant;
        (u >= -1e-5 && v >= -1e-5 && u + v <= 1.00001 && distance > 0.01).then_some(distance)
    }
}

#[test]
#[ignore = "requires stock CastleD data in KQ8_GAME_DIR"]
fn castle_probe() {
    let game = kq8_data::GameDir::open(std::env::var_os("KQ8_GAME_DIR").unwrap()).unwrap();
    let world = load::World::open(&game, "CastleD").unwrap();
    let mut log = Log::create("castle-probe").unwrap();
    let ground = load::load_ground(&game, &world, &mut log).unwrap();
    let objects = load::load_objects(&game, &world, &ground.terrain, &mut log, None, None);
    let mut faces = Vec::new();
    let mut names = BTreeMap::new();
    for (placement, index, unused) in &objects.placed {
        let (_, shape) = &objects.shapes[*index];
        if *unused || !placement.drawn() || shape.surfaces.is_empty() {
            continue;
        }
        let transform = placement.transform();
        println!(
            "CastleD building={} opacity={}",
            placement.name,
            placement.opacity()
        );
        for group in &shape.groups {
            let name = match &group.look {
                load::Look::Texture { name, .. } => name.clone(),
                load::Look::Color(rgb) => format!("color {rgb:?}"),
                load::Look::Missing(name) => format!("missing {name}"),
            };
            let opaque = placement.opacity() >= 1. && paint(&group.look).is_some();
            let mut min = Vec3::splat(f32::INFINITY);
            let mut max = Vec3::splat(f32::NEG_INFINITY);
            for triangle in &group.triangles {
                let [a, b, c] = triangle.positions.map(|p| Vec3::from(transform.apply(p)));
                let first = b - a;
                let second = c - a;
                if first.cross(second).length_squared() <= 0.001 {
                    continue;
                }
                min = min.min(a).min(b).min(c);
                max = max.max(a).max(b).max(c);
                faces.push(Face {
                    origin: a,
                    first,
                    second,
                    material: group.material,
                    opaque,
                });
            }
            println!(
                "material={} texture={name} opaque={opaque} triangles={} bounds={min:?}..{max:?}",
                group.material,
                group.triangles.len()
            );
            names.insert(group.material, name);
        }
    }
    let [castle] = objects.buildings.as_slice() else {
        panic!("expected one building")
    };
    let min = Vec3::from(castle.world_min);
    let max = Vec3::from(castle.world_max);
    let sun = Vec3::new(0., -1., 0.66).normalize();
    println!(
        "CastleD bounds={min:?}..{max:?} faces={} sun={sun:?}",
        faces.len()
    );
    let mut blockers = BTreeMap::new();
    let mut clear = 0;
    let mut blocked = 0;
    let mut cutout_only = 0;
    // Align the grid with spawn. Require solid ground immediately below
    // each floor and empty space up to the measurement point.
    let step = 256.;
    let spawn = Vec3::new(26545., 98311., 0.);
    let start = spawn + ((min - spawn) / step).ceil() * step;
    for x in 0..=((max.x - start.x) / step) as i32 {
        for y in 0..=((max.y - start.y) / step) as i32 {
            let base = Vec3::new(
                start.x + x as f32 * step,
                start.y + y as f32 * step,
                min.z - 1.,
            );
            let mut levels: Vec<_> = faces
                .iter()
                .filter_map(|f| f.distance(base, Vec3::Z))
                .collect();
            levels.sort_by(f32::total_cmp);
            levels.dedup_by(|a, b| (*a - *b).abs() < 0.1);
            for (i, &level) in levels.iter().enumerate() {
                let floor = base + Vec3::Z * level;
                // Exclude roofs and solid ledges. Sample only under a ceiling.
                if floor.z > 500. || levels.get(i + 1).is_none_or(|next| *next < level + 1500.) {
                    continue;
                }
                if !castle.solid_at((floor - Vec3::Z * 2.).to_array()) {
                    continue;
                }
                for height in [600., 1200., 2400.] {
                    let point = floor + Vec3::Z * height;
                    if levels
                        .get(i + 1)
                        .is_some_and(|next| *next <= level + height)
                        || castle.solid_at(point.to_array())
                    {
                        break;
                    }
                    let mut nearest = f32::INFINITY;
                    let mut hit = None;
                    let mut cutout = false;
                    for face in &faces {
                        if let Some(distance) = face.distance(point, sun) {
                            if !face.opaque {
                                cutout = true;
                            } else if distance < nearest {
                                nearest = distance;
                                hit = Some(face.material);
                            }
                        }
                    }
                    if let Some(material) = hit {
                        blocked += 1;
                        let count = blockers.entry(material).or_insert(0);
                        if *count == 0 || floor.truncate().distance(spawn.truncate()) < 1. {
                            println!(
                                "blocked point={point:?} hit={:?} texture={} distance={nearest}",
                                point + nearest * sun,
                                names[&material]
                            );
                        }
                        *count += 1;
                    } else {
                        clear += 1;
                        if cutout {
                            cutout_only += 1;
                        }
                        if clear <= 20 || floor.truncate().distance(spawn.truncate()) < 1. {
                            println!("clear point={point:?} cutout={cutout}");
                        }
                    }
                }
            }
        }
    }
    println!(
        "CastleD sun samples={} blocked={blocked} clear={clear} cutout_only={cutout_only} blockers={blockers:?}",
        blocked + clear
    );
    assert!(blocked > 0);
    assert_eq!(clear, 0, "check for new openings in the castle shell");
}
