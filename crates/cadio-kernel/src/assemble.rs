//! A curved-face boolean assembled from its own intersection.
//!
//! A boolean whose faces are curved is not built by splitting on planes: where two surfaces meet, the
//! **intersection** already says which loops trim which faces. So the result is assembled from those
//! curves — every face of the kept body that a curve lies on keeps only the part outside the tool, and
//! every face of the tool that lies inside the kept body is added with its sense turned round. The
//! curves are solved, not sampled, and each rim is a `Circle` (or the curve the pair solves), walked
//! one way by each face it bounds.

use cadio_model::{
    Body, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Point3, Sense, Shell, SurfaceDef,
    SurfaceRef, Tolerance, Vector3, Vertex,
};

use crate::capability::Capability;
use crate::error::KernelError;
use crate::interference::Prepared;
use crate::intersect::{IntersectionCurve, bounded_surface_intersection};

/// The box the face on surface `index` states, if any.
/// A builder seeded past every id the body already holds.
fn next_id(body: &Body) -> cadio_model::Builder {
    let highest = body
        .vertices
        .iter()
        .map(|vertex| vertex.id.value())
        .chain(body.edges.iter().map(|edge| edge.id.value()))
        .chain(
            body.shells
                .iter()
                .flat_map(|shell| shell.faces.iter())
                .map(|face| face.id.value()),
        )
        .max()
        .unwrap_or(0);
    cadio_model::Builder::starting_at(highest + 1)
}

fn domain_of(body: &Body, index: usize) -> Option<cadio_model::Domain> {
    body.shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .find(|face| face.surface == SurfaceRef(index))
        .and_then(|face| face.domain)
}

