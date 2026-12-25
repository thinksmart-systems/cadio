//! Display geometry derived from a kernel body.
//!
//! The body is precise; the viewport needs rings. This module is the only place
//! the two meet, and it converts f64 to f32 exactly once, at the boundary. A
//! planar face is drawn as its own boundary; a curved face is drawn as strips
//! fine enough that the chord error stays under a share of its radius, so what is
//! on screen is a stated approximation of the model rather than the model.

use cadio_model::{Body, CurveDef, Sense, SurfaceDef};
use cadio_viewer::{Emphasis, EntityId, SceneEntity, Vec3};

/// The display entity for a kernel body.
pub fn entity(body: &Body, id: &str, visible: bool, placement: super::Placement) -> SceneEntity {
    display_entity(body, id, visible, placement, |_, _| {})
}

/// Resolve the viewport's sampled edge segment back to its source B-Rep edge.
pub(super) fn model_edge(body: &Body, placement: super::Placement, picked: usize) -> Option<usize> {
    let mut source = None;
    display_entity(body, "", true, placement, |model, rendered| {
        if rendered.contains(&picked) {
            source = Some(model);
        }
    });
    source
}

fn display_entity(
    body: &Body,
    id: &str,
    visible: bool,
    placement: super::Placement,
    mut edge_mapping: impl FnMut(usize, std::ops::Range<usize>),
) -> SceneEntity {
    let _guard = crate::trace::Guard::new(crate::trace::start(), "entity");
    // The kernel's triangulation of this body, computed the first time a face needs it: a cap with a
    // hole and a concave cap both need it, and asking the kernel once per face tessellated the whole
    // body once per face — 24 ms a frame on a seven-face plate in a debug build.
    let triangulated: std::cell::OnceCell<
        std::collections::BTreeMap<cadio_model::EntityId, Vec<cadio_kernel::Triangle>>,
    > = std::cell::OnceCell::new();
    let mut faces = Vec::new();
    // Which model face each drawn piece belongs to: a curved wall is many pieces, and a
    // pointer that lands on one of them has landed on the face.
    let mut face_owners = Vec::new();
    let mut face_axes: Vec<Option<(Vec3, Vec3)>> = Vec::new();
    let mut face_normals: Vec<Vec3> = Vec::new();
    // Which face each edge bounds, so the GPU's edge pass can draw the selected face's own
    // outline instead of guessing from the polygon boundaries. Also track per-face edge uses
    // (forward/reversed + pcurves) so smooth internal seams on freeform patches are omitted.
    let mut edge_of_face: std::collections::BTreeMap<cadio_model::EntityId, usize> =
        std::collections::BTreeMap::new();
    let mut edge_uses: std::collections::BTreeMap<
        cadio_model::EntityId,
        std::collections::BTreeMap<cadio_model::EntityId, EdgeSeamUse<'_>>,
    > = std::collections::BTreeMap::new();
    let mut bands = Vec::new();
    let mut band_owners = Vec::new();
    for shell in &body.shells {
        for (face_index, face) in shell.faces.iter().enumerate() {
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    edge_of_face.entry(coedge.edge).or_insert(face_index);
                    let entry = edge_uses
                        .entry(coedge.edge)
                        .or_default()
                        .entry(face.id)
                        .or_insert_with(|| EdgeSeamUse {
                            face,
                            fwd: 0,
                            rev: 0,
                            pcurves: Vec::new(),
                        });
                    match coedge.sense {
                        Sense::Forward => entry.fwd += 1,
                        Sense::Reversed => entry.rev += 1,
                    }
                    if let Some(pcurve) = coedge.pcurve.as_ref() {
                        entry.pcurves.push(pcurve);
                    }
                }
            }
            let first = faces.len();
            match body.surface(face.surface) {
                Some(SurfaceDef::Cylinder { .. }) | Some(SurfaceDef::Cone { .. }) => {
                    // A cylinder and a cone are both a band between the circles their
                    // boundary states; for a cone those radii differ, which is the whole
                    // difference. The band is carried as a band so the frame can decide how
                    // many pieces it needs on screen.
                    match bands_of(body, face) {
                        BandOutcome::Bands(face_bands) => {
                            for band in face_bands {
                                bands.push(band);
                                band_owners.push(face_index);
                            }
                        }
                        BandOutcome::NotABand => push_rings(
                            body,
                            face,
                            &mut faces,
                            &mut face_axes,
                            &mut face_normals,
                            &triangulated,
                            false,
                        ),
                        BandOutcome::DeferredToTriangulation => push_rings(
                            body,
                            face,
                            &mut faces,
                            &mut face_axes,
                            &mut face_normals,
                            &triangulated,
                            true,
                        ),
                    }
                }
                _ => push_rings(
                    body,
                    face,
                    &mut faces,
                    &mut face_axes,
                    &mut face_normals,
                    &triangulated,
                    false,
                ),
            }
            face_owners.extend(std::iter::repeat_n(face_index, faces.len() - first));
        }
    }

    // The edges are curves, not polylines: how many chords a circle needs depends on how
    // large it is on screen, which the frame knows and this does not.
    let placed_origin = placement.apply(cadio_model::Point3::new(0.0, 0.0, 0.0));
    let place = |point: Vec3| -> Vec3 {
        let placed = placement.apply(cadio_model::Point3::new(
            point.x as f64,
            point.y as f64,
            point.z as f64,
        ));
        Vec3::new(placed.x as f32, placed.y as f32, placed.z as f32)
    };
    let place_direction = |direction: Vec3| -> Vec3 {
        let tip = placement.apply(cadio_model::Point3::new(
            direction.x as f64,
            direction.y as f64,
            direction.z as f64,
        ));
        Vec3::new(
            (tip.x - placed_origin.x) as f32,
            (tip.y - placed_origin.y) as f32,
            (tip.z - placed_origin.z) as f32,
        )
    };
    let move_to = |point: cadio_model::Point3| -> Vec3 {
        let placed = placement.apply(point);
        Vec3::new(placed.x as f32, placed.y as f32, placed.z as f32)
    };
    // A placement is a rotation and a translation: a point moves, a direction only turns.
    let turn = |direction: cadio_model::Vector3| -> Vec3 {
        let tip = placement.apply(cadio_model::Point3::new(
            direction.x,
            direction.y,
            direction.z,
        ));
        Vec3::new(
            (tip.x - placed_origin.x) as f32,
            (tip.y - placed_origin.y) as f32,
            (tip.z - placed_origin.z) as f32,
        )
        .normalize()
        .unwrap_or(Vec3::new(0.0, 0.0, 1.0))
    };

    let mut edges: Vec<cadio_viewer::SceneCurve> = Vec::new();
    let mut edge_owners: Vec<usize> = Vec::new();
    for (index, edge) in body.edges.iter().enumerate() {
        let first_segment = edges.len();
        let (Some(start), Some(end)) =
            (body.vertex(edge.vertices[0]), body.vertex(edge.vertices[1]))
        else {
            continue;
        };
        if is_smooth_internal_seam(body, edge, &edge_uses) {
            continue;
        }
        let owner = edge_of_face.get(&edge.id).copied().unwrap_or(0);
        match body.curve(edge.curve) {
            Some(CurveDef::Circle {
                centre,
                normal,
                radius,
                start,
                span,
            }) => {
                edges.push(cadio_viewer::SceneCurve::arc(
                    move_to(*centre),
                    turn(*normal),
                    *radius as f32,
                    *start as f32,
                    *span as f32,
                ));
                edge_owners.push(owner);
            }
            Some(CurveDef::Ellipse {
                centre,
                normal,
                x_axis,
                major,
                minor,
                start,
                span,
            }) => {
                edges.push(cadio_viewer::SceneCurve::ellipse(
                    move_to(*centre),
                    turn(*normal),
                    turn(*x_axis),
                    *major as f32,
                    *minor as f32,
                    *start as f32,
                    *span as f32,
                ));
                edge_owners.push(owner);
            }
            Some(curve) if !straight(curve) => {
                let mut points = sample_curve(curve);
                if points.is_empty() {
                    points.push(to_viewer(start.point));
                }
                let end_point = to_viewer(end.point);
                if points.last().copied() != Some(end_point) {
                    points.push(end_point);
                }
                for pair in points.windows(2) {
                    if (pair[1] - pair[0]).length() > 1e-6 {
                        edges.push(cadio_viewer::SceneCurve::line(
                            place(pair[0]),
                            place(pair[1]),
                        ));
                        edge_owners.push(owner);
                    }
                }
            }
            _ => {
                edges.push(cadio_viewer::SceneCurve::line(
                    move_to(start.point),
                    move_to(end.point),
                ));
                edge_owners.push(owner);
            }
        }
        edge_mapping(index, first_segment..edges.len());
    }

    // Closed freeform NURBS walls can carry interior C0 creases (e.g. corners 1..3 of a
    // single-patch tapered square loft) that have no B-rep seam edge; emit crisp crease
    // segments along those sharp interior knots so every corner reads clearly.
    for shell in &body.shells {
        for (face_index, face) in shell.faces.iter().enumerate() {
            if let Some(SurfaceDef::Nurbs(surface)) = body.surface(face.surface) {
                push_sharp_nurbs_creases(surface, face_index, &place, &mut edges, &mut edge_owners);
            }
        }
    }

    // Faces are polygons, so they are placed point by point.
    for ring in faces.iter_mut() {
        for point in ring.iter_mut() {
            *point = place(*point);
        }
    }
    for normal in face_normals.iter_mut() {
        *normal = place_direction(*normal).normalize().unwrap_or(*normal);
    }
    for axis in face_axes.iter_mut().flatten() {
        axis.0 = place(axis.0);
        axis.1 = place_direction(axis.1).normalize().unwrap_or(axis.1);
    }

    // A curved face is a *band*: a centre and a normal rather than a ring of points, which is why
    // it was the one layer no placement pass touched. A cylinder placed at (30, 0, 0) drew its
    // caps and rims out at the body and its wall at the origin — on screen, four stray ellipses
    // and a tube with no side.
    for band in bands.iter_mut() {
        band.low = place(band.low);
        band.high = place(band.high);
        band.normal = place_direction(band.normal)
            .normalize()
            .unwrap_or(band.normal);
    }

    SceneEntity {
        id: EntityId::new(id),
        visible,
        emphasis: Emphasis::Normal,
        // Derived, not asserted: a shell with an edge used once has no material side, and culling it
        // would erase it from behind.
        closed: shell_is_closed(body),
        faces,
        face_owners,
        face_normals,
        face_axes,
        edges,
        bands,
        band_owners,
        edge_owners,
    }
}

