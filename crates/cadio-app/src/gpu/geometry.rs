//! Mesh, band, section-cap, and 3D viewport gizmo tessellation plus vector math helpers.

use super::*;

/// One polygon as triangles, with the polygon's own normal.
/// The outward normal of a point on a cylinder about `origin` along `axis`: radial, so a trimmed
/// patch of that cylinder shades as the curve it is rather than as one flat facet.
pub fn radial_normal(
    point: cadio_viewer::Vec3,
    origin: cadio_viewer::Vec3,
    axis: cadio_viewer::Vec3,
) -> Option<[f32; 3]> {
    let radial = point - origin;
    let along = axis * radial.dot(axis);
    let outward = radial - along;
    outward
        .normalize()
        .map(|normal| [normal.x, normal.y, normal.z])
}

pub(super) fn push_entity_faces(
    vertices: &mut Vec<Vertex>,
    entity: &cadio_viewer::SceneEntity,
    visible: u32,
) {
    // Only build a per-face vertex normal table when an entity carries axis-free triangulated
    // surfaces (fillets/tori, spheres, revolutions, NURBS) so shared vertices interpolate smoothly
    // within each face without crossing sharp crease boundaries between distinct face owners.
    let mut tri_count = 0usize;
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for (piece, ring) in entity.faces.iter().enumerate() {
        let axis = entity.face_axes.get(piece).copied().flatten();
        if axis.is_none() && ring.len() == 3 && ring.iter().all(|point| point.is_finite()) {
            tri_count += 1;
            for p in ring {
                min[0] = min[0].min(p.x);
                min[1] = min[1].min(p.y);
                min[2] = min[2].min(p.z);
                max[0] = max[0].max(p.x);
                max[1] = max[1].max(p.y);
                max[2] = max[2].max(p.z);
            }
        }
    }
    let smoothed_normals = if tri_count > 0 {
        let diag =
            ((max[0] - min[0]).powi(2) + (max[1] - min[1]).powi(2) + (max[2] - min[2]).powi(2))
                .sqrt();
        let inv_cell = 1.0 / (diag * 1.0e-5).max(1.0e-6);
        let mut keys: Vec<((usize, [i64; 3]), u32)> = Vec::with_capacity(tri_count * 3);
        let mut area_normals: Vec<[f32; 3]> = Vec::with_capacity(tri_count);
        let mut tri_idx = 0u32;
        for (piece, ring) in entity.faces.iter().enumerate() {
            let axis = entity.face_axes.get(piece).copied().flatten();
            if axis.is_some() || ring.len() != 3 || !ring.iter().all(|point| point.is_finite()) {
                continue;
            }
            let owner = entity.face_owners.get(piece).copied().unwrap_or(piece);
            let a = [ring[0].x, ring[0].y, ring[0].z];
            let b = [ring[1].x, ring[1].y, ring[1].z];
            let c = [ring[2].x, ring[2].y, ring[2].z];
            let area_n = cross(sub(b, a), sub(c, a));
            let valid = dot(area_n, area_n) > 1.0e-20;
            area_normals.push(if valid { area_n } else { [0.0; 3] });
            let base_slot = tri_idx * 3;
            if valid {
                for (corner, p) in [a, b, c].into_iter().enumerate() {
                    let key = (
                        owner,
                        [
                            (p[0] * inv_cell).round() as i64,
                            (p[1] * inv_cell).round() as i64,
                            (p[2] * inv_cell).round() as i64,
                        ],
                    );
                    keys.push((key, base_slot + corner as u32));
                }
            }
            tri_idx += 1;
        }
        keys.sort_unstable_by_key(|(k, _)| *k);
        let mut smoothed = vec![[0.0f32; 3]; (tri_idx as usize) * 3];
        for run in keys.chunk_by(|a, b| a.0 == b.0) {
            let mut sum = [0.0f32; 3];
            for &(_, slot) in run {
                let n = area_normals[(slot / 3) as usize];
                sum[0] += n[0];
                sum[1] += n[1];
                sum[2] += n[2];
            }
            if dot(sum, sum) > 1.0e-18 {
                let unit = normalize(sum);
                for &(_, slot) in run {
                    smoothed[slot as usize] = unit;
                }
            }
        }
        Some(smoothed)
    } else {
        None
    };

    let mut tri_idx = 0usize;
    for (piece, ring) in entity.faces.iter().enumerate() {
        let owner = entity.face_owners.get(piece).copied().unwrap_or(piece);
        let axis = entity.face_axes.get(piece).copied().flatten();
        let id = pack(visible, owner);
        if axis.is_none()
            && ring.len() == 3
            && ring.iter().all(|point| point.is_finite())
            && let Some(ref smoothed) = smoothed_normals
        {
            let flat = newell(ring);
            let base = tri_idx * 3;
            tri_idx += 1;
            for (corner, point) in ring.iter().enumerate() {
                let position = [point.x, point.y, point.z];
                let candidate = smoothed[base + corner];
                let normal = if dot(candidate, flat) > 0.25 {
                    candidate
                } else {
                    flat
                };
                vertices.push(Vertex {
                    position,
                    normal,
                    id,
                    other: position,
                    side: 0.0,
                    edge_id: 0,
                });
            }
        } else {
            push_polygon(vertices, ring, id, axis);
        }
    }
}

