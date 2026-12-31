//! Offline pub light inference experiment. No renderer changes or exported assets.
use bevy::math::{Vec2, Vec3};
use kq8_data::{
    building::Building,
    dil::BuildingLight,
    objects::rotation,
    shape::{front_normal, Transform},
    VolArchive,
};

#[derive(Clone, Copy)]
struct Patch {
    p: Vec3,
    n: Vec3,
    value: Vec3,
    area: f32,
    surface: usize,
}

#[test]
#[ignore = "manual Daventry lighting study with stock resource.vol"]
fn pub_probe() {
    let (patches, faces) = load_pub();
    let sources = candidates(&patches, &faces, 0);
    compare(&patches, &sources, true);
    drop(sources);
    println!("Shift candidate grid by half a cell");
    let shifted = candidates(&patches, &faces, 1);
    compare(&patches, &shifted, false);
}

type Face = [Vec3; 3];

#[test]
#[ignore = "manual stock Daventry chandelier geometry study"]
fn chandelier_visibility() {
    let path = std::path::PathBuf::from(std::env::var_os("KQ8_GAME_DIR").unwrap())
        .join("data/Daventry/resource.vol");
    let vol = VolArchive::open(&path).unwrap();
    let data = vol.unpack(vol.find("chandlir.kqs").unwrap()).unwrap().data;
    let shape = kq8_data::shape::Shape::parse(&data).unwrap();
    // Equal solid angles in the downward hemisphere, in model space (Z up).
    const N: usize = 1024;
    let mut blocked = [[[0usize; 4]; 3]; 2];
    let mut down = [[0; 4]; 3];
    for frame in 0..shape.sequences.len() {
        let geometry = shape.geometry(frame);
        let mut parts: [Vec<Face>; 4] = Default::default();
        for t in geometry.triangles {
            if (0..3).contains(&t.material) {
                let face = t.positions.map(Vec3::from);
                parts[t.material as usize].push(face);
                parts[3].push(face);
            }
        }
        let lights = shape.sequence_lights(frame);
        assert_eq!(lights.len(), 3);
        if frame == 0 {
            println!("triangles wood/housings/chains/all {:?}", parts.each_ref().map(Vec::len));
        }
        for (i, light) in lights.iter().enumerate() {
            let p = Vec3::from(light.position);
            for (j, faces) in parts.iter().enumerate() {
                if !clear(faces, p, p - Vec3::Z * 5000.) { down[i][j] += 1; }
            }
            for k in 0..N {
                let z = (k as f32 + 0.5) / N as f32;
                let (s, c) = (k as f32 * 2.3999632).sin_cos();
                let r = (1. - z*z).sqrt();
                let end = p + Vec3::new(r*c, r*s, -z) * 5000.;
                for (j, faces) in parts.iter().enumerate() {
                    if !clear(faces, p, end) { blocked[usize::from(z >= 0.5)][i][j] += 1; }
                }
            }
        }
    }
    println!("frames={} rays per light per band={} straight down blocked={down:?}",
        shape.sequences.len(), shape.sequences.len()*N/2);
    println!("blocked shallow={:?} steep={:?}", blocked[0], blocked[1]);
}