/// Whether a body's shells are closed, which is what makes "the material's side" a fact at all.
///
/// A closed shell uses every edge exactly twice, once each way: that is what `validate` checks, and it
/// is the same condition a cull depends on — a surface with an edge used once has no inside, so it must
/// be drawn from either side. Nothing here assumes closure: an open shell simply says so.
pub fn shell_is_closed(body: &Body) -> bool {
    use std::collections::BTreeMap;
    let mut uses: BTreeMap<cadio_model::EntityId, (usize, usize)> = BTreeMap::new();
    for shell in &body.shells {
        for face in &shell.faces {
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    let entry = uses.entry(coedge.edge).or_insert((0, 0));
                    match coedge.sense {
                        cadio_model::Sense::Forward => entry.0 += 1,
                        cadio_model::Sense::Reversed => entry.1 += 1,
                    }
                }
            }
        }
    }
    !uses.is_empty()
        && uses
            .values()
            .all(|(forward, reversed)| *forward == 1 && *reversed == 1)
}

/// Chord tolerance for display tessellation: a share of the body's own size, so a small 4 mm
/// pipe and a metre-scale plate keep the same visual approximation instead of inheriting the
/// geometry's coincidence tolerance (often 1e-7 mm) and exploding into tens of thousands of
/// triangles per face.
const DISPLAY_CHORD_SHARE: f64 = 1.0e-3;

fn display_tolerance(body: &Body) -> cadio_model::Tolerance {
    let linear = (body.extent() * DISPLAY_CHORD_SHARE).max(1.0e-4);
    body.tolerance.with_linear(linear).unwrap_or(body.tolerance)
}

/// The band between an outer boundary and a hole inside it.
///
/// Each point of the hole is joined to the outer boundary along the ray from the
/// hole's centre, so the band follows both boundaries instead of triangulating the
/// face and hoping the hole is respected.
fn band(outer: &[Vec3], inner: &[Vec3], normal: cadio_model::Vector3) -> Vec<Vec<Vec3>> {
    let centre =
        inner.iter().fold(Vec3::ZERO, |sum, point| sum + *point) * (1.0 / inner.len() as f32);
    let (u, v) = plane_basis(normal);
    let to_2d = |point: Vec3| {
        let d = point - centre;
        (
            u.x * d.x + u.y * d.y + u.z * d.z,
            v.x * d.x + v.y * d.y + v.z * d.z,
        )
    };
    let outer_2d: Vec<(f32, f32)> = outer.iter().map(|point| to_2d(*point)).collect();
    let mut band = Vec::new();
    let corners = outer_2d.len();
    for index in 0..inner.len() {
        let next = (index + 1) % inner.len();
        let (Some((a, a_edge)), Some((b, b_edge))) = (
            reach(&outer_2d, to_2d(inner[index])),
            reach(&outer_2d, to_2d(inner[next])),
        ) else {
            continue;
        };
        let along = |(x, y): (f32, f32)| centre + u * x + v * y;
        // The piece runs from where the first ray leaves the boundary to where the second one does, and
        // any boundary vertex between the two edges belongs inside it: without them the piece cuts a
        // chord across a corner of the outer loop and that corner's wedge stays unpainted — a black
        // triangle at every corner of a rectangular cap.
        //
        // The wedge is emitted as its *own* polygon rather than folded into the piece, so every polygon
        // here stays convex. A non-convex ring is not a polygon a fan can cut up, and its Newell normal
        // tilts away from the face's — which showed as a patch of the wrong tone across an otherwise
        // flat cap.
        let mut strip = vec![along(a)];
        let stop = (b_edge + 1) % corners;
        let mut edge = (a_edge + 1) % corners;
        while edge != stop {
            strip.push(along(outer_2d[edge]));
            edge = (edge + 1) % corners;
        }
        if strip.len() > 1 {
            strip.push(along(b));
            band.push(strip);
        }
        band.push(vec![along(a), along(b), inner[next], inner[index]]);
    }
    band
}