pub(super) fn push_polygon(
    vertices: &mut Vec<Vertex>,
    ring: &[cadio_viewer::Vec3],
    id: u32,
    axis: Option<(cadio_viewer::Vec3, cadio_viewer::Vec3)>,
) {
    // The CPU frame drops an outline it cannot project; the GPU has to drop it too, or one
    // point that is not finite rasterises as a triangle across the whole target.
    if ring.len() < 3 || !ring.iter().all(|point| point.is_finite()) {
        return;
    }
    let flat = newell(ring);
    for index in 1..ring.len() - 1 {
        for point in [ring[0], ring[index], ring[index + 1]] {
            let position = [point.x, point.y, point.z];
            // A trimmed piece of a cylinder is a ring of points but not a plane: its normal is
            // radial from the axis, so the patch shades as the curved surface it is instead of
            // as one flat facet.
            let normal = match axis {
                Some((origin, direction)) => radial_normal(point, origin, direction)
                    .map(|rn| {
                        if dot(rn, flat) < 0.0 {
                            [-rn[0], -rn[1], -rn[2]]
                        } else {
                            rn
                        }
                    })
                    .unwrap_or(flat),
                None => flat,
            };
            vertices.push(Vertex {
                position,
                normal,
                id,
                other: position,
                side: 0.0,
                edge_id: 0,
            });
        }
    }
}

/// Push a single edge segment as two screen-space-expanded triangles (6 vertices).
#[inline]
fn push_segment(
    vertices: &mut Vec<Vertex>,
    start: cadio_viewer::Vec3,
    end: cadio_viewer::Vec3,
    id: u32,
    edge_id: u32,
) {
    let line = |point: cadio_viewer::Vec3, other: cadio_viewer::Vec3, side: f32| Vertex {
        position: [point.x, point.y, point.z],
        normal: [0.0, 0.0, 1.0],
        id,
        other: [other.x, other.y, other.z],
        side,
        edge_id,
    };
    for (point, other, side) in [
        (start, end, -1.0),
        (start, end, 1.0),
        (end, start, -1.0),
        (start, end, -1.0),
        (end, start, -1.0),
        (end, start, 1.0),
    ] {
        vertices.push(line(point, other, side));
    }
}

/// Sample a [`cadio_viewer::SceneCurve`] directly into `vertices` without intermediate `Vec` allocations.
pub(super) fn push_curve(
    vertices: &mut Vec<Vertex>,
    curve: &cadio_viewer::SceneCurve,
    camera: &cadio_viewer::CameraState,
    viewport: cadio_viewer::Viewport,
    id: u32,
    edge_id: u32,
) {
    match *curve {
        cadio_viewer::SceneCurve::Line { from, to } => {
            if from.is_finite() && to.is_finite() {
                push_segment(vertices, from, to, id, edge_id);
            }
        }
        cadio_viewer::SceneCurve::Arc {
            centre,
            normal,
            radius,
            start,
            span,
        } => {
            if !centre.is_finite()
                || !normal.is_finite()
                || !radius.is_finite()
                || !start.is_finite()
                || !span.is_finite()
            {
                return;
            }
            let segments = curve.segments(camera, viewport).max(1);
            let axis = normalize([normal.x, normal.y, normal.z]);
            let (u, v) = basis(axis);
            let inv = span / (segments as f32);
            let at = |i: usize| {
                let (sin, cos) = (start + inv * (i as f32)).sin_cos();
                cadio_viewer::Vec3::new(
                    centre.x + radius * (cos * u[0] + sin * v[0]),
                    centre.y + radius * (cos * u[1] + sin * v[1]),
                    centre.z + radius * (cos * u[2] + sin * v[2]),
                )
            };
            vertices.reserve(segments * 6);
            let mut prev = at(0);
            for i in 1..=segments {
                let next = at(i);
                push_segment(vertices, prev, next, id, edge_id);
                prev = next;
            }
        }
        cadio_viewer::SceneCurve::Ellipse { .. } => {
            let points = curve.sampled(camera, viewport);
            push_line(vertices, &points, id, edge_id);
        }
    }
}

