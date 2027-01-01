//! Static world fog inputs. Rows start at game Y = 0 and advance toward Bevy -Z.
use bevy::prelude::{Vec2, Vec3};
use kq8_data::Terrain;
use kq8_pt_lab::scene::Vertex;

use crate::UNITS_PER_METRE;

const STEPS: usize = 8;

pub(super) struct FogMap {
    pub width: u32,
    pub height: u32,
    pub spacing: f32,
    /// Surface height, water weight, hollow strength, highest cover (-1 for open sky).
    pub cells: Vec<[f32; 4]>,
}

impl FogMap {
    pub(super) fn build(terrain: &Terrain, buildings: &[Vertex]) -> Self {
        Self::with_water(terrain, buildings, super::reflective_water)
    }

    // IceWorld water is hazardous and excluded from reflections, but the
    // mist still needs the shoreline to separate snow from open water.
    pub(super) fn ice_world(terrain: &Terrain, buildings: &[Vertex]) -> Self {
        Self::with_water(terrain, buildings, |flags| flags & kq8_data::envinfo::WATER != 0)
    }

    fn with_water(terrain: &Terrain, buildings: &[Vertex], wet: fn(u32) -> bool) -> Self {
        let (nx, ny) = terrain.squares();
        let width = nx * STEPS + 1;
        let height = ny * STEPS + 1;
        let step = terrain.settings.square_size() / STEPS as f32;
        let mut map = Self {
            width: width as u32,
            height: height as u32,
            spacing: step / UNITS_PER_METRE,
            cells: Vec::with_capacity(width * height),
        };

        // Smooth the two weights across squares. Heights follow the actual
        // alternating terrain triangles, including the drawn surface over water.
        let mut weights = Vec::with_capacity((nx + 1) * (ny + 1));
        for y in 0..=ny {
            for x in 0..=nx {
                weights.push(terrain_weights(terrain, x, y, wet));
            }
        }
        for y in 0..height {
            let j = (y / STEPS).min(ny - 1);
            let v = (y - j * STEPS) as f32 / STEPS as f32;
            for x in 0..width {
                let i = (x / STEPS).min(nx - 1);
                let u = (x - i * STEPS) as f32 / STEPS as f32;
                let row = |j: usize| {
                    let start = j * (nx + 1) + i;
                    weights[start].lerp(weights[start + 1], u)
                };
                let weights = row(j).lerp(row(j + 1), v);
                let surface = terrain.height_at(x as f32 * step, y as f32 * step).unwrap();
                map.cells
                    .push([surface.height / UNITS_PER_METRE, weights.x, weights.y, -1.]);
            }
        }
        for triangle in buildings.as_chunks::<3>().0 {
            map.add_cover(triangle.map(|[[x, y, z, _], _]| Vec3::new(x, y, z)));
        }
        map
    }

    fn add_cover(&mut self, triangle: [Vec3; 3]) {
        let [a, b, c] = triangle.map(|p| Vec2::new(p.x, -p.z) / self.spacing);
        let area = (b - a).perp_dot(c - a);
        if area.abs() < 1e-6 {
            return; // Vertical wall or degenerate triangle.
        }
        let lo = a.min(b).min(c).ceil().max(Vec2::ZERO);
        let hi = a
            .max(b)
            .max(c)
            .floor()
            .min(Vec2::new(self.width as f32 - 1., self.height as f32 - 1.));
        if lo.x > hi.x || lo.y > hi.y {
            return;
        }
        for y in lo.y as usize..=hi.y as usize {
            for x in lo.x as usize..=hi.x as usize {
                let offset = Vec2::new(x as f32, y as f32) - a;
                let u = offset.perp_dot(c - a) / area;
                let v = (b - a).perp_dot(offset) / area;
                if u < -1e-5 || v < -1e-5 || u + v > 1.00001 {
                    continue;
                }
                let [base, left, right] = triangle.map(|p| p.y);
                let roof = base + u * (left - base) + v * (right - base);
                let cell = &mut self.cells[y * self.width as usize + x];
                // Ignore low floors and steps. A tall porch can still count as cover.
                if roof - cell[0] >= 1_200. / UNITS_PER_METRE {
                    cell[3] = cell[3].max(roof);
                }
            }
        }
    }
}