/// Where a ray from the origin reaches the polygon, in plane coordinates.
/// Where the ray from the origin along `direction` leaves `polygon`, and which edge it left by.
///
/// The edge index is what lets an annulus be closed at its corners: two consecutive rays that leave by
/// *different* edges cut a chord across a vertex, and the wedge between the chord and that vertex has to
/// be filled or it shows as a black triangle.
fn reach(polygon: &[(f32, f32)], direction: (f32, f32)) -> Option<((f32, f32), usize)> {
    let mut best: Option<(f32, usize)> = None;
    for index in 0..polygon.len() {
        let a = polygon[index];
        let b = polygon[(index + 1) % polygon.len()];
        let edge = (b.0 - a.0, b.1 - a.1);
        let denominator = direction.0 * edge.1 - direction.1 * edge.0;
        if denominator.abs() < 1e-9 {
            continue;
        }
        // solve origin + t*direction = a + s*edge
        let t = (a.0 * edge.1 - a.1 * edge.0) / denominator;
        let s = (a.0 * direction.1 - a.1 * direction.0) / denominator;
        if t > 0.0 && (0.0..=1.0).contains(&s) {
            best = Some(match best {
                Some((current, current_index)) if current >= t => (current, current_index),
                _ => (t, index),
            });
        }
    }
    best.map(|(t, index)| ((direction.0 * t, direction.1 * t), index))
}

/// Two unit vectors spanning the plane with this normal, in a stable order.
fn plane_basis(normal: cadio_model::Vector3) -> (Vec3, Vec3) {
    let normal = normal
        .normalized()
        .unwrap_or(cadio_model::Vector3::new(0.0, 0.0, 1.0));
    let helper = if normal.x.abs() < 0.9 {
        cadio_model::Vector3::new(1.0, 0.0, 0.0)
    } else {
        cadio_model::Vector3::new(0.0, 1.0, 0.0)
    };
    let u = normal.cross(helper).normalized().unwrap_or(helper);
    let v = normal.cross(u);
    (
        Vec3::new(u.x as f32, u.y as f32, u.z as f32),
        Vec3::new(v.x as f32, v.y as f32, v.z as f32),
    )
}

/// A curved face as a band between its closed boundary curves, ordered along the
/// face's own axis.
///
/// Both circles are sampled in one basis taken from the axis, not from each
/// circle's own normal: two normals that point opposite ways would sample the two
/// rings in opposite directions, and joining them would twist the band into a bow
enum BandOutcome {
    Bands(Vec<cadio_viewer::SceneBand>),
    NotABand,
    DeferredToTriangulation,
}

/// The bands a curved face is drawn as: one per pair of rims it has.
///
/// A wall bounded by an arc spans that arc, not the whole circle its radius belongs to, so the
/// band carries the rim's own `start` and `span`.
fn bands_of(body: &Body, face: &cadio_model::Face) -> BandOutcome {
    let axis = match body.surface(face.surface) {
        Some(SurfaceDef::Cylinder { axis, .. }) | Some(SurfaceDef::Cone { axis, .. }) => *axis,
        _ => return BandOutcome::NotABand,
    };
    let axis = axis
        .normalized()
        .unwrap_or(cadio_model::Vector3::new(0.0, 0.0, 1.0));

    struct Rim {
        height: f64,
        centre: cadio_model::Point3,
        radius: f64,
        start: f64,
        span: f64,
        arc_count: usize,
        total_span: f64,
        normal: cadio_model::Vector3,
        /// How the face's loop traverses this rim: the direction the boundary runs, which is what
        /// `band_outward` reads.
        sense: cadio_model::Sense,
    }
    let mut rims: Vec<Rim> = Vec::new();
    for loop_ in &face.loops {
        for coedge in &loop_.coedges {
            let Some(edge) = body.edge(coedge.edge) else {
                continue;
            };
            let Some(CurveDef::Circle {
                centre,
                normal,
                radius,
                start,
                span,
            }) = body.curve(edge.curve)
            else {
                continue;
            };
            let height = cadio_model::Vector3::from(*centre).dot(axis);
            if let Some(existing) = rims
                .iter_mut()
                .find(|rim| (rim.height - height).abs() < 1e-9)
            {
                existing.arc_count += 1;
                existing.total_span += span.abs();
                continue;
            }
            rims.push(Rim {
                height,
                centre: *centre,
                radius: *radius,
                start: *start,
                span: *span,
                arc_count: 1,
                total_span: span.abs(),
                normal: *normal,
                sense: coedge.sense,
            });
        }
    }
    for rim in &mut rims {
        if rim.arc_count > 1 {
            if rim.total_span >= std::f64::consts::TAU - 1e-4 {
                rim.start = 0.0;
                rim.span = std::f64::consts::TAU;
            } else {
                // Multi-arc partial rim: defer to exact kernel triangulation.
                return BandOutcome::DeferredToTriangulation;
            }
        }
    }
    rims.sort_by(|a, b| a.height.total_cmp(&b.height));

    let mut bands = Vec::new();
    for pair in rims.windows(2) {
        let (low, high) = (&pair[0], &pair[1]);
        if (low.span.abs() - high.span.abs()).abs() > 1e-3 {
            return BandOutcome::DeferredToTriangulation;
        }
        let to_viewer =
            |point: cadio_model::Point3| Vec3::new(point.x as f32, point.y as f32, point.z as f32);
        // Which side the material is on, by the one rule both the viewport and the mesher read
        // (`cadio_model::orientation::band_outward`): every cylindrical and conical surface has its
        // canonical normal pointing radially away from `axis`, so `face.sense == Sense::Forward` is
        // always outward (`+radial`) and `Sense::Reversed` is always inward (`-radial`), regardless of
        // whether the rim is a whole circle, split open arcs, or mirrored.
        let outward = cadio_model::orientation::band_outward(
            low.normal, axis, low.start, low.span, low.sense, face.sense,
        );
        bands.push(cadio_viewer::SceneBand {
            low: to_viewer(low.centre),
            low_radius: low.radius as f32,
            high: to_viewer(high.centre),
            high_radius: high.radius as f32,
            normal: Vec3::new(
                low.normal.x as f32,
                low.normal.y as f32,
                low.normal.z as f32,
            )
            .normalize()
            .unwrap_or(Vec3::new(0.0, 0.0, 1.0)),
            start: low.start as f32,
            span: low.span as f32,
            outward,
        });
    }
    if bands.is_empty() {
        // A single-loop 3-edge corner patch of a four-edge blend (one <=90 deg circular arc, one
        // tangent line, and one `CylinderSeam` quartic) renders cleanly as a single ring. Every
        // other non-band cylinder/cone face — such as saddle-coped round tubes, split inner bores,
        // or obliquely trimmed cylinders — defers to exact kernel triangulation instead of a
        // broken fan or XY-projected planar band.
        let is_blend_corner_patch = face.loops.len() == 1
            && face.loops[0].coedges.len() == 3
            && rims.len() == 1
            && rims[0].total_span <= std::f64::consts::FRAC_PI_2 + 1e-3
            && face.loops[0].coedges.iter().any(|c| {
                body.edge(c.edge)
                    .and_then(|e| body.curve(e.curve))
                    .is_some_and(|curve| matches!(curve, CurveDef::CylinderSeam { .. }))
            });
        if is_blend_corner_patch {
            BandOutcome::NotABand
        } else {
            BandOutcome::DeferredToTriangulation
        }
    } else {
        BandOutcome::Bands(bands)
    }
}