/// One polyline as two triangles per segment: a line has no width in wgpu, so each corner
/// carries the segment's other end and its side, and the shader expands it.
pub(super) fn push_line(
    vertices: &mut Vec<Vertex>,
    points: &[cadio_viewer::Vec3],
    id: u32,
    edge_id: u32,
) {
    if points.len() < 2 || !points.iter().all(|point| point.is_finite()) {
        return;
    }
    vertices.reserve((points.len() - 1) * 6);
    for pair in points.windows(2) {
        push_segment(vertices, pair[0], pair[1], id, edge_id);
    }
}

/// One curved band, as triangles whose normals are the surface's own radial directions.
///
/// The normals are evaluated from the surface, not from the triangle: that is the whole point
/// of moving this to the GPU. Each corner gets the normal the wall really has there, so the
/// fragment shader's interpolation shades the wall continuously even across a piece boundary.
/// A band's triangles, as position and normal, in the order they must be wound for the side the
/// material is on.
///
/// Split out from the vertex upload so the geometry can be asked which way its triangles face
/// without a GPU: the material's side is a fact about the model, and a triangle whose right-hand
/// normal points the other way is a face drawn inside out — the reason a back-face cull could not be
/// switched on before this existed. The winding is *measured* (the quad's own normal against the
/// radial the material lies on), not derived from a convention about handedness.
pub fn band_vertices(band: &cadio_viewer::SceneBand, segments: usize) -> Vec<([f32; 3], [f32; 3])> {
    let finite = |point: cadio_viewer::Vec3| point.is_finite();
    if !finite(band.low)
        || !finite(band.high)
        || !finite(band.normal)
        || !band.low_radius.is_finite()
        || !band.high_radius.is_finite()
        || !band.start.is_finite()
        || !band.span.is_finite()
    {
        return Vec::new();
    }
    let segments = segments.clamp(8, 512);
    let axis = normalize([band.normal.x, band.normal.y, band.normal.z]);
    let (u, v) = basis(axis);
    let at = |centre: cadio_viewer::Vec3, radius: f32, angle: f32| {
        let (sin, cos) = angle.sin_cos();
        [
            centre.x + radius * (cos * u[0] + sin * v[0]),
            centre.y + radius * (cos * u[1] + sin * v[1]),
            centre.z + radius * (cos * u[2] + sin * v[2]),
        ]
    };
    let low_centre = [band.low.x, band.low.y, band.low.z];
    let high_centre = [band.high.x, band.high.y, band.high.z];
    // Radial from the axis, pointed the way the material's outside is: out for a boss, in for a bore.
    let radial_at = |point: [f32; 3], centre: [f32; 3]| {
        let out = sub(point, centre);
        let across = sub(out, scale(axis, dot(out, axis)));
        let radial = normalize(across);
        if band.outward {
            radial
        } else {
            scale(radial, -1.0)
        }
    };
    let mut triangles: Vec<([f32; 3], [f32; 3])> = Vec::with_capacity(segments * 6);
    for index in 0..segments {
        let a0 = band.start + band.span * index as f32 / segments as f32;
        let a1 = band.start + band.span * (index + 1) as f32 / segments as f32;
        let low0 = at(band.low, band.low_radius, a0);
        let low1 = at(band.low, band.low_radius, a1);
        let high0 = at(band.high, band.high_radius, a0);
        let high1 = at(band.high, band.high_radius, a1);
        let want = radial_at(low0, low_centre);
        let turns = cross(sub(low1, low0), sub(high1, low0));
        let corners = if dot(turns, want) > 0.0 {
            [
                (low0, low_centre),
                (low1, low_centre),
                (high1, high_centre),
                (low0, low_centre),
                (high1, high_centre),
                (high0, high_centre),
            ]
        } else {
            [
                (low0, low_centre),
                (high1, high_centre),
                (low1, low_centre),
                (low0, low_centre),
                (high0, high_centre),
                (high1, high_centre),
            ]
        };
        for (point, centre) in corners {
            triangles.push((point, radial_at(point, centre)));
        }
    }
    triangles
}