/// `kept` less `tool`, where the curves that trim the faces come from the surfaces themselves.
#[deprecated(note = "routed through crate::fuse::general_fuse; retained for legacy bore")]
pub fn remove(kept: &Body, tool: &Body, tolerance: Tolerance) -> Result<Body, KernelError> {
    let mut builder = next_id(kept);
    let refuse = |reason: String| {
        KernelError::unsupported(
            Capability::Boolean(crate::capability::BooleanOperation::Removal),
            reason,
        )
    };
    // Every pair of faces contributes the curve its two surfaces solve.
    let mut trims: Vec<(usize, usize, IntersectionCurve)> = Vec::new();
    // Most pairs of faces miss each other, which is not a refusal: a pair that cannot be solved is
    // skipped, and the assembly refuses only when **no** pair gives a curve.
    let mut first_refusal: Option<String> = None;
    for (kept_index, kept_surface) in kept.surfaces.iter().enumerate() {
        for (tool_index, tool_surface) in tool.surfaces.iter().enumerate() {
            // The box a face states is what lets an analytic surface meet a patch: a bare surface has
            // no parameter domain to seed the march from.
            match bounded_surface_intersection(
                kept_surface,
                domain_of(kept, kept_index),
                tool_surface,
                domain_of(tool, tool_index),
                tolerance.linear,
            ) {
                Ok(curves) => {
                    for curve in curves {
                        trims.push((kept_index, tool_index, curve));
                    }
                }
                Err(error) => {
                    first_refusal.get_or_insert_with(|| error.to_string());
                }
            }
        }
    }
    if trims.is_empty() {
        return Err(refuse(format!(
            "the two bodies' surfaces meet in no curve this closure solves: {}",
            first_refusal.unwrap_or_else(|| "and no pair refused with its own words".to_owned())
        )));
    }
    // Which tool surfaces lie **inside** the kept body: their faces are part of the result.
    let kept_mesh = crate::interference::Prepared::of(kept, tolerance)
        .map_err(|error| refuse(format!("the kept body does not mesh: {error}")))?;
    let tool_meshes = crate::tessellate::tessellate_faces(tool, tolerance)
        .map_err(|error| refuse(format!("the tool does not mesh: {error}")))?;
    let mut inside_tool_surfaces: Vec<usize> = Vec::new();
    for (face_id, triangles) in &tool_meshes {
        let Some(face) = tool
            .shells
            .iter()
            .flat_map(|shell| &shell.faces)
            .find(|face| face.id == *face_id)
        else {
            continue;
        };
        // A surface the kept body **cuts** is part of the result by that cut alone: the trim curve is
        // where the two meet, and it exists. The containment test is for a surface entirely inside, and
        // a face coarse enough to be two triangles — a plate's cap — has no triangle inside even when
        // the cut runs through it.
        let cut = trims
            .iter()
            .any(|(_, tool_index, _)| *tool_index == face.surface.0);
        let inside = triangles.iter().any(|triangle| {
            let middle = Point3::new(
                (triangle.a.x + triangle.b.x + triangle.c.x) / 3.0,
                (triangle.a.y + triangle.b.y + triangle.c.y) / 3.0,
                (triangle.a.z + triangle.b.z + triangle.c.z) / 3.0,
            );
            kept_mesh.contains([middle.x, middle.y, middle.z])
        });
        if cut || inside {
            inside_tool_surfaces.push(face.surface.0);
        }
    }
    let mut body = Body {
        kind: cadio_model::BodyKind::Solid,
        id: builder.id(),
        sweep: None,
        shells: vec![Shell::default()],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: Vec::new(),
        curves: Vec::new(),
        tolerance,
    };
    let mut add_face = |body: &mut Body,
                        surface: &SurfaceDef,
                        sense: Sense,
                        curves: &[&IntersectionCurve]|
     -> Result<(), KernelError> {
        let surface_ref = SurfaceRef(body.surfaces.len());
        body.surfaces.push(surface.clone());
        let mut loops = Vec::new();
        for curve in curves {
            let Some((centre, radius, normal)) = circle_of(&curve.points) else {
                return Err(refuse(
                    "a rim of the assembled body is not a circle, and this closure builds its faces \
                     from circles"
                        .to_owned(),
                ));
            };
            let start = *curve
                .points
                .first()
                .ok_or_else(|| refuse("a rim has no points".to_owned()))?;
            let vertex = builder.id();
            body.vertices.push(Vertex {
                id: vertex,
                point: start,
                tolerance: body.tolerance,
            });
            body.curves.push(CurveDef::Circle {
                centre,
                normal,
                radius,
                start: 0.0,
                span: std::f64::consts::TAU,
            });
            let edge = builder.id();
            body.edges.push(Edge {
                id: edge,
                curve: CurveRef(body.curves.len() - 1),
                vertices: [vertex, vertex],
                tolerance: body.tolerance,
            });
            loops.push(Loop {
                internal: false,
                split: None,
                coedges: vec![Coedge {
                    pcurve: None,
                    edge,
                    sense,
                }],
            });
        }
        let face = Face {
            domain: None,
            id: builder.id(),
            surface: surface_ref,
            sense: Sense::Forward,
            loops,
            tolerance: body.tolerance,
        };
        body.shells[0].faces.push(face);
        Ok(())
    };
    let tool_mesh = Prepared::of(tool, tolerance)
        .map_err(|error| refuse(format!("the tool does not mesh: {error}")))?;
    let kept_by_face = crate::tessellate::tessellate_faces(kept, tolerance)
        .map_err(|error| refuse(format!("the kept body does not mesh: {error}")))?;
    // The kept side: one face per trimmed surface, its loops walked forwards.
    let mut kept_surfaces: Vec<usize> = trims.iter().map(|(kept, _, _)| *kept).collect();
    kept_surfaces.sort_unstable();
    kept_surfaces.dedup();
    for surface in kept_surfaces {
        let curves: Vec<&IntersectionCurve> = trims
            .iter()
            .filter(|(kept, _, _)| *kept == surface)
            .map(|(_, _, curve)| curve)
            .collect();
        // One curve on a surface that carries several faces cuts some of them and not others: a sphere's
        // two hemispheres share one surface, and a plane takes a cap off the northern one. The old-loop
        // rule is applied **per face** — a kept face keeps its own loops and the circle becomes an inner
        // loop on the faces it crosses — which a per-surface replacement cannot express.
        let faces_on_surface: Vec<&Face> = kept
            .shells
            .iter()
            .flat_map(|shell| &shell.faces)
            .filter(|face| face.surface.0 == surface)
            .collect();
        if curves.len() == 1 && faces_on_surface.len() > 1 {
            for face in faces_on_surface {
                if !face_stands_outside(face, &kept_by_face, &tool_mesh) {
                    continue;
                }
                let extra: Vec<&IntersectionCurve> =
                    if cuts_face(&kept.surfaces[surface], face, &kept_by_face, curves[0]) {
                        vec![curves[0]]
                    } else {
                        Vec::new()
                    };
                clone_face_into(&mut body, kept, face, &extra)?;
            }
            continue;
        }
        // A patch face cut in one closed curve keeps the part of itself inside the other body.
        if curves.len() == 1 && matches!(kept.surfaces[surface], SurfaceDef::Nurbs(_)) {
            let SurfaceDef::Nurbs(patch) = &kept.surfaces[surface] else {
                unreachable!("the arm above matched a patch")
            };
            let kept_side = |point: [f64; 3]| !tool_mesh.contains(point);
            let sense = closed_cut_sense(patch, curves[0], &kept_side, tolerance);
            self::add_face(&mut body, &kept.surfaces[surface], sense, &curves)?;
            continue;
        }
        if curves.len() < 2 {
            return Err(refuse(
                "a trimmed face of the kept body is bounded by one curve, so the tool does not cut \
                 through it and this closure cannot say which side to keep"
                    .to_owned(),
            ));
        }
        add_face(&mut body, &kept.surfaces[surface], Sense::Forward, &curves)?;
        // The face's own sense is the surface's; the loops are walked forwards and the body's faces
        // carry their material side through the surface's own normal.
        let last = body.shells[0].faces.len() - 1;
        body.shells[0].faces[last].sense = Sense::Forward;
    }
    // The tool's side: its faces inside the kept body, reversed and walked the other way.
    for surface in inside_tool_surfaces {
        let curves: Vec<&IntersectionCurve> = trims
            .iter()
            .filter(|(_, tool, _)| *tool == surface)
            .map(|(_, _, curve)| curve)
            .collect();
        if curves.is_empty() {
            continue;
        }
        add_face(&mut body, &tool.surfaces[surface], Sense::Reversed, &curves)?;
        let last = body.shells[0].faces.len() - 1;
        body.shells[0].faces[last].sense = Sense::Reversed;
    }
    crate::pcurve::fill_pcurves(&mut body);
    Ok(body)
}