#[test]
#[ignore = "manual stock Daventry fixture coverage survey"]
fn fixture_survey() {
    use kq8_data::material::{Lighting, MaterialKind};

    let game = std::path::PathBuf::from(std::env::var_os("KQ8_GAME_DIR").unwrap());
    let vol = VolArchive::open(&game.join("data/Daventry/resource.vol")).unwrap();
    let daventry = vol.entries().iter()
        .filter(|e| e.name.to_ascii_lowercase().ends_with(".kqs"))
        .map(|e| (e.name.to_ascii_lowercase(), vol.unpack(e).unwrap().data));
    let common = std::fs::read_dir(game.join("GAME/Common")).unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("kqs")))
        .map(|path| (path.file_name().unwrap().to_string_lossy().to_ascii_lowercase(), std::fs::read(path).unwrap()));
    const RAYS: usize = 256;
    // Equal solid angles over the whole sphere, in model space.
    let rays = std::array::from_fn::<_, RAYS, _>(|k| {
        let z = 2. * (k as f32 + 0.5) / RAYS as f32 - 1.;
        let (s, c) = (k as f32 * 2.3999632).sin_cos();
        let r = (1. - z * z).sqrt();
        Vec3::new(r * c, r * s, z) * 5000.
    });
    let mut enclosed = Vec::new();
    let mut open = Vec::new();
    for (name, data) in daventry.chain(common) {
        let class = kq8_data::pers::read_block(&data, 0).unwrap().class;
        if class == "TS::Shape" {
            println!("{name} skipped unsupported {class}");
            continue;
        }
        let shape = kq8_data::Shape::parse(&data).unwrap();
        let mut min = RAYS;
        let mut max = 0;
        let mut samples = 0;
        let mut classified = 0;
        for frame in 0..shape.sequences.len() {
            let lights = shape.sequence_lights(frame);
            if !lights.iter().any(|light| light.point) {
                continue;
            }
            // Match the lit, opaque material flags. Texture pixels and instance
            // opacity are only available when the viewer loads the object.
            let mut faces = Vec::new();
            for t in shape.geometry(frame).triangles {
                let Some(m) = shape.materials.as_ref().and_then(|list| list.materials.get(t.material as usize)) else {
                    continue;
                };
                if matches!(m.kind(), MaterialKind::Rgb | MaterialKind::Texture)
                    && crate::load::material_shading(Some(m)).lighting != Lighting::None
                {
                    faces.push(t.positions.map(Vec3::from));
                }
            }
            // The viewer tests world-space metres. Survey rays use game units.
            let vertices: Vec<_> = faces.iter().flatten()
                .map(|v| (*v / crate::UNITS_PER_METRE).to_array()).collect();
            for light in lights.iter().filter(|light| light.point) {
                let p = Vec3::from(light.position);
                let blocked = rays.iter().filter(|&&d| !clear(&faces, p, p + d)).count();
                min = min.min(blocked);
                max = max.max(blocked);
                classified += usize::from(super::encloses_light(&vertices, p / crate::UNITS_PER_METRE));
                samples += 1;
            }
        }
        if samples > 0 {
            println!("{name} frames={} points={samples} blocked={min}..{max}/{RAYS} enclosed={classified}", shape.sequences.len());
            if min == RAYS && classified == samples {
                enclosed.push(name);
            } else if max < RAYS && classified == 0 {
                open.push(name);
            }
        }
    }
    for fixture in ["chandlir.kqs", "fireset2.kqs", "burnlite.kqs", "alchy.kqs", "candle.kqs"] {
        assert!(open.iter().any(|name| name == fixture), "{fixture} should stay open");
    }
    for lamp in ["lamp01.kqs", "lamp02.kqs", "signpst1.kqs", "crystlbl.kqs"] {
        assert!(enclosed.iter().any(|name| name == lamp), "{lamp} missing from {enclosed:?}");
    }
}

