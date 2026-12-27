//! Presentation mesh for the optional, unpickable mounting reference.
//! Positions are in millimetres relative to the plate. Identity zero is
//! reserved for background. Nothing enters the document or export scene.
use super::{Vertex, cross, normalize, sub};

/// Height of the mount above the motor's local datum, in millimetres.
pub(super) const MOUNT_Z: f32 = 26.;

/// Preserve opaque wire and section lines. Aluminum already carries a strong
/// value change across facets, so a lighter stroke suffices over shaded faces.
pub(super) fn edge_colour(renderer: &super::Renderer) -> [f32; 4] {
    let mut colour = renderer.edge_colour.get();
    if matches!(
        renderer.material.get(),
        super::MaterialPreset::Aluminum
            | super::MaterialPreset::BrushedAluminum
            | super::MaterialPreset::AnodizedBlack
            | super::MaterialPreset::KnurledSteel
    ) && renderer.faces.get()
        && !renderer.ghost.get()
        && !renderer.section_active()
    {
        colour[3] = 0.24;
    }
    colour
}

/// Keep the common floor and only stamp per-part contact patches for solids
/// actually resting near `lo[2]` so elevated sub-bodies (e.g. bosses sitting
/// above a bracket plate) never project floating black dots onto the floor below.
/// The reference motor and its plate intentionally share a footprint.
/// Built from precomputed per-entity AABBs to avoid scanning all vertices.
pub(super) fn shadow_quads_from_bounds(
    part_bounds: &[([f32; 3], [f32; 3])],
    (lo, hi): (P, P),
    z_up: bool,
    reference: bool,
) -> Vec<Vertex> {
    let mut quads = Vec::new();
    if z_up && reference {
        quads.extend(footprint(
            [3., 1., -40. - MOUNT_Z],
            [42., 39.],
            [0., 0., 1.],
            true,
        ));
    } else if z_up && part_bounds.len() > 1 {
        let floor_tol = ((hi[2] - lo[2]).max(0.0) * 0.02).clamp(0.05, 1.0);
        for &(mut min, max) in part_bounds {
            if min[2] <= lo[2] + floor_tol {
                min[2] = lo[2];
                quads.extend(shadow(min, max, true));
            }
        }
        if quads.is_empty() {
            quads.extend(shadow(lo, hi, true));
        }
    } else {
        quads.extend(shadow(lo, hi, z_up));
    }
    quads
}

pub(super) fn shadows_from_bounds(
    device: &wgpu::Device,
    part_bounds: &[([f32; 3], [f32; 3])],
    bounds: (P, P),
    z_up: bool,
    reference: bool,
) -> (wgpu::Buffer, u32) {
    use wgpu::util::DeviceExt as _;
    let quads = shadow_quads_from_bounds(part_bounds, bounds, z_up, reference);
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("cadio contact shadows"),
        contents: bytemuck::cast_slice(&quads),
        usage: wgpu::BufferUsages::VERTEX,
    });
    (buffer, quads.len() as u32)
}

fn shadow(mut bounds_min: [f32; 3], mut bounds_max: [f32; 3], z_up: bool) -> [Vertex; 6] {
    if z_up {
        bounds_min.swap(1, 2);
        bounds_max.swap(1, 2);
    }
    let cx = (bounds_min[0] + bounds_max[0]) * 0.5;
    let cz = (bounds_min[2] + bounds_max[2]) * 0.5;
    let rx = ((bounds_max[0] - bounds_min[0]) * 0.5).max(0.25);
    let rz = ((bounds_max[2] - bounds_min[2]) * 0.5).max(0.25);
    let eps = (rx.max(rz) * 0.001).clamp(0.001, 0.02);
    let y = bounds_min[1].min(0.0) - eps;
    if z_up {
        let lift = (rx.max(rz) * 0.026).clamp(eps, 0.6);
        return footprint(
            [cx + rx * 0.1, cz + rz * 0.08, y - lift],
            [rx * 1.94, rz * 1.97],
            [0., 0., 1.],
            true,
        );
    }
    let pad = (rx.max(rz) * 0.60).max(0.45);
    footprint(
        [cx, y, cz],
        [rx + pad, rz + pad],
        [rx / (rx + pad), rz / (rz + pad), 0.],
        false,
    )
}