/// Where a point stands on a patch, admitting the residual a sampled rim carries.
///
/// A march's point stands on the patch to its own tolerance, not to the body's: the box is inverted from
/// points a fraction of a parameter short of the edge, and a refusal there would lose a rim this closure
/// can state.
fn invert_on_patch(
    patch: &cadio_model::NurbsSurface,
    point: Point3,
    tolerance: Tolerance,
) -> Option<(f64, f64)> {
    let mut admitted = tolerance.linear.max(1e-9);
    loop {
        match crate::nurbs::invert(patch, point, admitted) {
            Some(found) => return Some(found),
            None if admitted < 1e-2 => admitted *= 10.0,
            None => return None,
        }
    }
}

/// A sampled rim as the curve through its samples: degree one, one control point per sample.
///
/// A cut's rim is known as points, not as a closed form, and a degree-1 spline states exactly those
/// points — its polygon *is* its control points — so nothing is approximated and nothing is kept
/// beside the topology (docs/adr/0037).
fn sampled_curve(samples: Vec<cadio_model::Point2>) -> Option<cadio_model::PCurve> {
    if samples.len() < 2 {
        return None;
    }
    let last = (samples.len() - 1) as f64;
    let mut knots = vec![0.0, 0.0];
    knots.extend((1..samples.len() - 1).map(|index| index as f64 / last));
    knots.extend([1.0, 1.0]);
    Some(cadio_model::PCurve::Nurbs2(cadio_model::NurbsCurve2 {
        degree: 1,
        weights: vec![1.0; samples.len()],
        control: samples,
        knots,
    }))
}

