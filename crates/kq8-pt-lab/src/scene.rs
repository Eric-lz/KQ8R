//! An original open room. Each vertex is position + matte reflectance.
//! 16-byte rows let the shader read the same buffer used to build the tree.
use wgpu::util::DeviceExt;

type V3 = [f32; 3];
pub type Vertex = [[f32; 4]; 2];
const WHITE: V3 = [0.72, 0.70, 0.66];

fn room(red_wall: bool) -> Vec<Vertex> {
    let mut vertices = Vec::new();
    let mut quad = |p: V3, u: V3, v: V3, paint: V3| {
        for (a, b) in [(0., 0.), (1., 0.), (1., 1.), (0., 0.), (1., 1.), (0., 1.)] {
            let mut xyz = [0.; 4];
            for i in 0..3 {
                xyz[i] = p[i] + a * u[i] + b * v[i];
            }
            vertices.push([xyz, [paint[0], paint[1], paint[2], 0.]]);
        }
    };
    let x = [6., 0., 0.];
    let y = [0., 4., 0.];
    let z = [0., 0., 6.];
    quad([-3., 0., -3.], x, z, WHITE);
    quad([-3., 0., -3.], x, y, WHITE);
    quad([3., 0., -3.], z, y, [0.10, 0.42, 0.46]);
    for (left, front, width, height, depth, paint) in [
        (-1.0, 0.55, 0.85, 1.65, 1.6, WHITE),
        (0.65, 1.55, 1.25, 0.80, 1.25, [0.70, 0.54, 0.29]),
    ] {
        let u = [width, 0., 0.];
        let v = [0., height, 0.];
        let w = [0., 0., -depth];
        quad([left, 0., front], u, v, paint);
        quad([left, 0., front - depth], u, v, paint);
        quad([left, 0., front], w, v, paint);
        quad([left + width, 0., front], w, v, paint);
        quad([left, height, front], u, w, paint);
    }
    if red_wall {
        quad([-3., 0., -3.], z, y, [0.82, 0.055, 0.035]);
    }
    vertices
}

pub struct Scene {
    pub tree: wgpu::Tlas,
    pub vertices: wgpu::Buffer,
}

impl Scene {
    pub fn build(device: &wgpu::Device, queue: &wgpu::Queue, red_wall: bool) -> Self {
        Self::from_triangles(device, queue, &room(red_wall))
    }

    pub fn from_triangles(device: &wgpu::Device, queue: &wgpu::Queue, data: &[Vertex]) -> Self {
        let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("room triangles"),
            contents: bytemuck::cast_slice(data),
            usage: wgpu::BufferUsages::BLAS_INPUT | wgpu::BufferUsages::STORAGE,
        });
        let size = wgpu::BlasTriangleGeometrySizeDescriptor {
            vertex_format: wgpu::VertexFormat::Float32x3,
            vertex_count: data.len() as u32,
            index_format: None,
            index_count: None,
            flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE,
        };
        // One triangle tree and one placement of it at the origin.
        let flags = wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE;
        let update_mode = wgpu::AccelerationStructureUpdateMode::Build;
        let blas = device.create_blas(
            &wgpu::CreateBlasDescriptor {
                label: Some("room"),
                flags,
                update_mode,
            },
            wgpu::BlasGeometrySizeDescriptors::Triangles {
                descriptors: vec![size.clone()],
            },
        );
        let mut tree = device.create_tlas(&wgpu::CreateTlasDescriptor {
            label: Some("world"),
            flags,
            update_mode,
            max_instances: 6, // World, pub door, Connor, characters, static and scripted props.
        });
        tree[0] = Some(wgpu::TlasInstance::new(
            &blas,
            [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.],
            0,
            0xff,
        ));
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.build_acceleration_structures(
            [&wgpu::BlasBuildEntry {
                blas: &blas,
                geometry: wgpu::BlasGeometries::TriangleGeometries(vec![
                    wgpu::BlasTriangleGeometry {
                        size: &size,
                        vertex_buffer: &vertices,
                        first_vertex: 0,
                        vertex_stride: std::mem::size_of::<Vertex>() as u64,
                        index_buffer: None,
                        first_index: None,
                        transform_buffer: None,
                        transform_buffer_offset: None,
                    },
                ]),
            }],
            [&tree],
        );
        queue.submit([encoder.finish()]);
        Self { tree, vertices }
    }
}

#[test]
fn control_removes_only_the_red_wall() {
    let all = room(true);
    let control = room(false);
    assert_eq!(all.len(), 28 * 3);
    assert_eq!(control, &all[..all.len() - 6]);
    assert_eq!(std::mem::size_of::<Vertex>(), 32);
}