pub(super) fn push_band(
    vertices: &mut Vec<Vertex>,
    band: &cadio_viewer::SceneBand,
    id: u32,
    segments: usize,
) {
    let finite = |point: cadio_viewer::Vec3| point.is_finite();
    if !finite(band.low)
        || !finite(band.high)
        || !finite(band.normal)
        || !band.low_radius.is_finite()
        || !band.high_radius.is_finite()
        || !band.start.is_finite()
        || !band.span.is_finite()
    {
        return;
    }
    let segments = segments.clamp(8, 512);
    let axis = normalize([band.normal.x, band.normal.y, band.normal.z]);
    let (u, v) = basis(axis);
    let sign = if band.outward { 1.0 } else { -1.0 };
    let inv_segments = band.span / (segments as f32);
    let eval = |index: usize| {
        let (sin, cos) = (band.start + inv_segments * (index as f32)).sin_cos();
        let radial = [
            cos * u[0] + sin * v[0],
            cos * u[1] + sin * v[1],
            cos * u[2] + sin * v[2],
        ];
        let low = [
            band.low.x + band.low_radius * radial[0],
            band.low.y + band.low_radius * radial[1],
            band.low.z + band.low_radius * radial[2],
        ];
        let high = [
            band.high.x + band.high_radius * radial[0],
            band.high.y + band.high_radius * radial[1],
            band.high.z + band.high_radius * radial[2],
        ];
        let normal = [radial[0] * sign, radial[1] * sign, radial[2] * sign];
        (low, high, normal)
    };
    vertices.reserve(segments * 6);
    let mut prev = eval(0);
    for index in 0..segments {
        let next = eval(index + 1);
        let (low0, high0, n0) = prev;
        let (low1, high1, n1) = next;
        let turns = cross(sub(low1, low0), sub(high1, low0));
        let corners = if dot(turns, n0) > 0.0 {
            [
                (low0, n0),
                (low1, n1),
                (high1, n1),
                (low0, n0),
                (high1, n1),
                (high0, n0),
            ]
        } else {
            [
                (low0, n0),
                (high1, n1),
                (low1, n1),
                (low0, n0),
                (high0, n0),
                (high1, n1),
            ]
        };
        for (position, normal) in corners {
            vertices.push(Vertex {
                position,
                normal,
                id,
                other: position,
                side: 0.0,
                edge_id: 0,
            });
        }
        prev = next;
    }
}