/// A unit vector across a circle's plane.
fn building_direction(normal: &Vector3) -> Vector3 {
    let helper = if normal.z.abs() < 0.9 {
        Vector3::new(0.0, 0.0, 1.0)
    } else {
        Vector3::new(1.0, 0.0, 0.0)
    };
    normal
        .cross(helper)
        .normalized()
        .unwrap_or(Vector3::new(1.0, 0.0, 0.0))
}

/// Whether the curve crosses this face: the face's own triangles and the curve stand on the same side of
/// the sphere's centre. A sphere's two hemispheres share one surface **and** one seam loop, so neither the
/// surface nor the loop can tell them apart; their triangles can.
fn cuts_face(
    surface: &SurfaceDef,
    face: &Face,
    faces: &[(EntityId, Vec<crate::tessellate::Triangle>)],
    curve: &IntersectionCurve,
) -> bool {
    let SurfaceDef::Sphere { centre, .. } = surface else {
        return true;
    };
    let centre = Vector3::from(*centre);
    let Some(middle) = faces
        .iter()
        .find(|(id, _)| *id == face.id)
        .and_then(|(_, triangles)| {
            if triangles.is_empty() {
                return None;
            }
            let mut sum = Vector3::new(0.0, 0.0, 0.0);
            for triangle in triangles {
                for corner in [triangle.a, triangle.b, triangle.c] {
                    sum = sum + Vector3::from(corner);
                }
            }
            Some(sum * (1.0 / (triangles.len() as f64 * 3.0)) - centre)
        })
    else {
        return false;
    };
    curve
        .points
        .first()
        .map(|point| (Vector3::from(*point) - centre).dot(middle) > 0.0)
        .unwrap_or(false)
}

/// Whether a face still has material outside the tool: a removal keeps the faces that do.
fn face_stands_outside(
    face: &Face,
    faces: &[(EntityId, Vec<crate::tessellate::Triangle>)],
    tool: &Prepared,
) -> bool {
    faces
        .iter()
        .find(|(id, _)| *id == face.id)
        .is_some_and(|(_, triangles)| {
            triangles.iter().any(|triangle| {
                let middle = Point3::new(
                    (triangle.a.x + triangle.b.x + triangle.c.x) / 3.0,
                    (triangle.a.y + triangle.b.y + triangle.c.y) / 3.0,
                    (triangle.a.z + triangle.b.z + triangle.c.z) / 3.0,
                );
                !tool.contains([middle.x, middle.y, middle.z])
            })
        })
}