fn load_pub() -> (Vec<Patch>, Vec<Face>) {
    let path = std::path::PathBuf::from(
        std::env::var_os("KQ8_GAME_DIR").expect("set KQ8_GAME_DIR to the stock install"),
    )
    .join("data/Daventry/resource.vol");
    let vol = VolArchive::open(&path).unwrap();
    let read = |name: &str| vol.unpack(vol.find(name).unwrap()).unwrap().data;
    let b = Building::parse(&read("PUB.DIG")).unwrap();
    let l = BuildingLight::parse(&read("PUB.DIL")).unwrap();
    // Coordinates relative to (200000,262700,8185), game Z up. Values from Daventry placement log.
    let transform = Transform {
        flags: 0,
        m: rotation([0., 0., -std::f32::consts::FRAC_PI_2]),
        p: [-1921., 2042., 0.],
    };
    let mut patches = Vec::new();
    let mut faces = Vec::new();
    for t in b.triangles().0 {
        let i = t.surface;
        let s = &l.surfaces[i];
        let [a, bp, c] = t.positions.map(|v| Vec3::from(transform.apply(v)) / 100.);
        let n = Vec3::from(front_normal(&[a.to_array(), bp.to_array(), c.to_array()]));
        let area = (bp - a).cross(c - a).length() * 0.5;
        if area < 0.001 {
            continue;
        }
        faces.push([a, bp, c]);
        let uv = t.texels.map(|v| {
            Vec2::from_array(std::array::from_fn(|k| {
                (v[k] - b.surfaces[i].texture_offset[k] as f32 + s.map_offset[k] as f32)
                    / l.texels_per_light() as f32
            }))
        });
        let level = |x: usize, y: usize| {
            let v = l
                .texel(i, x.min(s.width as usize - 1), y.min(s.height as usize - 1))
                .unwrap();
            Vec3::new(
                ((v >> 8) & 15) as f32,
                ((v >> 4) & 15) as f32,
                (v & 15) as f32,
            ) / 15.
        };
        // Nearly equal-area samples. Interpolate actual draw UVs using
        // object-lighting.md rule 13 rather than including padded texels.
        let count = (area / 3.).ceil() as usize;
        for k in 0..count {
            let u = ((k as f32 + 0.5) / count as f32).sqrt();
            let v = (k as f32 * 0.618034 + 0.5).fract();
            let point = a * (1. - u) + bp * (u * (1. - v)) + c * (u * v);
            let st = uv[0] * (1. - u) + uv[1] * (u * (1. - v)) + uv[2] * (u * v);
            let x = st.x as usize;
            let y = st.y as usize;
            let row = |j| level(x, j) * (1. - st.fract().x) + level(x + 1, j) * st.fract().x;
            let value = row(y) * (1. - st.fract().y) + row(y + 1) * st.fract().y;
            patches.push(Patch {
                p: point,
                n,
                value,
                area: area / count as f32,
                surface: i,
            });
        }
    }
    println!("faces {} patches {}", faces.len(), patches.len());

    // Retain inward-facing patches visible from the occupied space on
    // either side of the ramp and underneath the balcony.
    patches.retain(|p| {
        (-12.0..50.).contains(&p.p.x)
            && (-0.25..38.).contains(&p.p.y)
            && (1.0..28.4).contains(&p.p.z)
            && EYES.iter().any(|&q| visible(&faces, p, q))
    });
    println!(
        "pub area {} patches, {} surfaces",
        patches.len(),
        patches
            .iter()
            .map(|p| p.surface)
            .collect::<std::collections::BTreeSet<_>>()
            .len()
    );

    (patches, faces)
}

// Five viewpoints, ordered from the dartboards to the ramp.
const EYES: [Vec3; 5] = [
    Vec3::new(0., 9., 14.),
    Vec3::new(25., 8., 14.),
    Vec3::new(22., 26., 14.),
    Vec3::new(42., 8., 15.),
    Vec3::new(42., 30., 23.),
];

fn visible(faces: &[Face], p: &Patch, q: Vec3) -> bool {
    p.n.dot(q - p.p) > 0.01 && clear(faces, p.p + p.n * 0.01, q)
}

fn candidates(patches: &[Patch], faces: &[Face], shift: usize) -> Vec<Source> {
    // Include the three real nodes as a reference, then search the
    // under-balcony and ramp areas and the opening into the main room.
    let mut positions = vec![
        Vec3::new(-38.1045, 34.7112, 41.522),
        Vec3::new(-29.7064, 34.708, 41.522),
        Vec3::new(-33.9181, 27.452, 41.522),
    ];
    for x in (-51..=45).step_by(6) {
        for y in (4..=52).step_by(6) {
            for z in (6..=56).step_by(5) {
                let q =
                    Vec3::new(x as f32, y as f32, z as f32) + Vec3::new(3., 3., 2.5) * shift as f32;
                if EYES
                    .iter()
                    .chain([Vec3::new(-34., 32., 15.), Vec3::new(0., 32., 43.)].iter())
                    .any(|&p| clear(faces, p, q))
                {
                    positions.push(q);
                }
            }
        }
    }
    let sources: Vec<Source> = std::thread::scope(|scope| {
        let jobs: Vec<_> = positions
            .chunks(positions.len().div_ceil(6))
            .map(|chunk| {
                scope.spawn(move || {
                    let mut sources = vec![];
                    for &q in chunk {
                        let rays: Vec<_> = patches
                            .iter()
                            .map(|p| {
                                let d = q - p.p;
                                (
                                    d.length(),
                                    if visible(faces, p, q) {
                                        p.n.dot(d.normalize())
                                    } else {
                                        0.
                                    },
                                )
                            })
                            .collect();
                        for scale in [6., 15.25, 32.] {
                            let values = rays
                                .iter()
                                .map(|&(d, c)| {
                                    let r = (d - 3.).max(0.);
                                    let edge = (1. - (r / 93.).powi(2)).max(0.);
                                    c * edge * edge / (1. + (r / scale).powi(2))
                                })
                                .collect();
                            sources.push(Source { q, scale, values });
                        }
                    }
                    sources
                })
            })
            .collect();
        jobs.into_iter()
            .flat_map(|job| job.join().unwrap())
            .collect()
    });
    sources
}