/// A face drawn from its own boundary: exact for a plane, and the fallback for a curved face
/// whose boundary is not two circles — a corner piece of a fillet, bounded by an arc, a seam and
/// the quartic between them. A face with an inner loop is drawn as a band, because filling its
/// outer boundary would paint over the hole.
/// The direction a face's material lies on: the surface normal, or its opposite under the face's
/// sense. For a curved face the surface normal is the radial at the face's own centre.
///
/// This is the rule the viewport's own judges agree with: with it, the two-path agreement (GPU frame
/// against the CPU frame) and the identity/picker agreement both hold, and a box draws the three faces
/// the eye can see. Measuring the plane from the ring's winding instead was tried and rejected by those
/// two judges — it culled a cylinder's cap while the CPU frame kept it.
fn face_outward(body: &Body, face: &cadio_model::Face) -> Option<Vec3> {
    let normal = match body.surface(face.surface) {
        Some(SurfaceDef::Plane { normal, .. }) => {
            Vec3::new(normal.x as f32, normal.y as f32, normal.z as f32)
        }
        Some(SurfaceDef::Cylinder { origin, axis, .. })
        | Some(SurfaceDef::Cone {
            apex: origin, axis, ..
        }) => {
            let centre = loop_centre(body, face);
            let radial = centre - *origin - *axis * (centre - *origin).dot(*axis);
            let radial = radial.normalized()?;
            Vec3::new(radial.x as f32, radial.y as f32, radial.z as f32)
        }
        _ => return None,
    };
    Some(if face.sense == cadio_model::Sense::Reversed {
        Vec3::new(-normal.x, -normal.y, -normal.z)
    } else {
        normal
    })
}

fn push_rings(
    body: &Body,
    face: &cadio_model::Face,
    faces: &mut Vec<Vec<Vec3>>,
    face_axes: &mut Vec<Option<(Vec3, Vec3)>>,
    face_normals: &mut Vec<Vec3>,
    triangulated: &std::cell::OnceCell<
        std::collections::BTreeMap<cadio_model::EntityId, Vec<cadio_kernel::Triangle>>,
    >,
    force_triangulate: bool,
) {
    // A curved face drawn as a ring still has a surface: a trimmed piece of a cylinder follows
    // the axis its normals come from, which is what keeps it from shading flat.
    let axis = match body.surface(face.surface) {
        Some(SurfaceDef::Cylinder { origin, axis, .. }) => Some((
            Vec3::new(origin.x as f32, origin.y as f32, origin.z as f32),
            Vec3::new(axis.x as f32, axis.y as f32, axis.z as f32),
        )),
        Some(SurfaceDef::Cone { apex, axis, .. }) => Some((
            Vec3::new(apex.x as f32, apex.y as f32, apex.z as f32),
            Vec3::new(axis.x as f32, axis.y as f32, axis.z as f32),
        )),
        _ => None,
    };
    let before = faces.len();
    push_rings_inner(body, face, faces, triangulated, force_triangulate);
    let outward = if force_triangulate {
        matches!(body.surface(face.surface), Some(SurfaceDef::Plane { .. }))
            .then(|| face_outward(body, face))
            .flatten()
    } else {
        face_outward(body, face)
    };
    for ring in &faces[before..] {
        face_axes.push(axis);
        let normal = outward.unwrap_or_else(|| {
            if ring.len() >= 3 {
                (ring[1] - ring[0])
                    .cross(ring[2] - ring[0])
                    .normalize()
                    .unwrap_or(Vec3::new(0.0, 0.0, 1.0))
            } else {
                Vec3::new(0.0, 0.0, 1.0)
            }
        });
        face_normals.push(normal);
    }
}