/// Copy a face of the kept body into the result: its own loops stay, the new circles become inner ones.
///
/// The rim is drawn as four quarter arcs. `mass` measures a band's height between its two rims' middles,
/// and a rim drawn as one edge with a single vertex has no corners — its middle is a point on it, so the
/// band would be read as a cap as tall as the radius.
fn clone_face_into(
    body: &mut Body,
    source: &Body,
    face: &Face,
    extra: &[&IntersectionCurve],
) -> Result<(), KernelError> {
    let mut builder = next_id(body);
    let surface_ref = SurfaceRef(body.surfaces.len());
    body.surfaces.push(source.surfaces[face.surface.0].clone());
    let mut loops: Vec<Loop> = Vec::new();
    // One new vertex per old vertex: an arc's end and the next arc's start are the same corner, and
    // copying them twice breaks the chain of the rim.
    let mut corners: std::collections::BTreeMap<EntityId, EntityId> =
        std::collections::BTreeMap::new();
    for loop_ in &face.loops {
        let mut coedges: Vec<Coedge> = Vec::new();
        for coedge in &loop_.coedges {
            let edge = source
                .edges
                .iter()
                .find(|edge| edge.id == coedge.edge)
                .ok_or_else(|| {
                    refuse("a kept face names an edge the body does not have".to_owned())
                })?;
            let mut vertices = [EntityId::new(0); 2];
            for (slot, id) in edge.vertices.iter().enumerate() {
                if let Some(found) = corners.get(id) {
                    vertices[slot] = *found;
                    continue;
                }
                let vertex = source.vertex(*id).ok_or_else(|| {
                    refuse("a kept edge names a vertex it does not have".to_owned())
                })?;
                let fresh = builder.id();
                body.vertices.push(Vertex {
                    id: fresh,
                    point: vertex.point,
                    tolerance: body.tolerance,
                });
                corners.insert(*id, fresh);
                vertices[slot] = fresh;
            }
            let curve = source
                .curve(edge.curve)
                .ok_or_else(|| refuse("a kept edge names a curve it does not have".to_owned()))?;
            body.curves.push(curve.clone());
            let fresh = builder.id();
            body.edges.push(Edge {
                id: fresh,
                curve: CurveRef(body.curves.len() - 1),
                vertices,
                tolerance: body.tolerance,
            });
            coedges.push(Coedge {
                pcurve: coedge.pcurve.clone(),
                edge: fresh,
                sense: coedge.sense,
            });
        }
        loops.push(Loop {
            internal: loop_.internal,
            coedges,
            split: loop_.split,
        });
    }
    for curve in extra {
        let Some((centre, radius, normal)) = circle_of(&curve.points) else {
            return Err(refuse(
                "a rim added to a kept face is not a circle, and this closure adds circles"
                    .to_owned(),
            ));
        };
        let quarter = std::f64::consts::FRAC_PI_2;
        let across = building_direction(&normal);
        let up = normal.cross(across);
        let mut coedges: Vec<Coedge> = Vec::new();
        let mut first = EntityId::new(0);
        for step in 0..4usize {
            let angle = step as f64 * quarter;
            let point: Vector3 = Vector3::from(centre)
                + across * (radius * angle.cos())
                + up * (radius * angle.sin());
            let vertex = builder.id();
            body.vertices.push(Vertex {
                id: vertex,
                point: Point3::new(point.x, point.y, point.z),
                tolerance: body.tolerance,
            });
            if step == 0 {
                first = vertex;
            }
            body.curves.push(CurveDef::Circle {
                centre,
                normal,
                radius,
                start: angle,
                span: quarter,
            });
            let edge = builder.id();
            body.edges.push(Edge {
                id: edge,
                curve: CurveRef(body.curves.len() - 1),
                vertices: [vertex, EntityId::new(0)],
                tolerance: body.tolerance,
            });
            coedges.push(Coedge {
                pcurve: None,
                edge,
                sense: face.sense,
            });
        }
        let starts: Vec<EntityId> = coedges
            .iter()
            .map(|coedge| {
                body.edges
                    .iter()
                    .find(|edge| edge.id == coedge.edge)
                    .map(|edge| edge.vertices[0])
                    .unwrap_or(first)
            })
            .collect();
        for (step, coedge) in coedges.iter().enumerate() {
            let next = starts[(step + 1) % 4];
            if let Some(edge) = body.edges.iter_mut().find(|edge| edge.id == coedge.edge) {
                edge.vertices[1] = next;
            }
        }
        loops.push(Loop {
            // A rim added to a face it does not bound is a **hole** in that face: the bore's circle carves it, so
            // the face keeps its own outer boundary and gains this internal one.
            internal: true,
            split: None,
            coedges,
        });
    }
    let id = builder.id();
    body.shells[0].faces.push(Face {
        domain: None,
        id,
        surface: surface_ref,
        sense: face.sense,
        loops,
        tolerance: body.tolerance,
    });
    Ok(())
}