fn footprint([x, y, z]: P, [qx, qz]: [f32; 2], inner: P, z_up: bool) -> [Vertex; 6] {
    let corner = |dx: f32, dz: f32, u: f32, v: f32| Vertex {
        position: if z_up {
            [x + dx, y + dz, z]
        } else {
            [x + dx, y, z + dz]
        },
        normal: [u, v, 0.0],
        id: 0,
        other: inner,
        side: 0.0,
        edge_id: 0,
    };
    let p0 = corner(-qx, -qz, -1.0, -1.0);
    let p1 = corner(-qx, qz, -1.0, 1.0);
    let p2 = corner(qx, qz, 1.0, 1.0);
    let p3 = corner(qx, -qz, 1.0, -1.0);
    // Switching the ground from XZ to XY reverses the winding.
    if z_up {
        [p0, p2, p1, p0, p3, p2]
    } else {
        [p0, p1, p2, p0, p2, p3]
    }
}

type P = [f32; 3];
fn tri(out: &mut Vec<Vertex>, points: [P; 3], color: P) {
    let [a, b, c] = points;
    let normal = normalize(cross(sub(b, a), sub(c, a)));
    for position in points {
        out.push(Vertex {
            position,
            normal,
            id: 0,
            other: color,
            side: 0.,
            edge_id: 0,
        });
    }
}
fn prism(out: &mut Vec<Vertex>, ring: &[[f32; 2]], origin: P, height: f32, color: P) {
    let [x, y, z] = origin;
    let base = z - MOUNT_Z - height * 0.5;
    let top = base + height;
    for (i, [u, v]) in ring.iter().copied().enumerate() {
        let [r, s] = ring[(i + 1) % ring.len()];
        let (a, b, c, d) = (
            [x + u, y + v, base],
            [x + r, y + s, base],
            [x + r, y + s, top],
            [x + u, y + v, top],
        );
        for points in [
            [a, b, c],
            [a, c, d],
            [[x, y, top], d, c],
            [[x, y, base], b, a],
        ] {
            tri(out, points, color)
        }
    }
}
pub(super) fn motor(out: &mut Vec<Vertex>) {
    let dark = [0.034, 0.037, 0.042];
    let alloy = [0.533, 0.552, 0.584];
    let black = [0.012, 0.014, 0.016];
    let mut slab = |w: f32, z: f32, h: f32, k: f32, color| {
        let a = w * 0.5;
        let b = a - k;
        prism(
            out,
            &[
                [-b, -a],
                [b, -a],
                [a, -b],
                [a, b],
                [b, a],
                [-b, a],
                [-a, b],
                [-a, -b],
            ],
            [0., 0., z],
            h,
            color,
        )
    };
    slab(42., -20., 27., 4.7, dark);
    for i in 0..6 {
        slab(
            42.04,
            -31. + i as f32 * 4.5,
            0.13,
            4.7,
            [0.025, 0.027, 0.030],
        )
    }
    slab(42.2, -3.5, 7., 3.9, alloy);
    slab(42., -36., 6., 4.4, [0.085, 0.089, 0.100]);
    slab(42., -7.3, 0.5, 4., black);
    let mut shaft = |x: f32, y: f32, r: f32, h: f32, z: f32, n: usize, color| {
        let ring = (0..n)
            .map(|i| {
                let (s, c) = (std::f32::consts::TAU * i as f32 / n as f32).sin_cos();
                [r * c, r * s]
            })
            .collect::<Vec<_>>();
        prism(out, &ring, [x, y, z], h, color);
    };
    for (r, h, z, tint) in [
        (17., 0.3, 0.06, [0.279, 0.292, 0.305]),
        (16.6, 0.28, 0.15, alloy),
        (11., 2., 1., alloy),
        (7.7, 0.25, 2., dark),
        (6.8, 0.28, 2.1, black),
        (5., 0.4, 2.1, alloy),
        (3.7, 0.4, 2.3, dark),
        (2.5, 12., 8., [0.760, 0.776, 0.791]),
        (1.05, 0.04, 14.03, dark),
    ] {
        shaft(0., 0., r, h, z, 96, tint);
    }
    for x in [-15.5, 15.5] {
        for y in [-15.5, 15.5] {
            shaft(x, y, 2.05, 0.09, 0.05, 36, dark);
            shaft(x, y, 1.65, 0.09, 0.1, 36, [0.175, 0.184, 0.191]);
            shaft(x, y, 1., 0.12, 0.15, 6, black);
        }
    }
    prism(
        out,
        &[[-2.5, -6.], [2.5, -6.], [2.5, 6.], [-2.5, 6.]],
        [22., 0., -34.],
        5.,
        black,
    );
    for (i, tint) in [
        dark,
        [0.85, 0.19, 0.01],
        [0.04, 0.22, 0.7],
        [0.71, 0.03, 0.01],
    ]
    .into_iter()
    .enumerate()
    {
        let point = |u: f32, k: usize| {
            let (s, c) = (std::f32::consts::TAU * k as f32 / 10.).sin_cos();
            [
                24. + (13. + i as f32 * 0.5) * u,
                1.7 * i as f32 - 2.6 - u + 0.76 * c,
                -60. - 7. * u * u * u + 0.76 * s,
            ]
        };
        for j in 0..16 {
            for k in 0..10 {
                let u = j as f32 / 16.;
                let v = u + 1. / 16.;
                let (a, b, c, d) = (point(u, k), point(u, k + 1), point(v, k + 1), point(v, k));
                tri(out, [a, b, c], tint);
                tri(out, [a, c, d], tint);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::shadow_quads_from_bounds;

    #[test]
    fn elevated_sub_bodies_do_not_stamp_floor_shadow_blobs() {
        // Base L-bracket resting on z = 0..6 plus 4 elevated top bosses at z = 6..14.
        let plate = ([-30.0, -30.0, 0.0], [30.0, 30.0, 6.0]);
        let bosses = [
            ([-18.0, -18.0, 6.0], [-12.0, -12.0, 14.0]),
            ([12.0, -18.0, 6.0], [18.0, -12.0, 14.0]),
            ([-18.0, 12.0, 6.0], [-12.0, 18.0, 14.0]),
            ([12.0, 12.0, 6.0], [18.0, 18.0, 14.0]),
        ];
        let mut parts = vec![plate];
        parts.extend_from_slice(&bosses);
        let quads = shadow_quads_from_bounds(
            &parts,
            ([-30.0, -30.0, 0.0], [30.0, 30.0, 14.0]),
            true,
            false,
        );
        assert_eq!(
            quads.len(),
            6,
            "only the floor-resting plate should stamp a contact shadow quad"
        );
    }

    #[test]
    fn separated_floor_resting_solids_each_get_a_contact_shadow() {
        let left = ([-40.0, -10.0, 0.0], [-10.0, 10.0, 20.0]);
        let right = ([10.0, -10.0, 0.1], [40.0, 10.0, 20.0]);
        let elevated = ([15.0, -5.0, 20.0], [35.0, 5.0, 30.0]);
        let quads = shadow_quads_from_bounds(
            &[left, right, elevated],
            ([-40.0, -10.0, 0.0], [40.0, 10.0, 30.0]),
            true,
            false,
        );
        assert_eq!(
            quads.len(),
            12,
            "both floor-resting parts should stamp contact shadows while elevated cap does not"
        );
    }
}