/// Two unit vectors across an axis.
pub(super) fn basis(axis: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let helper = if axis[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let u = normalize(cross(axis, helper));
    let v = cross(axis, u);
    (u, v)
}

pub(super) fn mesh_bounds(vertices: &[Vertex]) -> ([f32; 3], [f32; 3]) {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for vertex in vertices {
        for i in 0..3 {
            min[i] = min[i].min(vertex.position[i]);
            max[i] = max[i].max(vertex.position[i]);
        }
    }
    if !min[0].is_finite() {
        ([0.0; 3], [0.0; 3])
    } else {
        (min, max)
    }
}

pub(super) fn section_cap_quad(
    plane: [f32; 4],
    bounds_min: [f32; 3],
    bounds_max: [f32; 3],
    entity_index: u32,
) -> [Vertex; 6] {
    let len = (plane[0] * plane[0] + plane[1] * plane[1] + plane[2] * plane[2])
        .sqrt()
        .max(1.0e-6);
    let n = [plane[0] / len, plane[1] / len, plane[2] / len];
    let w = plane[3] / len;
    let center = [
        (bounds_min[0] + bounds_max[0]) * 0.5,
        (bounds_min[1] + bounds_max[1]) * 0.5,
        (bounds_min[2] + bounds_max[2]) * 0.5,
    ];
    let diag = sub(bounds_max, bounds_min);
    let radius = (0.5 * dot(diag, diag).sqrt()).max(1.0);
    let signed = dot(center, n) + w;
    let origin = sub(center, scale(n, signed));
    let (u, v) = basis(n);
    let half = radius * 3.0;
    let pitch = (radius / 18.0).max(0.05);
    let corner = |su: f32, sv: f32| {
        let pos = add(origin, add(scale(u, su * half), scale(v, sv * half)));
        Vertex {
            position: pos,
            normal: n,
            id: entity_index,
            other: pos,
            side: pitch,
            edge_id: 0,
        }
    };
    let p0 = corner(-1.0, -1.0);
    let p1 = corner(1.0, -1.0);
    let p2 = corner(1.0, 1.0);
    let p3 = corner(-1.0, 1.0);
    [p0, p1, p2, p0, p2, p3]
}

/// Returns `true` when the axis-aligned bounding box straddles or touches `plane`.
pub(super) fn aabb_crosses_plane(
    plane: [f32; 4],
    bounds_min: [f32; 3],
    bounds_max: [f32; 3],
) -> bool {
    let mut min_d = f32::INFINITY;
    let mut max_d = f32::NEG_INFINITY;
    for &x in &[bounds_min[0], bounds_max[0]] {
        for &y in &[bounds_min[1], bounds_max[1]] {
            for &z in &[bounds_min[2], bounds_max[2]] {
                let d = plane[0] * x + plane[1] * y + plane[2] * z + plane[3];
                min_d = min_d.min(d);
                max_d = max_d.max(d);
            }
        }
    }
    min_d <= 1.0e-4 && max_d >= -1.0e-4
}

pub(super) fn gizmo_display_colour(primitive: &GizmoPrimitive) -> [f32; 4] {
    let [r, g, b, a] = primitive.colour;
    let lift = if primitive.active {
        0.28
    } else if primitive.hovered {
        0.14
    } else {
        0.0
    };
    [
        r + (1.0 - r) * lift,
        g + (1.0 - g) * lift,
        b + (1.0 - b) * lift,
        a,
    ]
}

pub(super) fn push_oriented_tri(
    out: &mut Vec<GizmoVertex>,
    a: ([f32; 3], [f32; 3]),
    b: ([f32; 3], [f32; 3]),
    c: ([f32; 3], [f32; 3]),
    want_outward: [f32; 3],
    colour: [f32; 4],
) {
    let turns = cross(sub(b.0, a.0), sub(c.0, a.0));
    let tri = if dot(turns, want_outward) >= 0.0 {
        [a, b, c]
    } else {
        [a, c, b]
    };
    for (position, normal) in tri {
        out.push(GizmoVertex {
            position,
            normal,
            colour,
        });
    }
}

pub(super) fn push_oriented_quad(
    out: &mut Vec<GizmoVertex>,
    a: ([f32; 3], [f32; 3]),
    b: ([f32; 3], [f32; 3]),
    c: ([f32; 3], [f32; 3]),
    d: ([f32; 3], [f32; 3]),
    want_outward: [f32; 3],
    colour: [f32; 4],
) {
    push_oriented_tri(out, a, b, c, want_outward, colour);
    push_oriented_tri(out, a, c, d, want_outward, colour);
}

pub(super) fn tessellate_uv_sphere(
    out: &mut Vec<GizmoVertex>,
    center: [f32; 3],
    radius: f32,
    sectors: usize,
    rings: usize,
    colour: [f32; 4],
) {
    if !center.iter().all(|v| v.is_finite()) || !radius.is_finite() || radius <= 1.0e-5 {
        return;
    }
    let sectors = sectors.max(6);
    let rings = rings.max(4);
    let point_at = |phi: f32, theta: f32| -> ([f32; 3], [f32; 3]) {
        let (sin_p, cos_p) = phi.sin_cos();
        let (sin_t, cos_t) = theta.sin_cos();
        let n = [sin_p * cos_t, cos_p, sin_p * sin_t];
        (add(center, scale(n, radius)), n)
    };
    let north = (add(center, [0.0, radius, 0.0]), [0.0, 1.0, 0.0]);
    let south = (add(center, [0.0, -radius, 0.0]), [0.0, -1.0, 0.0]);

    for j in 0..rings {
        let phi0 = std::f32::consts::PI * (j as f32) / (rings as f32);
        let phi1 = std::f32::consts::PI * ((j + 1) as f32) / (rings as f32);
        for i in 0..sectors {
            let t0 = std::f32::consts::TAU * (i as f32) / (sectors as f32);
            let t1 = std::f32::consts::TAU * ((i + 1) as f32) / (sectors as f32);
            if j == 0 {
                let p1 = point_at(phi1, t0);
                let p2 = point_at(phi1, t1);
                let want = normalize(add(north.1, add(p1.1, p2.1)));
                push_oriented_tri(out, north, p1, p2, want, colour);
            } else if j + 1 == rings {
                let p0 = point_at(phi0, t0);
                let p1 = point_at(phi0, t1);
                let want = normalize(add(south.1, add(p0.1, p1.1)));
                push_oriented_tri(out, p0, south, p1, want, colour);
            } else {
                let a = point_at(phi0, t0);
                let b = point_at(phi0, t1);
                let c = point_at(phi1, t1);
                let d = point_at(phi1, t0);
                let want = normalize(add(add(a.1, b.1), add(c.1, d.1)));
                push_oriented_quad(out, a, b, c, d, want, colour);
            }
        }
    }
}

pub(super) struct ArrowSpec {
    origin: [f32; 3],
    axis: [f32; 3],
    length: f32,
    shaft_radius: f32,
    head_length: f32,
    head_radius: f32,
    anchor_radius: f32,
}

pub(super) fn tessellate_arrow(out: &mut Vec<GizmoVertex>, spec: &ArrowSpec, colour: [f32; 4]) {
    if !spec.origin.iter().all(|v| v.is_finite())
        || !spec.axis.iter().all(|v| v.is_finite())
        || !spec.length.is_finite()
        || !spec.shaft_radius.is_finite()
        || !spec.head_length.is_finite()
        || !spec.head_radius.is_finite()
        || !spec.anchor_radius.is_finite()
        || spec.length <= 1.0e-5
        || dot(spec.axis, spec.axis) <= 1.0e-10
    {
        return;
    }
    let axis = normalize(spec.axis);
    let (u, v) = basis(axis);
    let radial = |angle: f32| {
        let (sin, cos) = angle.sin_cos();
        add(scale(u, cos), scale(v, sin))
    };
    let head_len = spec.head_length.max(0.0).min(spec.length);
    let shaft_len = (spec.length - head_len).max(0.0);
    let s_rad = spec.shaft_radius.max(0.0);
    let h_rad = spec.head_radius.max(0.0);
    let a_rad = spec.anchor_radius.max(0.0);

    if a_rad > 1.0e-5 {
        tessellate_uv_sphere(out, spec.origin, a_rad, 14, 8, colour);
    }

    if shaft_len > 1.0e-5 && s_rad > 1.0e-5 {
        const SHAFT_SEGS: usize = 20;
        let p_start = spec.origin;
        let p_end = add(spec.origin, scale(axis, shaft_len));
        let neg_axis = scale(axis, -1.0);
        for i in 0..SHAFT_SEGS {
            let a0 = std::f32::consts::TAU * (i as f32) / (SHAFT_SEGS as f32);
            let a1 = std::f32::consts::TAU * ((i + 1) as f32) / (SHAFT_SEGS as f32);
            let r0 = radial(a0);
            let r1 = radial(a1);
            let s0 = add(p_start, scale(r0, s_rad));
            let s1 = add(p_start, scale(r1, s_rad));
            let e0 = add(p_end, scale(r0, s_rad));
            let e1 = add(p_end, scale(r1, s_rad));
            let want = normalize(add(r0, r1));
            push_oriented_quad(out, (s0, r0), (s1, r1), (e1, r1), (e0, r0), want, colour);
            if a_rad <= 1.0e-5 {
                push_oriented_tri(
                    out,
                    (p_start, neg_axis),
                    (s1, neg_axis),
                    (s0, neg_axis),
                    neg_axis,
                    colour,
                );
            }
        }
    }

    if head_len > 1.0e-5 && h_rad > 1.0e-5 {
        const HEAD_SEGS: usize = 24;
        let base_center = add(spec.origin, scale(axis, shaft_len));
        let tip = add(spec.origin, scale(axis, spec.length));
        let neg_axis = scale(axis, -1.0);
        for i in 0..HEAD_SEGS {
            let a0 = std::f32::consts::TAU * (i as f32) / (HEAD_SEGS as f32);
            let a1 = std::f32::consts::TAU * ((i + 1) as f32) / (HEAD_SEGS as f32);
            let am = 0.5 * (a0 + a1);
            let r0 = radial(a0);
            let r1 = radial(a1);
            let rm = radial(am);
            let b0 = add(base_center, scale(r0, h_rad));
            let b1 = add(base_center, scale(r1, h_rad));
            let n0 = normalize(add(scale(r0, head_len), scale(axis, h_rad)));
            let n1 = normalize(add(scale(r1, head_len), scale(axis, h_rad)));
            let nm = normalize(add(scale(rm, head_len), scale(axis, h_rad)));
            push_oriented_tri(out, (b0, n0), (b1, n1), (tip, nm), nm, colour);
            push_oriented_tri(
                out,
                (base_center, neg_axis),
                (b1, neg_axis),
                (b0, neg_axis),
                neg_axis,
                colour,
            );
        }
    }
}

pub(super) struct RingSpec {
    center: [f32; 3],
    axis: [f32; 3],
    major_radius: f32,
    tube_radius: f32,
    sweep: Option<(f32, f32)>,
}

pub(super) fn tessellate_ring(
    out: &mut Vec<GizmoVertex>,
    sweep_out: &mut Vec<GizmoVertex>,
    spec: &RingSpec,
    colour: [f32; 4],
) {
    if !spec.center.iter().all(|v| v.is_finite())
        || !spec.axis.iter().all(|v| v.is_finite())
        || !spec.major_radius.is_finite()
        || !spec.tube_radius.is_finite()
        || spec.major_radius <= 1.0e-5
        || spec.tube_radius <= 1.0e-5
        || dot(spec.axis, spec.axis) <= 1.0e-10
    {
        return;
    }
    let axis = normalize(spec.axis);
    let (u, v) = basis(axis);
    const MAJOR_SEGS: usize = 48;
    const MINOR_SEGS: usize = 14;
    let point_at = |phi: f32, psi: f32| -> ([f32; 3], [f32; 3]) {
        let (sin_phi, cos_phi) = phi.sin_cos();
        let rad = add(scale(u, cos_phi), scale(v, sin_phi));
        let ring_center = add(spec.center, scale(rad, spec.major_radius));
        let (sin_psi, cos_psi) = psi.sin_cos();
        let n = normalize(add(scale(rad, cos_psi), scale(axis, sin_psi)));
        (add(ring_center, scale(n, spec.tube_radius)), n)
    };
    for i in 0..MAJOR_SEGS {
        let phi0 = std::f32::consts::TAU * (i as f32) / (MAJOR_SEGS as f32);
        let phi1 = std::f32::consts::TAU * ((i + 1) as f32) / (MAJOR_SEGS as f32);
        for j in 0..MINOR_SEGS {
            let psi0 = std::f32::consts::TAU * (j as f32) / (MINOR_SEGS as f32);
            let psi1 = std::f32::consts::TAU * ((j + 1) as f32) / (MINOR_SEGS as f32);
            let a = point_at(phi0, psi0);
            let b = point_at(phi1, psi0);
            let c = point_at(phi1, psi1);
            let d = point_at(phi0, psi1);
            let want = normalize(add(add(a.1, b.1), add(c.1, d.1)));
            push_oriented_quad(out, a, b, c, d, want, colour);
        }
    }

    if let Some((start_rad, delta_rad)) = spec.sweep
        && start_rad.is_finite()
        && delta_rad.is_finite()
        && delta_rad.abs() > 1.0e-4
    {
        let steps = ((delta_rad.abs() / std::f32::consts::TAU) * 48.0)
            .ceil()
            .clamp(4.0, 96.0) as usize;
        for i in 0..steps {
            let a0 = start_rad + delta_rad * (i as f32 / steps as f32);
            let a1 = start_rad + delta_rad * ((i + 1) as f32 / steps as f32);
            let (s0, c0) = a0.sin_cos();
            let (s1, c1) = a1.sin_cos();
            let p0 = add(
                spec.center,
                scale(add(scale(u, c0), scale(v, s0)), spec.major_radius),
            );
            let p1 = add(
                spec.center,
                scale(add(scale(u, c1), scale(v, s1)), spec.major_radius),
            );
            for position in [spec.center, p0, p1] {
                sweep_out.push(GizmoVertex {
                    position,
                    normal: axis,
                    colour,
                });
            }
        }
    }
}

pub(super) fn tessellate_gizmo(
    primitive: &GizmoPrimitive,
    solid_out: &mut Vec<GizmoVertex>,
    sweep_out: &mut Vec<GizmoVertex>,
) {
    let colour = gizmo_display_colour(primitive);
    match primitive.kind {
        GizmoMeshKind::Arrow {
            origin,
            axis,
            length,
            shaft_radius,
            head_length,
            head_radius,
            anchor_radius,
        } => tessellate_arrow(
            solid_out,
            &ArrowSpec {
                origin,
                axis,
                length,
                shaft_radius,
                head_length,
                head_radius,
                anchor_radius,
            },
            colour,
        ),
        GizmoMeshKind::Hub { center, radius } => {
            tessellate_uv_sphere(solid_out, center, radius, 16, 10, colour);
        }
        GizmoMeshKind::Ring {
            center,
            axis,
            major_radius,
            tube_radius,
            sweep,
        } => tessellate_ring(
            solid_out,
            sweep_out,
            &RingSpec {
                center,
                axis,
                major_radius,
                tube_radius,
                sweep,
            },
            colour,
        ),
    }
}

pub(super) fn newell(ring: &[cadio_viewer::Vec3]) -> [f32; 3] {
    let mut normal = [0.0f32; 3];
    for index in 0..ring.len() {
        let current = ring[index];
        let next = ring[(index + 1) % ring.len()];
        normal[0] += (current.y - next.y) * (current.z + next.z);
        normal[1] += (current.z - next.z) * (current.x + next.x);
        normal[2] += (current.x - next.x) * (current.y + next.y);
    }
    normalize(normal)
}

/// Row-major into column-major: what a `mat4x4` uniform wants.
pub(super) fn transpose(matrix: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut out = [[0.0f32; 4]; 4];
    for row in 0..4 {
        for column in 0..4 {
            out[column][row] = matrix[row][column];
        }
    }
    out
}

pub(super) fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub(super) fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(super) fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(super) fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(super) fn normalize(v: [f32; 3]) -> [f32; 3] {
    let length = dot(v, v).sqrt();
    if length > 0.0 {
        [v[0] / length, v[1] / length, v[2] / length]
    } else {
        [0.0, 0.0, 1.0]
    }
}

pub(super) fn scale(v: [f32; 3], by: f32) -> [f32; 3] {
    [v[0] * by, v[1] * by, v[2] * by]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_struct_sizes_match_wgsl_layout() {
        assert_eq!(std::mem::size_of::<Vertex>(), 48);
        assert_eq!(std::mem::size_of::<GizmoVertex>(), 40);
        assert_eq!(std::mem::size_of::<GpuHighlight>(), 32);
        assert_eq!(std::mem::offset_of!(Uniforms, light_view_projection), 176);
        assert_eq!(std::mem::offset_of!(Uniforms, highlights), 240);
        assert_eq!(std::mem::size_of::<Uniforms>(), 2288);
    }

    #[test]
    fn gizmo_triangles_wind_outward() {
        let primitives = [
            GizmoPrimitive {
                kind: GizmoMeshKind::Arrow {
                    origin: [0.0, 0.0, 0.0],
                    axis: [1.0, 0.0, 0.0],
                    length: 2.0,
                    shaft_radius: 0.08,
                    head_length: 0.4,
                    head_radius: 0.2,
                    anchor_radius: 0.14,
                },
                colour: [1.0, 0.0, 0.0, 1.0],
                active: false,
                hovered: false,
            },
            GizmoPrimitive {
                kind: GizmoMeshKind::Hub {
                    center: [0.0, 0.0, 0.0],
                    radius: 0.2,
                },
                colour: [0.9, 0.9, 0.9, 1.0],
                active: false,
                hovered: false,
            },
            GizmoPrimitive {
                kind: GizmoMeshKind::Ring {
                    center: [0.0, 0.0, 0.0],
                    axis: [0.0, 0.0, 1.0],
                    major_radius: 1.5,
                    tube_radius: 0.06,
                    sweep: Some((0.0, std::f32::consts::FRAC_PI_2)),
                },
                colour: [0.0, 0.0, 1.0, 1.0],
                active: true,
                hovered: false,
            },
        ];
        let mut solid = Vec::new();
        let mut sweep = Vec::new();
        for p in &primitives {
            tessellate_gizmo(p, &mut solid, &mut sweep);
        }
        assert!(!solid.is_empty());
        assert!(!sweep.is_empty());
        for tri in solid.as_chunks::<3>().0 {
            let geom_n = cross(
                sub(tri[1].position, tri[0].position),
                sub(tri[2].position, tri[0].position),
            );
            let avg_n = add(add(tri[0].normal, tri[1].normal), tri[2].normal);
            assert!(
                dot(geom_n, avg_n) > 0.0,
                "gizmo triangle wound inward: geom={geom_n:?} avg={avg_n:?}"
            );
        }
    }

    #[test]
    fn pack_and_unpack_roundtrip_and_mask_face_index() {
        for (entity, face) in [(0u32, 0usize), (0, 7), (3, 42), (1024, 0xffff)] {
            let packed = pack(entity, face);
            assert_eq!(unpack(packed), (entity, face as u32));
            assert_eq!(unpack_pick(packed), Some((entity, face as u32)));
        }
        // High bits in `face` are masked to 16 bits and must not overflow into `entity`.
        let masked = pack(2, 0x1_0005);
        assert_eq!(unpack(masked), (2, 5));
        assert_eq!(unpack_pick(0), None);
        assert_eq!(unpack_pick(1), None);
    }

    #[test]
    fn gpu_highlight_encodes_kind_and_identity() {
        let face = GpuHighlight::from(Highlight {
            kind: HighlightKind::Face,
            entity: 1,
            index: 4,
            rgba: [0.1, 0.2, 0.3, 0.4],
        });
        assert_eq!(face.kind, 1);
        assert_eq!(face.identity, pack(1, 4));

        let edge = GpuHighlight::from(Highlight {
            kind: HighlightKind::Edge,
            entity: 2,
            index: 9,
            rgba: [0.5, 0.6, 0.7, 0.8],
        });
        assert_eq!(edge.kind, 2);
        assert_eq!(edge.identity, pack(2, 9));

        let whole = GpuHighlight::from(Highlight {
            kind: HighlightKind::Entity,
            entity: 3,
            index: 99,
            rgba: [0.9, 0.8, 0.7, 0.6],
        });
        assert_eq!(whole.kind, 3);
        assert_eq!(whole.identity, 4 << 16);
    }
}