/// A bore through a ball, which is the sphere-and-cylinder case of [`remove`].
#[allow(deprecated)]
pub fn bore(ball: &Body, tool: &Body, tolerance: Tolerance) -> Result<Body, KernelError> {
    remove(ball, tool, tolerance)
}

/// The circle a rim's own points lie on: its centre, radius and the plane's normal.
///
/// The points are a **rim** — a closed chain, coplanar, at one radius — and a chain that is not all three is
/// refused instead of averaged into a circle it does not lie on. The previous version took the mean of the
/// points as the centre and the mean distance as the radius, which for an open arc puts the centre *inside* the
/// arc: a quarter arc of radius `R` came out about `0.44 R` from the true centre, and every caller then minted
/// a full turn from that number.
fn circle_of(points: &[Point3]) -> Option<(Point3, f64, Vector3)> {
    let first = *points.first()?;
    let last = *points.last()?;
    if points.len() < 3 {
        return None;
    }
    // The fit's own residual, relative to how big the rim is: a rim that misses its own circle by more than
    // this was never a circle, and the caller refuses it by name.
    let span = points
        .iter()
        .map(|point| point.distance(first))
        .fold(0.0f64, f64::max);
    if span <= 0.0 {
        return None;
    }
    let residual = span * 1e-6;
    // A rim closes: its ends are one step apart, not one arc apart. A chain that is sampled *without*
    // repeating its first point is still closed (the wrap is the step), and a chain whose ends stand many steps
    // away from each other is an open arc — which these callers would otherwise turn into a full circle.
    let steps = points.len() - 1;
    let spacing = (0..steps)
        .map(|index| points[index].distance(points[index + 1]))
        .sum::<f64>()
        / steps as f64;
    if spacing <= 0.0 || first.distance(last) > 3.0 * spacing {
        return None;
    }
    // Three points spread over the rim, so the circumcircle is not fitted through two neighbours. A rim with
    // only three points has no fourth to pick, and `len / 4` on it would hand back the first point twice.
    let (one, two, three) = if points.len() >= 4 {
        (
            first,
            *points.get(points.len() / 3)?,
            *points.get(2 * points.len() / 3)?,
        )
    } else {
        (first, *points.get(1)?, *points.get(2)?)
    };
    let (centre, radius, normal) = circumcircle(one, two, three)?;
    let normal = normal.normalized()?;
    for point in points {
        let offset = Vector3::from(*point) - Vector3::from(centre);
        if (offset.length() - radius).abs() > residual {
            return None;
        }
        // And the rim lies in one plane: a helix sampled finely is not a circle.
        if offset.dot(normal).abs() > residual {
            return None;
        }
    }
    Some((centre, radius, normal))
}

/// The circle through three points: its centre, radius, and the plane's normal (not normalised).
fn circumcircle(a: Point3, b: Point3, c: Point3) -> Option<(Point3, f64, Vector3)> {
    let u = Vector3::from(b) - Vector3::from(a);
    let v = Vector3::from(c) - Vector3::from(a);
    let normal = u.cross(v);
    let (uu, vv, uv) = (u.dot(u), v.dot(v), u.dot(v));
    let determinant = uu * vv - uv * uv;
    if determinant.abs() <= f64::MIN_POSITIVE {
        return None;
    }
    // The centre solves `2 (p - a) · u = |u|²` and `2 (p - a) · v = |v|²` in the plane's own basis.
    let alpha = (uu * vv - uv * vv) / (2.0 * determinant);
    let beta = (uu * vv - uv * uu) / (2.0 * determinant);
    let centre = Vector3::from(a) + u * alpha + v * beta;
    let radius = (centre - Vector3::from(a)).length();
    if radius <= 0.0 {
        return None;
    }
    Some((Point3::new(centre.x, centre.y, centre.z), radius, normal))
}