fn push_rings_inner(
    body: &Body,
    face: &cadio_model::Face,
    faces: &mut Vec<Vec<Vec3>>,
    triangulated: &std::cell::OnceCell<
        std::collections::BTreeMap<cadio_model::EntityId, Vec<cadio_kernel::Triangle>>,
    >,
    force_triangulate: bool,
) {
    let mut rings: Vec<Vec<Vec3>> = Vec::new();
    // The direction the material lies on, from the model.
    let outward = face_outward(body, face);
    for loop_ in &face.loops {
        let mut ring = sample_loop(body, loop_);
        if ring.len() >= 3 {
            // Which way the ring turns, measured rather than assumed: a ring that is clockwise about
            // the direction the material lies on is a face drawn inside out, and a back-face cull
            // would erase it.
            if let Some(outward) = outward {
                let mut sum = Vec3::ZERO;
                for index in 0..ring.len() {
                    let one = ring[index];
                    let two = ring[(index + 1) % ring.len()];
                    sum = sum
                        + Vec3::new(
                            (one.y - two.y) * (one.z + two.z),
                            (one.z - two.z) * (one.x + two.x),
                            (one.x - two.x) * (one.y + two.y),
                        );
                }
                if sum.dot(outward) < 0.0 {
                    ring.reverse();
                }
            }
            rings.push(ring);
        }
    }
    match rings.len() {
        0 => {}
        // A planar face is one piece only while its ring is a convex polygon: the renderer cuts a
        // piece with a fan from its own first point, which is exact for a convex ring and paints
        // outside every other one. A concave ring and a ring with a hole are drawn as the kernel's
        // own triangulation of the face — the same triangles an export writes, so the window and the
        // file cannot disagree about what the face is made of.
        // A torus's, revolution's, or pointed cone's own surface is not the polygon its rim traces
        // — one loop round a torus is its equator, and a pointed cone's sole rim is its base, so
        // filling either would paint a disc — so those faces are drawn from the kernel's own mesh,
        // the same triangles an export writes.
        _ if force_triangulate
            || matches!(
                body.surface(face.surface),
                Some(
                    SurfaceDef::Torus { .. }
                        | SurfaceDef::Revolution { .. }
                        | SurfaceDef::Nurbs(_)
                        | SurfaceDef::Sphere { .. }
                        | SurfaceDef::Extrusion { .. }
                        | SurfaceDef::Cone { .. }
                )
            )
            || (matches!(body.surface(face.surface), Some(SurfaceDef::Plane { .. }))
                && !(rings.len() == 1 && convex(&rings[0]))) =>
        {
            let _tessellation =
                crate::trace::Guard::new(crate::trace::start(), "cap triangulation");
            let meshes = triangulated.get_or_init(|| {
                cadio_kernel::tessellate_faces(body, display_tolerance(body))
                    .map(|meshes| meshes.into_iter().collect())
                    .unwrap_or_default()
            });
            let triangles = meshes.get(&face.id).cloned().unwrap_or_default();
            let surface = body.surface(face.surface);
            let plane_outward = matches!(surface, Some(SurfaceDef::Plane { .. }))
                .then(|| face_outward(body, face))
                .flatten();
            let reversed = face.sense == cadio_model::Sense::Reversed;
            for triangle in triangles {
                let mut piece = vec![triangle.a, triangle.b, triangle.c]
                    .into_iter()
                    .map(|point| Vec3::new(point.x as f32, point.y as f32, point.z as f32))
                    .collect::<Vec<Vec3>>();
                let outward = plane_outward.or_else(|| {
                    let (origin, axis) = match surface {
                        Some(SurfaceDef::Cylinder { origin, axis, .. }) => (*origin, *axis),
                        Some(SurfaceDef::Cone { apex, axis, .. }) => (*apex, *axis),
                        _ => return None,
                    };
                    let c = cadio_model::Point3::new(
                        (triangle.a.x + triangle.b.x + triangle.c.x) / 3.0,
                        (triangle.a.y + triangle.b.y + triangle.c.y) / 3.0,
                        (triangle.a.z + triangle.b.z + triangle.c.z) / 3.0,
                    );
                    let rel = c - origin;
                    let radial = (rel - axis * rel.dot(axis)).normalized()?;
                    let v = Vec3::new(radial.x as f32, radial.y as f32, radial.z as f32);
                    Some(if reversed {
                        Vec3::new(-v.x, -v.y, -v.z)
                    } else {
                        v
                    })
                });
                if let Some(outward) = outward {
                    let (one, two, three) = (piece[0], piece[1], piece[2]);
                    let normal = (two - one).cross(three - one);
                    if normal.dot(outward) < 0.0 {
                        piece.reverse();
                    }
                }
                faces.push(piece);
            }
        }
        1 => faces.push(rings.remove(0)),
        // A curved face with an inner loop is the one case the triangulation does not cover: its
        // loop is a band round the surface, so the ring between them is cut from the boundary.
        _ => {
            let normal = match body.surface(face.surface) {
                Some(SurfaceDef::Plane { normal, .. }) => *normal,
                _ => cadio_model::Vector3::new(0.0, 0.0, 1.0),
            };
            let outer = rings.remove(0);
            for inner in rings {
                faces.extend(band(&outer, &inner, normal));
            }
        }
    }
}

/// Whether a ring turns the same way at every corner, about its own normal.
///
/// A fan from the first point of a convex ring cuts exactly that ring; over a concave one it also
/// paints the region a person never drew.
fn convex(ring: &[Vec3]) -> bool {
    if ring.len() < 4 {
        return true;
    }
    let normal = {
        let (one, two, three) = (ring[0], ring[1], ring[2]);
        (two - one).cross(three - one)
    };
    let mut turned = 0i32;
    for index in 0..ring.len() {
        let (a, b, c) = (
            ring[index],
            ring[(index + 1) % ring.len()],
            ring[(index + 2) % ring.len()],
        );
        let cross = (b - a).cross(c - b);
        if cross.length() <= 1e-9 {
            continue;
        }
        let sign = if cross.dot(normal) > 0.0 { 1 } else { -1 };
        if turned == 0 {
            turned = sign;
        } else if sign != turned {
            return false;
        }
    }
    true
}

/// The loop's boundary points, following each coedge's sense and sampling curves.
/// The centre of a loop's own points, which is where a curved face's radial is measured.
fn loop_centre(body: &Body, face: &cadio_model::Face) -> cadio_model::Point3 {
    let mut total = cadio_model::Vector3::new(0.0, 0.0, 0.0);
    let mut count = 0.0f64;
    for loop_ in &face.loops {
        for coedge in &loop_.coedges {
            if let Some(edge) = body.edge(coedge.edge)
                && let Some(vertex) = body.vertex(edge.vertices[0])
            {
                total = total + cadio_model::Vector3::from(vertex.point);
                count += 1.0;
            }
        }
    }
    let centre = total * (1.0 / count.max(1.0));
    cadio_model::Point3::new(centre.x, centre.y, centre.z)
}

// Degree elevation does not bend a segment. A rational spline with
// positive weights and a collinear, ordered control polygon stays on
// that segment. Keep turns and reversals in the sampled path.
fn straight(curve: &CurveDef) -> bool {
    let CurveDef::Nurbs(spline) = curve else {
        return matches!(curve, CurveDef::Line { .. });
    };
    let [start, .., end] = spline.control.as_slice() else {
        return false;
    };
    let Some(direction) = (*end - *start).normalized() else {
        return false;
    };
    spline.control.windows(2).all(|pair| {
        let step = pair[1] - pair[0];
        step.dot(direction) >= 0.
            && step.cross(direction).length() <= 32. * f64::EPSILON * step.length()
    })
}