fn compare(patches: &[Patch], sources: &[Source], control_test: bool) {
    let grid = &sources[9..];
    println!("{} independent point candidates", grid.len() / 3);
    // Three point nodes are one fixture. Fit a common strength for each
    // possible spread. Never supply these coordinates to the blind search.
    let fixture: Vec<Vec<f32>> = (0..3)
        .map(|j| {
            (0..patches.len())
                .map(|i| {
                    (sources[j].values[i] + sources[j + 3].values[i] + sources[j + 6].values[i])
                        / 3.
                })
                .collect()
        })
        .collect();
    // Sanity check with a quantized single-source map from this
    // model. The blind fit must recover the known on-grid light.
    if control_test {
        let control = grid
            .iter()
            .find(|s| s.q == Vec3::new(21., 10., 16.) && s.scale == 15.25)
            .unwrap();
        let fake: Vec<_> = control
            .values
            .iter()
            .map(|&x| ((0.10 + 0.65 * x) * 15.).round() / 15.)
            .collect();
        println!(
            "quantized control at {:?}, scale {}",
            control.q, control.scale
        );
        evaluate(patches, &fake, grid, &fixture, Some(control.q));
    }

    for linear in [false, true] {
        let target = patches
            .iter()
            .map(|p| {
                let value = if linear {
                    Vec3::from(p.value.to_array().map(|x| {
                        if x <= 0.04045 {
                            x / 12.92
                        } else {
                            ((x + 0.055) / 1.055).powf(2.4)
                        }
                    }))
                } else {
                    p.value
                };
                value.dot(Vec3::new(0.2126, 0.7152, 0.0722))
            })
            .collect::<Vec<_>>();
        println!("linear={linear}");
        evaluate(patches, &target, grid, &fixture, None);
    }
}

// Two-sided segment/triangle intersection. Exclude endpoints.
fn clear(faces: &[[Vec3; 3]], a: Vec3, b: Vec3) -> bool {
    let d = b - a;
    for &[v, p, q] in faces {
        let h = d.cross(q - v);
        let det = (p - v).dot(h);
        if det.abs() < 1e-7 {
            continue;
        }
        let u = (a - v).dot(h) / det;
        if !(0.0..=1.).contains(&u) {
            continue;
        }
        let g = (a - v).cross(p - v);
        let w = d.dot(g) / det;
        if w < 0. || w + u > 1. {
            continue;
        }
        let t = (q - v).dot(g) / det;
        if t > 1e-5 && t < 0.99999 {
            return false;
        }
    }
    true
}
struct Source {
    q: Vec3,
    scale: f32,
    values: Vec<f32>,
}

// Non-negative least squares for an ambient term and one or two
// point lights. Solve each active subset by elimination.
fn fit(cols: &[&[f32]], y: &[f32], weights: &[f32], ambient: bool) -> (f64, [f64; 3]) {
    let mut m = [[0f64; 4]; 4];
    for (i, &w) in weights.iter().enumerate() {
        if w == 0. {
            continue;
        }
        let row = [1., cols[0][i] as f64, cols[1][i] as f64, y[i] as f64];
        for j in 0..4 {
            for k in 0..4 {
                m[j][k] += w as f64 * row[j] * row[k];
            }
        }
    }
    let mut best = (m[3][3], [0.; 3]);
    'outer: for mask in 1..8 {
        if !ambient && mask & 1 != 0 {
            continue;
        }
        let mut a = m;
        for i in 0..3 {
            if mask & (1 << i) == 0 {
                a[i] = [0.; 4];
                a[i][i] = 1.;
            }
        }
        for i in 0..3 {
            let pivot = a[i][i];
            if pivot.abs() < 1e-10 {
                continue 'outer;
            }
            for j in i..4 {
                a[i][j] /= pivot;
            }
            for k in 0..3 {
                if k != i {
                    let factor = a[k][i];
                    for j in i..4 {
                        a[k][j] -= factor * a[i][j];
                    }
                }
            }
        }
        let coeff = [a[0][3], a[1][3], a[2][3]];
        if coeff.iter().any(|v| *v < 0.) {
            continue;
        }
        let error = m[3][3] - (0..3).map(|i| coeff[i] * m[3][i]).sum::<f64>();
        if error < best.0 {
            best = (error, coeff);
        }
    }
    best
}