/// The part both bodies hold.
///
/// A curved intersection is not a removal: both bodies' faces that stand inside the other are part of
/// the result, and where two cylinders cross, each lobe's boundary is two faces of the **same** pair of
/// arcs. The arcs are taken from the intersection curves once and shared, each face records the
/// (angle, height) it sees them at, and the mesher builds the band from that domain rather than pairing
/// two rims in space.
fn refuse(reason: String) -> KernelError {
    KernelError::unsupported(
        Capability::Boolean(crate::capability::BooleanOperation::Removal),
        reason,
    )
}

/// The sense a patch face cut in one **closed** curve must carry: the side of the cut that is kept.
///
/// `Forward` means the part toward `v1`, `Reversed` the part toward `v0`. The answer comes from the other
/// body's material, sampled *inside* the surface beside the cut, so it does not depend on the direction the
/// march happened to walk the rim — which is what made the same cut a cap in a removal and the band below it
/// in an intersection.
fn closed_cut_sense(
    patch: &cadio_model::NurbsSurface,
    curve: &IntersectionCurve,
    keep: &dyn Fn([f64; 3]) -> bool,
    tolerance: Tolerance,
) -> Sense {
    let (us, vs) = patch.domain();
    let mut rim: Vec<(f64, f64)> = Vec::with_capacity(curve.points.len());
    for point in &curve.points {
        let mut admitted = tolerance.linear.max(1e-9);
        let found = loop {
            match crate::nurbs::invert(patch, *point, admitted) {
                Some(found) => break Some(found),
                None if admitted < 1e-2 => admitted *= 10.0,
                None => break None,
            }
        };
        match found {
            Some(found) => rim.push(found),
            None => return Sense::Forward,
        }
    }
    if rim.len() < 3 {
        return Sense::Forward;
    }
    let middle = rim[rim.len() / 2];
    let v = middle.1 + (vs[1] - middle.1) * 0.25;
    let _ = us;
    let point = crate::nurbs::evaluate(patch, middle.0, v).0;
    if keep([point.x, point.y, point.z]) {
        Sense::Forward
    } else {
        Sense::Reversed
    }
}

/// The edge a rim already has, and the sense its cell gave the coedge standing on it.
///
/// A rim is **one edge** with its cells on either side of it, so a face that stands on a rim another face
/// has already built reuses that edge instead of minting a second one (ADR 0035). Two edges on one circle
/// are two boundary edges where the solid has one, and `validate` refuses the body as `EdgeUse`.
///
/// Only a **whole turn** is a rim here: a quarter arc of the same circle is a different edge, and sharing it
/// would weld a face to a boundary it does not have.
fn rim_edge(
    body: &Body,
    centre: Point3,
    radius: f64,
    normal: Vector3,
) -> Option<(EntityId, Sense)> {
    body.edges.iter().find_map(|edge| {
        let curve = body.curve(edge.curve)?;
        let CurveDef::Circle {
            centre: at,
            normal: axis,
            radius: arc,
            span,
            ..
        } = curve
        else {
            return None;
        };
        let parallel = axis
            .normalized()
            .zip(normal.normalized())
            .is_some_and(|(one, two)| (one.dot(two).abs() - 1.0).abs() <= 1e-9);
        let whole_turn = (span.abs() - std::f64::consts::TAU).abs() <= 1e-9;
        let same = whole_turn
            && at.distance(centre) <= edge.tolerance.linear
            && (arc - radius).abs() <= edge.tolerance.linear
            && parallel;
        if !same {
            return None;
        }
        // The sense the face already on this edge stated, which is the one the next face has to walk against.
        let standing = body
            .shells
            .iter()
            .flat_map(|shell| &shell.faces)
            .flat_map(|face| &face.loops)
            .flat_map(|loop_| &loop_.coedges)
            .find(|coedge| coedge.edge == edge.id)
            .map(|coedge| coedge.sense)
            .unwrap_or(Sense::Forward);
        Some((edge.id, standing))
    })
}