fn sample_loop(body: &Body, loop_: &cadio_model::Loop) -> Vec<Vec3> {
    // The loop follows its coedges, which is CCW about the *surface* normal; which side the material
    // is on is the face's business, and `push_rings_inner` winds the finished ring for it.
    let mut ring = Vec::new();
    for coedge in &loop_.coedges {
        let Some(edge) = body.edge(coedge.edge) else {
            continue;
        };
        let mut points = match body.curve(edge.curve) {
            Some(curve) if !straight(curve) => {
                let mut pts = sample_curve(curve);
                if !curve.is_closed()
                    && let Some(end) = body.vertex(edge.vertices[1])
                {
                    let end_pt = to_viewer(end.point);
                    if pts.last().copied() != Some(end_pt) {
                        pts.push(end_pt);
                    }
                }
                pts
            }
            _ => {
                let (Some(start), Some(end)) =
                    (body.vertex(edge.vertices[0]), body.vertex(edge.vertices[1]))
                else {
                    continue;
                };
                vec![to_viewer(start.point), to_viewer(end.point)]
            }
        };
        if coedge.sense == Sense::Reversed {
            points.reverse();
        }
        if let Some(last) = ring.last()
            && points.first() == Some(last)
        {
            points.remove(0);
        }
        ring.extend(points);
    }
    // A closed loop ends where it started; the viewport closes the ring itself.
    if ring.len() > 1 && ring.first() == ring.last() {
        ring.pop();
    }
    ring
}

struct EdgeSeamUse<'a> {
    face: &'a cadio_model::Face,
    fwd: usize,
    rev: usize,
    pcurves: Vec<&'a cadio_model::PCurve>,
}

/// Whether `edge` is an internal seam of a single NURBS face (used once Forward and once
/// Reversed) across which the surface normals are G1-continuous (`dot > 0.995`).
fn is_smooth_internal_seam(
    body: &Body,
    edge: &cadio_model::Edge,
    edge_uses: &std::collections::BTreeMap<
        cadio_model::EntityId,
        std::collections::BTreeMap<cadio_model::EntityId, EdgeSeamUse<'_>>,
    >,
) -> bool {
    let Some(uses) = edge_uses.get(&edge.id) else {
        return false;
    };
    if uses.len() != 1 {
        return false;
    }
    let Some(use_) = uses.values().next() else {
        return false;
    };
    if use_.fwd != 1 || use_.rev != 1 {
        return false;
    }
    let Some(SurfaceDef::Nurbs(surface)) = body.surface(use_.face.surface) else {
        return false;
    };
    let (domain_u, domain_v) = surface.domain();
    let span_u = (domain_u[1] - domain_u[0]).abs().max(1e-9);
    let span_v = (domain_v[1] - domain_v[0]).abs().max(1e-9);
    let eps_u = span_u * 1e-4;
    let eps_v = span_v * 1e-4;

    enum SeamKind {
        AlongU(Option<(usize, usize)>),
        AlongV(Option<(usize, usize)>),
    }

    let seam_kind = if use_.pcurves.len() == 2 {
        let p0 = use_.pcurves[0].point_at(0.5);
        let p1 = use_.pcurves[1].point_at(0.5);
        if ((p0.x - domain_u[0]).abs() <= eps_u && (p1.x - domain_u[1]).abs() <= eps_u)
            || ((p1.x - domain_u[0]).abs() <= eps_u && (p0.x - domain_u[1]).abs() <= eps_u)
        {
            Some(SeamKind::AlongU(Some((0, 1))))
        } else if ((p0.y - domain_v[0]).abs() <= eps_v && (p1.y - domain_v[1]).abs() <= eps_v)
            || ((p1.y - domain_v[0]).abs() <= eps_v && (p0.y - domain_v[1]).abs() <= eps_v)
        {
            Some(SeamKind::AlongV(Some((0, 1))))
        } else {
            None
        }
    } else if let Some(curve) = body.curve(edge.curve) {
        let mid = curve.point_at(0.5);
        let v_mid = (domain_v[0] + domain_v[1]) * 0.5;
        let u_mid = (domain_u[0] + domain_u[1]) * 0.5;
        let p_u0 = cadio_kernel::nurbs::evaluate(surface, domain_u[0], v_mid).0;
        let p_u1 = cadio_kernel::nurbs::evaluate(surface, domain_u[1], v_mid).0;
        let p_v0 = cadio_kernel::nurbs::evaluate(surface, u_mid, domain_v[0]).0;
        let p_v1 = cadio_kernel::nurbs::evaluate(surface, u_mid, domain_v[1]).0;
        let tol = body.tolerance.linear().max(1e-6) * 100.0;
        if p_u0.distance(p_u1) <= tol && mid.distance(p_u0) <= tol {
            Some(SeamKind::AlongU(None))
        } else if p_v0.distance(p_v1) <= tol && mid.distance(p_v0) <= tol {
            Some(SeamKind::AlongV(None))
        } else {
            None
        }
    } else {
        None
    };

    let Some(kind) = seam_kind else {
        return false;
    };

    let mut compared = 0usize;
    for t in [0.25, 0.5, 0.75] {
        let (n0, n1) = match kind {
            SeamKind::AlongU(pcurve_idx) => {
                let v = pcurve_idx
                    .map(|(i, _)| use_.pcurves[i].point_at(t).y)
                    .unwrap_or_else(|| domain_v[0] + span_v * t)
                    .clamp(domain_v[0] + eps_v, domain_v[1] - eps_v);
                (
                    cadio_kernel::nurbs::normal(surface, domain_u[0] + eps_u, v),
                    cadio_kernel::nurbs::normal(surface, domain_u[1] - eps_u, v),
                )
            }
            SeamKind::AlongV(pcurve_idx) => {
                let u = pcurve_idx
                    .map(|(i, _)| use_.pcurves[i].point_at(t).x)
                    .unwrap_or_else(|| domain_u[0] + span_u * t)
                    .clamp(domain_u[0] + eps_u, domain_u[1] - eps_u);
                (
                    cadio_kernel::nurbs::normal(surface, u, domain_v[0] + eps_v),
                    cadio_kernel::nurbs::normal(surface, u, domain_v[1] - eps_v),
                )
            }
        };
        if let (Some(n0), Some(n1)) = (n0, n1) {
            if n0.dot(n1) <= 0.995 {
                return false;
            }
            compared += 1;
        }
    }
    compared > 0
}

fn c0_interior_knots(knots: &[f64], degree: usize, domain: [f64; 2]) -> Vec<f64> {
    let mut interior = Vec::new();
    let mut index = 0;
    while index < knots.len() {
        let value = knots[index];
        let mut end = index + 1;
        while end < knots.len() && (knots[end] - value).abs() <= 1e-12 {
            end += 1;
        }
        if (end - index) >= degree && value > domain[0] + 1e-12 && value < domain[1] - 1e-12 {
            interior.push(value);
        }
        index = end;
    }
    interior
}

fn sample_iso_positions(domain: [f64; 2], degree: usize, interior_knots: &[f64]) -> Vec<f64> {
    let span = (domain[1] - domain[0]).abs().max(1e-9);
    let steps = if degree == 1 && interior_knots.is_empty() {
        1
    } else {
        18
    };
    let mut params: Vec<f64> = (0..=steps)
        .map(|step| domain[0] + span * (step as f64 / steps as f64))
        .collect();
    params.extend(interior_knots.iter().copied());
    params.sort_by(f64::total_cmp);
    params.dedup_by(|a, b| (*a - *b).abs() <= 1e-12);
    params
}