fn evaluate(
    patches: &[Patch],
    y: &[f32],
    sources: &[Source],
    fixture: &[Vec<f32>],
    expected: Option<Vec3>,
) {
    let zero = vec![0.; y.len()];
    let up: Vec<_> = patches.iter().map(|p| p.n.z.max(0.)).collect();
    let side: Vec<_> = patches.iter().map(|p| 1. - p.n.z.abs()).collect();
    // Hold back complete surfaces. Report by region and pooled over
    // all five splits, weighted by the surface area of each sample.
    let mut total = [[0.; 8]; 3];
    let mut areas = [0.; 3];
    for fold in 0..5 {
        let w: Vec<_> = patches
            .iter()
            .map(|p| if p.surface % 5 == fold { 0. } else { p.area })
            .collect();
        let best = |base: &[f32], fill: bool| {
            sources
                .iter()
                .enumerate()
                .map(|(i, s)| (i, fit(&[base, &s.values], y, &w, fill)))
                .min_by(|a, b| (a.1).0.total_cmp(&(b.1).0))
                .unwrap()
        };
        let (idx, (_, one)) = best(&zero, true);
        let first = &sources[idx];
        if let Some(q) = expected {
            assert_eq!(q, first.q);
            assert_eq!(first.scale, 15.25);
        }
        let (idx0, (_, known)) = fixture
            .iter()
            .enumerate()
            .map(|(i, s)| (i, fit(&[&zero, s], y, &w, true)))
            .min_by(|a, b| (a.1).0.total_cmp(&(b.1).0))
            .unwrap();
        let base = &fixture[idx0];
        let (idx2, (_, two)) = best(base, true);
        let second = &sources[idx2];
        let ambient = fit(&[&zero, &zero], y, &w, true).1;
        let orient = fit(&[&up, &side], y, &w, true).1;
        // Refit a fixture without background, allowing its spread to
        // change. The fixed-spread comparisons use the viewer's 15.25.
        let (bare, (_, no_fill)) = fixture
            .iter()
            .enumerate()
            .map(|(i, s)| (i, fit(&[&zero, s], y, &w, false)))
            .min_by(|a, b| (a.1).0.total_cmp(&(b.1).0))
            .unwrap();
        let (idx3, (_, pure)) = best(&fixture[1], false);
        let extra = &sources[idx3];
        let fixed = fit(&[&zero, &fixture[1]], y, &w, true).1;
        let mut scores = [0.; 8];
        for (i, p) in patches.iter().enumerate().filter(|(i, _)| w[*i] == 0.) {
            let predict = |a: [f64; 3], b: f32, c: f32| a[0] + a[1] * b as f64 + a[2] * c as f64;
            let values = [
                ambient[0],
                predict(orient, up[i], side[i]),
                predict(one, 0., first.values[i]),
                predict(known, 0., base[i]),
                predict(two, base[i], second.values[i]),
                predict(no_fill, 0., fixture[bare][i]),
                predict(fixed, 0., fixture[1][i]),
                predict(pure, fixture[1][i], extra.values[i]),
            ];
            for group in [0, if p.p.x < 34.5 { 1 } else { 2 }] {
                areas[group] += p.area as f64;
                for k in 0..8 {
                    let err = p.area as f64 * (values[k] - y[i] as f64).powi(2);
                    total[group][k] += err;
                    if group == 0 {
                        scores[k] += err;
                    }
                }
            }
        }
        println!(
            "fold {fold} blind {:?}/{} fixture {} + {:?}/{} weights {:.3?} relative error {:.3} pure {:?}/{}",
            first.q.to_array(),first.scale,[6.,15.25,32.][idx0],
            second.q.to_array(),second.scale,two,(scores[4]/scores[3]).sqrt(),
            extra.q.to_array(),extra.scale
        );
    }
    for (i, region) in ["all", "under", "ramp"].iter().enumerate() {
        println!(
            "{region} held-out RMS uniform/orientation/blind/fixture/fixture+new/no-fill/current+fill/current+new {:.5?}",
            total[i].map(|e|(e/areas[i]).sqrt())
        );
    }
}