/// One face on a surface, bounded by the curves' own rims.
fn add_face(
    body: &mut Body,
    surface: &SurfaceDef,
    sense: Sense,
    curves: &[&IntersectionCurve],
) -> Result<(), KernelError> {
    let mut builder = next_id(body);
    let surface_ref = SurfaceRef(body.surfaces.len());
    body.surfaces.push(surface.clone());
    let mut loops = Vec::new();
    for curve in curves {
        let Some((centre, radius, normal)) = circle_of(&curve.points) else {
            return Err(refuse(
                "a rim of the assembled body is not a circle, and this closure builds its faces from \
                 circles"
                    .to_owned(),
            ));
        };
        // The second face on a rim walks the shared edge the other way than the face already on it — whatever
        // this face was asked for, a closed shell uses every edge once `Forward` and once `Reversed`.
        let (edge, coedge_sense) = match rim_edge(body, centre, radius, normal) {
            Some((edge, standing)) => (edge, standing.flipped()),
            None => {
                let start = *curve
                    .points
                    .first()
                    .ok_or_else(|| refuse("a rim has no points".to_owned()))?;
                let vertex = builder.id();
                body.vertices.push(Vertex {
                    id: vertex,
                    point: start,
                    tolerance: body.tolerance,
                });
                body.curves.push(CurveDef::Circle {
                    centre,
                    normal,
                    radius,
                    start: 0.0,
                    span: std::f64::consts::TAU,
                });
                let edge = builder.id();
                body.edges.push(Edge {
                    id: edge,
                    curve: CurveRef(body.curves.len() - 1),
                    vertices: [vertex, vertex],
                    tolerance: body.tolerance,
                });
                (edge, sense)
            }
        };
        // The rim is stated **from the edge's own circle**, not from the march's samples: the two are
        // statements of one rim, and a pcurve read off the march would be a second one, agreeing with
        // the edge only where the march happened to land on it (docs/adr/0037).
        let pcurve = match surface {
            SurfaceDef::Nurbs(patch) => {
                let steps = curve.points.len().clamp(8, 64);
                let circle = body
                    .edge(edge)
                    .and_then(|e| body.curve(e.curve))
                    .expect("rim edge must reference a valid curve");
                sampled_curve(
                    (0..=steps)
                        .filter_map(|step| {
                            let t = step as f64 / steps as f64;
                            let curve_t = match coedge_sense {
                                Sense::Forward => t,
                                Sense::Reversed => 1.0 - t,
                            };
                            invert_on_patch(patch, circle.point_at(curve_t), body.tolerance)
                        })
                        .map(|(u, v)| cadio_model::Point2::new(u, v))
                        .collect(),
                )
            }
            _ => None,
        };
        loops.push(Loop {
            internal: false,
            split: None,
            coedges: vec![Coedge {
                pcurve,
                edge,
                sense: coedge_sense,
            }],
        });
    }
    // A trimmed patch still states the box its surface covers: the mass term and the mesher both read
    // it, and a face that left it unstated measured nothing at all.
    let domain = match surface {
        SurfaceDef::Nurbs(patch) => {
            let (us, vs) = patch.domain();
            Some(cadio_model::Domain::new(us[0], us[1], vs[0], vs[1]))
        }
        _ => None,
    };
    let face = Face {
        domain,
        id: builder.id(),
        surface: surface_ref,
        sense,
        loops,
        tolerance: body.tolerance,
    };
    body.shells[0].faces.push(face);
    Ok(())
}