fn push_sharp_nurbs_creases(
    surface: &cadio_model::NurbsSurface,
    face_index: usize,
    place: &impl Fn(Vec3) -> Vec3,
    edges: &mut Vec<cadio_viewer::SceneCurve>,
    edge_owners: &mut Vec<usize>,
) {
    let (domain_u, domain_v) = surface.domain();
    let span_u = (domain_u[1] - domain_u[0]).abs().max(1e-9);
    let span_v = (domain_v[1] - domain_v[0]).abs().max(1e-9);
    let eps_u = span_u * 1e-4;
    let eps_v = span_v * 1e-4;
    let v_mid = (domain_v[0] + domain_v[1]) * 0.5;
    let u_mid = (domain_u[0] + domain_u[1]) * 0.5;
    let v_knots = c0_interior_knots(&surface.knots_v, surface.degree_v, domain_v);
    let u_knots = c0_interior_knots(&surface.knots_u, surface.degree_u, domain_u);

    let mut emit_iso_polyline = |points: Vec<Vec3>| {
        for pair in points.windows(2) {
            if (pair[1] - pair[0]).length() > 1e-6 {
                edges.push(cadio_viewer::SceneCurve::line(
                    place(pair[0]),
                    place(pair[1]),
                ));
                edge_owners.push(face_index);
            }
        }
    };

    let vs = sample_iso_positions(domain_v, surface.degree_v, &v_knots);
    for u_k in &u_knots {
        if let (Some(n0), Some(n1)) = (
            cadio_kernel::nurbs::normal(surface, *u_k - eps_u, v_mid),
            cadio_kernel::nurbs::normal(surface, *u_k + eps_u, v_mid),
        ) && n0.dot(n1) < 0.995
        {
            let points = vs
                .iter()
                .map(|v| to_viewer(cadio_kernel::nurbs::evaluate(surface, *u_k, *v).0))
                .collect();
            emit_iso_polyline(points);
        }
    }

    let us = sample_iso_positions(domain_u, surface.degree_u, &u_knots);
    for v_k in &v_knots {
        if let (Some(n0), Some(n1)) = (
            cadio_kernel::nurbs::normal(surface, u_mid, *v_k - eps_v),
            cadio_kernel::nurbs::normal(surface, u_mid, *v_k + eps_v),
        ) && n0.dot(n1) < 0.995
        {
            let points = us
                .iter()
                .map(|u| to_viewer(cadio_kernel::nurbs::evaluate(surface, *u, *v_k).0))
                .collect();
            emit_iso_polyline(points);
        }
    }
}

fn to_viewer(point: cadio_model::Point3) -> Vec3 {
    Vec3::new(point.x as f32, point.y as f32, point.z as f32)
}

/// Sample any curved edge through `point_at`, so a new curve type is drawn the way it is
/// defined rather than through a second parameterisation.
///
/// A planar face's fill is bounded by this polygon, so it is sampled finely and fixed: the
/// curve that is *drawn* on that boundary is the projection-sampled edge, and the fill only
/// has to stay under it.
const CAP_CHORD_SHARE: f64 = 0.0004;