fn terrain_weights(terrain: &Terrain, x: usize, y: usize, wet: fn(u32) -> bool) -> Vec2 {
    let (nx, ny) = terrain.squares();
    // Average the squares touching this corner, including at the map boundary.
    let mut water = 0.;
    let mut count = 0.;
    for j in y.saturating_sub(1)..(y + 1).min(ny) {
        for i in x.saturating_sub(1)..(x + 1).min(nx) {
            if terrain
                .square_flags
                .get(j * nx + i)
                .is_some_and(|&flags| wet(flags))
            {
                water += 1.;
            }
            count += 1.;
        }
    }

    // Opposite neighbours cancel a steady slope. Skip incomplete pairs at
    // edges to avoid inventing a hollow along the foot of a tilted plane.
    let h = |i, j| terrain.point_height(i, j).unwrap();
    let centre = h(x, y);
    let mut rise = 0.;
    let mut pairs = 0;
    if x > 0 && x < nx {
        rise += (h(x - 1, y) + h(x + 1, y)) * 0.5 - centre;
        pairs += 1;
    }
    if y > 0 && y < ny {
        rise += (h(x, y - 1) + h(x, y + 1)) * 0.5 - centre;
        pairs += 1;
    }
    let hollow = rise / (pairs.max(1) as f32 * 1_000.);
    Vec2::new(water / count, hollow.clamp(-1., 1.))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kq8_data::{envinfo::WATER, kq_text::Section, terrain::Grid, TerrainSettings};

    fn terrain(heights: [u8; 9]) -> Terrain {
        let settings = TerrainSettings::from_section(&Section::default()).unwrap();
        Terrain::new(settings, Grid::from_rows(3, 3, heights.to_vec()).unwrap()).unwrap()
    }

    #[test]
    fn surface_follows_both_diagonals_and_water_stops_at_the_bank() {
        let mut ground = terrain([0, 0, 0, 0, 40, 0, 0, 0, 0]);
        ground.floor = Some(Grid::from_rows(3, 3, vec![0; 9]).unwrap());
        ground.square_flags = vec![WATER, 0, WATER, 0];
        let map = FogMap::build(&ground, &[]);
        assert_eq!((map.width, map.height, map.cells.len()), (17, 17, 289));
        assert_eq!(map.spacing, 512. / UNITS_PER_METRE);
        assert_eq!(map.cells[4 * 17 + 4][0], 1_200. / UNITS_PER_METRE);
        assert_eq!(map.cells[4 * 17 + 12][0], 1_200. / UNITS_PER_METRE);
        assert!(map.cells.iter().flatten().all(|v| v.is_finite()));
        assert_eq!(map.cells[0][1], 1.);
        assert_eq!(map.cells[8][1], 0.5);
        assert_eq!(map.cells[16][1], 0.);
        assert_eq!(map.cells[288][0], 0.);
    }

    #[test]
    fn ice_world_blends_hazardous_water_into_snow_without_reflections() {
        use kq8_data::envinfo::{FAST_POISON, ICE, POISON};
        let mut ground = terrain([0; 9]);
        ground.square_flags = vec![WATER | ICE | POISON, 0, WATER | FAST_POISON, 0];
        let map = FogMap::ice_world(&ground, &[]);
        assert_eq!([map.cells[0][1], map.cells[8][1], map.cells[16][1]], [1., 0.5, 0.]);
        assert_eq!(map.cells[16 * 17][1], 1.);
        assert!(FogMap::build(&ground, &[]).cells.iter().all(|c| c[1] == 0.));
    }

    #[test]
    fn hollows_and_ridges_have_opposite_signs_and_a_plane_stays_neutral() {
        let plane = FogMap::build(&terrain([0, 10, 20, 20, 30, 40, 40, 50, 60]), &[]);
        assert!(plane.cells.iter().all(|cell| cell[2] == 0.));
        for (height, expected) in [(0, 1.), (40, -1.)] {
            let mut points = [20; 9];
            points[4] = height;
            let map = FogMap::build(&terrain(points), &[]);
            assert_eq!(map.cells[8 * 17 + 8][2], expected);
        }
    }

    #[test]
    fn highest_roof_wins_in_either_winding_and_walls_and_floors_leave_open_sky() {
        let mut map = FogMap::build(&terrain([10; 9]), &[]);
        let point = |x: f32, y: f32, height| Vec3::new(x * map.spacing, height, -y * map.spacing);
        let roof = [point(0., 0., 20.), point(8., 0., 28.), point(0., 8., 36.)];
        let wall = [point(0., 0., 40.), point(0., 0., 60.), point(0., 8., 40.)];
        let floor = roof.map(|p| Vec3::new(p.x, 10., p.z));
        map.add_cover(wall);
        map.add_cover(floor);
        assert!(map.cells.iter().all(|cell| cell[3] == -1.));
        map.add_cover(roof);
        assert_eq!(map.cells[2 * 17 + 2][3], 26.);
        assert_eq!(map.cells[6 * 17 + 6][3], -1.);
        map.add_cover([roof[2], roof[1], roof[0]].map(|p| p + Vec3::Y));
        map.add_cover(roof);
        assert_eq!(map.cells[2 * 17 + 2][3], 27.);
    }
}