fn sample_curve(curve: &CurveDef) -> Vec<Vec3> {
    let count = match curve {
        // A spline's knot span is not measured in radians; sample curved splines densely
        // regardless of domain length so short-domain trims never collapse to a chord.
        CurveDef::Nurbs(spline) => (spline.control.len().max(4) * 8).clamp(24, 128),
        CurveDef::Circle { span, .. }
        | CurveDef::Ellipse { span, .. }
        | CurveDef::CylinderSeam { span, .. } => {
            let ratio = (1.0 - CAP_CHORD_SHARE).clamp(-1.0, 1.0);
            let angle = 2.0 * ratio.acos();
            let steps = ((std::f64::consts::TAU / angle).ceil() as usize).clamp(8, 512);
            ((steps as f64) * span.abs() / std::f64::consts::TAU)
                .ceil()
                .max(1.0) as usize
        }
        CurveDef::Line { .. } => return Vec::new(),
    };
    (0..count)
        .map(|index| to_viewer(curve.point_at(index as f64 / count as f64)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Eighteen faces, eighteen pieces: a four-edge fillet is six planar faces, four blend walls
    /// and eight corner pieces. A corner piece's boundary is one arc, one straight seam and the
    /// quartic where two equal-radius cylinders meet — not two circles — so the band path had
    /// nothing to make of it and those eight faces were simply absent from the window.
    #[test]
    fn every_face_of_a_four_edge_fillet_reaches_the_scene() {
        let registry = crate::session::Registry::new(crate::session::builtin());
        let mut session = crate::session::Session::new();
        let ui = crate::session::UiSnapshot::default();
        registry
            .call(
                "doc.create_body",
                serde_json::json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
                &mut session,
                &ui,
            )
            .expect("a box");
        registry
            .call(
                "doc.fillet_four",
                serde_json::json!({ "id": "f1", "radius": 2.0 }),
                &mut session,
                &ui,
            )
            .expect("four rounded edges");
        let feature = session.features().first().expect("one feature").clone();
        let body = feature.body.as_ref().expect("a body");
        let scene = entity(body, "f1", true, crate::session::Placement::default());
        let faces = body
            .shells
            .iter()
            .map(|shell| shell.faces.len())
            .sum::<usize>();
        println!(
            "SCENE faces {faces} pieces {} rings + {} bands, owners {}/{}",
            scene.faces.len(),
            scene.bands.len(),
            scene.face_owners.len(),
            scene.band_owners.len()
        );
        assert_eq!(faces, 18, "the body has eighteen faces");
        assert_eq!(
            scene.faces.len() + scene.bands.len(),
            faces,
            "every face is drawn, once"
        );
        assert_eq!(scene.bands.len(), 4, "the four blend walls are bands");
        assert_eq!(
            scene.faces.len(),
            14,
            "six planar faces and the eight corner pieces"
        );
        assert_eq!(scene.face_owners.len(), scene.faces.len());
        assert_eq!(scene.band_owners.len(), scene.bands.len());
    }

    #[test]
    fn a_pointed_cone_reaches_its_apex_in_the_display_scene() {
        let registry = crate::session::Registry::new(crate::session::builtin());
        let mut session = crate::session::Session::new();
        let ui = crate::session::UiSnapshot::default();
        registry
            .call(
                "doc.revolve",
                serde_json::json!({
                    "inner": 0.0,
                    "outer": 19.5,
                    "top": 0.0,
                    "height": 29.0
                }),
                &mut session,
                &ui,
            )
            .expect("a pointed cone");
        let feature = session.features().first().expect("one feature").clone();
        let body = feature.body.as_ref().expect("a body");
        let scene = entity(body, "cone", true, crate::session::Placement::default());
        let highest = scene
            .faces
            .iter()
            .flatten()
            .map(|point| point.z)
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(
            (highest - 29.0).abs() < 1e-3,
            "the conical wall must reach the apex at z=29, not stop at the base disc: {highest}"
        );
        assert!(
            scene
                .faces
                .iter()
                .any(|piece| piece.iter().any(|point| point.z > 1.0)),
            "lateral triangles above the base must reach the scene"
        );
        assert!(
            scene.bands.is_empty(),
            "a pointed cone has one rim and apex, not a two-rim band"
        );
    }

    /// The flag the cull depends on is derived from the shell, not asserted.
    #[test]
    fn the_closed_flag_comes_from_the_shell() {
        let registry = crate::session::Registry::new(crate::session::builtin());
        let mut session = crate::session::Session::new();
        let ui = crate::session::UiSnapshot::default();
        registry
            .call(
                "doc.create_body",
                serde_json::json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
                &mut session,
                &ui,
            )
            .expect("a box");
        let mut features = session.features().to_vec();
        let body = (*features.remove(0).body.expect("a body")).clone();
        println!("closed {} for a box", shell_is_closed(&body));
        assert!(shell_is_closed(&body), "a box's shell is closed");

        // Take one coedge out of one loop: that edge is now used once, so the shell has an edge with
        // no second side — a surface with no inside, which must not be culled.
        let mut open = body.clone();
        let mut removed = false;
        for face in open.shells[0].faces.iter_mut() {
            for loop_ in face.loops.iter_mut() {
                if loop_.coedges.len() > 2 {
                    loop_.coedges.pop();
                    removed = true;
                    break;
                }
            }
            if removed {
                break;
            }
        }
        assert!(removed, "a coedge was removed to open the shell");
        println!("closed {} for the opened shell", shell_is_closed(&open));
        assert!(
            !shell_is_closed(&open),
            "a shell with an edge used once is not closed"
        );
        let scene = entity(&open, "open", true, crate::session::Placement::default());
        assert!(
            !scene.closed,
            "and the scene says so, so the cull leaves it alone"
        );
    }

    /// A placement moves the *whole* body. A curved face is a band, and the band was the one
    /// layer no placement pass touched: a cylinder placed at (30, 0, 0) drew its caps and rims
    /// out at the body and its wall at the origin, which on screen is four stray ellipses and a
    /// tube with no side.
    #[test]
    fn a_placement_moves_the_band_as_well_as_the_faces_and_the_edges() {
        let registry = crate::session::Registry::new(crate::session::builtin());
        let mut session = crate::session::Session::new();
        let ui = crate::session::UiSnapshot::default();
        registry
            .call(
                "doc.create_cylinder",
                serde_json::json!({ "radius": 10.0, "height": 20.0 }),
                &mut session,
                &ui,
            )
            .expect("a cylinder");
        let feature = session.features().first().expect("one feature").clone();
        let body = feature.body.as_ref().expect("a body");
        let local = entity(body, "f1", true, crate::session::Placement::default());
        let placed = entity(
            body,
            "f1",
            true,
            crate::session::Placement::at(30.0, 0.0, 0.0),
        );

        let face_x = |scene: &cadio_viewer::SceneEntity| -> f32 {
            let ring = scene.faces.first().expect("a cap");
            ring.iter().map(|point| point.x).sum::<f32>() / ring.len() as f32
        };
        let band_x = |scene: &cadio_viewer::SceneEntity| -> f32 {
            let band = scene.bands.first().expect("a wall");
            (band.low.x + band.high.x) / 2.0
        };
        println!(
            "PLACEMENT face {:.2} -> {:.2}, wall {:.2} -> {:.2}",
            face_x(&local),
            face_x(&placed),
            band_x(&local),
            band_x(&placed)
        );
        for (what, moved) in [
            ("face", face_x(&placed) - face_x(&local)),
            ("wall", band_x(&placed) - band_x(&local)),
        ] {
            assert!(
                (moved - 30.0).abs() < 0.5,
                "the {what} moves with the placement: {moved:.2} instead of 30"
            );
        }

        // No layer is left behind: an arc's centre is on the body's axis, and a seam is a line
        // whose ends sit on the rim, one radius out from it.
        let mut arcs = 0;
        for curve in &placed.edges {
            match curve {
                cadio_viewer::SceneCurve::Arc { centre, .. }
                | cadio_viewer::SceneCurve::Ellipse { centre, .. } => {
                    assert!(
                        (centre.x - 30.0).abs() < 0.5,
                        "a rim is at the body: {centre:?}"
                    );
                    arcs += 1;
                }
                cadio_viewer::SceneCurve::Line { from, to } => {
                    assert!(
                        (from.x - 40.0).abs() < 0.5 && (to.x - 40.0).abs() < 0.5,
                        "a seam sits on the rim, one radius out: {from:?} to {to:?}"
                    );
                }
            }
        }
        assert!(arcs >= 2, "both rims are drawn: {arcs}");
    }

    #[test]
    fn coped_round_tube_defers_saddle_cylinder_walls_to_triangulation() {
        use cadio_design::prelude::*;

        let w = Weldment::build("coped_display_check", |w| {
            let post_p = Profile::round_tube(30.0.mm(), 3.0.mm());
            let branch_p = Profile::round_tube(20.0.mm(), 2.0.mm());
            let post = w.member("post", &post_p, [0.0, 0.0, -50.0], [0.0, 0.0, 50.0]);
            let branch = w.member("branch", &branch_p, [0.0, 0.0, 0.0], [80.0, 0.0, 0.0]);
            w.trim(&branch, &post, JointKind::Cope);
        });
        let doc = w.to_document();
        let registry = crate::session::Registry::new(crate::session::builtin());
        let session = crate::session::program::replay(&registry, &doc).expect("replay weldment");
        let branch_feature = session
            .features()
            .iter()
            .find(|f| f.name == "branch")
            .expect("branch feature");
        let body = branch_feature.body.as_ref().expect("branch body");
        let scene = entity(body, "branch", true, crate::session::Placement::default());

        // Every face of the coped hollow tube must emit clean kernel triangles (never a 4-vertex
        // XY-projected planar band quad or a single broken fan ring for a full-wrap cylindrical wall).
        assert!(
            scene.faces.len() >= 60,
            "coped hollow round tube must triangulate its cylindrical walls, got {} pieces",
            scene.faces.len()
        );
        for (idx, piece) in scene.faces.iter().enumerate() {
            assert_eq!(
                piece.len(),
                3,
                "coped cylinder piece {idx} should be a kernel triangle, got {} vertices",
                piece.len()
            );
        }
    }
}
