//! Booleans: a tool removed from a plate, and two solids combined cell by cell.
//!
//! Two closures, both stated where they are checked. `cut` removes a cylindrical tool from an
//! axis-aligned plate, with the tool's axis perpendicular **or oblique** to the caps — an
//! oblique axis leaves an elliptical rim, and a cap plane parallel to the axis is refused
//! because it meets the wall in lines rather than a rim. `combine_bodies` (in
//! `solid_boolean`) unions, subtracts and intersects planar-faced solids, convex or concave,
//! by subdividing and classifying cells.
//!
//! Everything outside those closures is refused by name rather than approximated.

use std::collections::BTreeSet;

use cadio_model::{
    Body, Builder, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Point3, Sense, Shell,
    SurfaceDef, SurfaceRef, Tolerance, TopologyJournal, Vector3, Vertex,
};

use crate::capability::{BooleanOperation, Capability};
use crate::cell_tracker::signatures_of;
use crate::error::KernelError;
use crate::intersect::{IntersectError, IntersectionCurve, surface_intersection};

/// A cylindrical tool, given by where it stands and how wide it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hole {
    pub centre_x: f64,
    pub centre_y: f64,
    pub radius: f64,
}

impl Hole {
    pub fn at(centre_x: f64, centre_y: f64, radius: f64) -> Self {
        Self {
            centre_x,
            centre_y,
            radius,
        }
    }
}

/// A cylindrical tool that runs from one z to another, given by where it stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rod {
    pub hole: Hole,
    /// The tool's own extent along z. For a union the tool must reach past both
    /// of the box's caps: a tool that stops inside the box adds nothing there.
    pub from_z: f64,
    pub to_z: f64,
}

impl Rod {
    pub fn new(hole: Hole, from_z: f64, to_z: f64) -> Self {
        Self {
            hole,
            from_z: from_z.min(to_z),
            to_z: from_z.max(to_z),
        }
    }
}

/// Merge a cylindrical rod that passes entirely through an axis-aligned box, with
/// both of the rod's ends outside it.
pub fn union_through_rod(target: &Body, rod: Rod) -> Result<Body, KernelError> {
    let operation = BooleanOperation::Union;
    let bounds = bounds_of(target, operation)?;
    let Hole {
        centre_x,
        centre_y,
        radius,
    } = rod.hole;
    if !(radius.is_finite() && radius > 0.0) {
        return Err(KernelError::Degenerate {
            what: "the rod radius must be a positive distance",
        });
    }
    let (x0, x1, y0, y1, z0, z1) = bounds;
    let margin = target.tolerance.linear.max(radius * 1e-6);
    if centre_x - radius <= x0 + margin
        || centre_x + radius >= x1 - margin
        || centre_y - radius <= y0 + margin
        || centre_y + radius >= y1 - margin
    {
        return Err(KernelError::unsupported(
            Capability::Boolean(operation),
            "a rod that breaks the wall of the box is not implemented: the intersection would \
             not be a through cylinder",
        ));
    }
    // A rod that ends inside the box is a bump, whose cylinder would have to be
    // trimmed against a cap. Refused, not approximated by a full band.
    if rod.from_z >= z0 - margin || rod.to_z <= z1 + margin {
        return Err(KernelError::unsupported(
            Capability::Boolean(operation),
            "a rod whose ends are not both outside the box is not implemented",
        ));
    }
    let mut body = build_union(bounds, rod);
    crate::pcurve::fill_pcurves(&mut body);
    crate::validate::validate(&body).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(body)
}

/// Remove a cylindrical hole that passes entirely through an axis-aligned box.
pub fn cut_through_hole(target: &Body, hole: Hole) -> Result<Body, KernelError> {
    let bounds = bounds_of(target, BooleanOperation::Removal)?;
    if !(hole.radius.is_finite() && hole.radius > 0.0) {
        return Err(KernelError::Degenerate {
            what: "the hole radius must be a positive distance",
        });
    }
    // A hole that breaks the wall is not a hole: it is a notch, which this
    // closure does not cover.
    let margin = target.tolerance.linear.max(hole.radius * 1e-6);
    if hole.centre_x - hole.radius <= bounds.0 + margin
        || hole.centre_x + hole.radius >= bounds.1 - margin
        || hole.centre_y - hole.radius <= bounds.2 + margin
        || hole.centre_y + hole.radius >= bounds.3 - margin
    {
        return Err(KernelError::unsupported(
            Capability::Boolean(BooleanOperation::Removal),
            "a hole that breaks the wall of the box is a notch, which is not implemented",
        ));
    }
    let mut body = build(bounds, hole);
    crate::pcurve::fill_pcurves(&mut body);
    crate::validate::validate(&body).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(body)
}

/// Remove the part of a cylindrical tool that lies inside a plate.
///
/// The first boolean whose boundary is not read from a profile outline. Each cap's hole rim
/// is where that cap's plane meets the tool's lateral surface — a **circle** when the axis is
/// perpendicular to the cap, an **ellipse** (semi-axes `r` and `r / sin φ`) when it is oblique —
/// and the seam on the tool's wall is the axial line the plane through the axis cuts. The
/// perpendicular rims come from [`surface_intersection`]; the oblique rim's axes are stated
/// here, because a section is not a curve that module returns as data.
///
/// Cut `tool` from `target`: uses the exact planar-plate cylindrical through-hole fast-path
/// when applicable, and routes general/curved solid operands through [`crate::fuse::general_fuse`].
pub fn cut(target: &Body, tool: &Body) -> Result<Body, KernelError> {
    cut_journalled(target, tool).map(|(body, _)| body)
}

/// Cut `tool` from `target` and return the resulting body together with its [`TopologyJournal`].
///
/// Uses the exact planar-plate cylindrical through-hole fast-path when applicable, and routes
/// general/curved solid operands through [`crate::fuse::general_fuse`].
pub fn cut_journalled(target: &Body, tool: &Body) -> Result<(Body, TopologyJournal), KernelError> {
    let fast_tol = Tolerance::for_scale(target.extent());
    let is_planar_plate = plate_of(target, BooleanOperation::Removal, fast_tol.linear).is_ok();
    let has_general_curved = |body: &Body| {
        body.surfaces.iter().any(|surface| {
            !matches!(
                surface,
                SurfaceDef::Plane { .. } | SurfaceDef::Cylinder { .. } | SurfaceDef::Cone { .. }
            )
        })
    };
    if !is_planar_plate || has_general_curved(target) || has_general_curved(tool) {
        let general_tol = Tolerance::for_scale(target.extent().max(tool.extent()));
        match crate::fuse::general_fuse(target, tool, BooleanOperation::Removal, general_tol) {
            Ok(res) => return Ok((res.body, res.journal)),
            Err(general_err) => {
                if !has_general_curved(target)
                    && !has_general_curved(tool)
                    && let Err(fast_err) = cut_planar_plate(target, tool, fast_tol)
                {
                    return Err(fast_err);
                }
                return Err(general_err);
            }
        }
    }
    let out = cut_planar_plate(target, tool, fast_tol)?;
    let journal = planar_plate_cut_journal(target, &out, fast_tol);
    Ok((out, journal))
}

fn planar_plate_cut_journal(before: &Body, after: &Body, tolerance: Tolerance) -> TopologyJournal {
    let mut journal = TopologyJournal::default();
    let before_faces: Vec<&Face> = before.shells.iter().flat_map(|s| &s.faces).collect();
    let after_faces: Vec<&Face> = after.shells.iter().flat_map(|s| &s.faces).collect();

    let mut before_ids: Vec<EntityId> = before_faces.iter().map(|f| f.id).collect();
    before_ids.extend(before.edges.iter().map(|e| e.id));
    before_ids.extend(before.vertices.iter().map(|v| v.id));

    let mut after_ids: Vec<EntityId> = after_faces.iter().map(|f| f.id).collect();
    after_ids.extend(after.edges.iter().map(|e| e.id));
    after_ids.extend(after.vertices.iter().map(|v| v.id));

    let sig_before = signatures_of(before, &before_ids);
    let sig_after = signatures_of(after, &after_ids);
    let plane_tol = (tolerance.linear * 10.0).max(1e-5);

    let mut matched_faces = BTreeSet::new();
    for face in &before_faces {
        let Some(sb) = sig_before.get(&face.id) else {
            continue;
        };
        let Some(SurfaceDef::Plane {
            origin: ob,
            normal: nb,
        }) = before.surface(face.surface)
        else {
            continue;
        };
        let Some(nb_u) = nb.normalized() else {
            continue;
        };
        let out_b = if face.sense == Sense::Forward {
            nb_u
        } else {
            nb_u * -1.0
        };
        let mut best: Option<((u8, u8, u64, u64), EntityId)> = None;
        for cand in &after_faces {
            if matched_faces.contains(&cand.id) {
                continue;
            }
            let Some(sa) = sig_after.get(&cand.id) else {
                continue;
            };
            if sa.kind != sb.kind || sa.normal != sb.normal {
                continue;
            }
            let Some(SurfaceDef::Plane {
                origin: oa,
                normal: na,
            }) = after.surface(cand.surface)
            else {
                continue;
            };
            let Some(na_u) = na.normalized() else {
                continue;
            };
            let out_a = if cand.sense == Sense::Forward {
                na_u
            } else {
                na_u * -1.0
            };
            if out_b.dot(out_a) <= 1.0 - 1e-6 || (*oa - *ob).dot(out_b).abs() > plane_tol {
                continue;
            }
            let rank = sa.apart_from(sb);
            if best.is_none_or(|(standing, best_id)| (rank, cand.id) < (standing, best_id)) {
                best = Some((rank, cand.id));
            }
        }
        if let Some((_, out_id)) = best {
            matched_faces.insert(out_id);
            if out_id != face.id {
                journal.split(face.id, vec![out_id]);
            }
        }
    }
    for cand in &after_faces {
        if !matched_faces.contains(&cand.id) {
            journal.created(cand.id);
        }
    }

    let mut matched_edges = BTreeSet::new();
    for edge in &before.edges {
        let Some(sb) = sig_before.get(&edge.id) else {
            continue;
        };
        let mut best: Option<((u8, u8, u64, u64), EntityId)> = None;
        for cand in &after.edges {
            if matched_edges.contains(&cand.id) {
                continue;
            }
            let Some(sa) = sig_after.get(&cand.id) else {
                continue;
            };
            if sa.kind != sb.kind {
                continue;
            }
            let rank = sa.apart_from(sb);
            if rank.2 > 100 || rank.3 > 100 {
                continue;
            }
            if best.is_none_or(|(standing, best_id)| (rank, cand.id) < (standing, best_id)) {
                best = Some((rank, cand.id));
            }
        }
        if let Some((_, out_id)) = best {
            matched_edges.insert(out_id);
            if out_id != edge.id {
                journal.split(edge.id, vec![out_id]);
            }
        }
    }
    for cand in &after.edges {
        if !matched_edges.contains(&cand.id) {
            journal.created(cand.id);
        }
    }

    let mut matched_vertices = BTreeSet::new();
    for vertex in &before.vertices {
        let Some(sb) = sig_before.get(&vertex.id) else {
            continue;
        };
        let mut best: Option<((u8, u8, u64, u64), EntityId)> = None;
        for cand in &after.vertices {
            if matched_vertices.contains(&cand.id) {
                continue;
            }
            let Some(sa) = sig_after.get(&cand.id) else {
                continue;
            };
            if sa.kind != sb.kind {
                continue;
            }
            let rank = sa.apart_from(sb);
            if rank.2 > 100 {
                continue;
            }
            if best.is_none_or(|(standing, best_id)| (rank, cand.id) < (standing, best_id)) {
                best = Some((rank, cand.id));
            }
        }
        if let Some((_, out_id)) = best {
            matched_vertices.insert(out_id);
            if out_id != vertex.id {
                journal.split(vertex.id, vec![out_id]);
            }
        }
    }
    for cand in &after.vertices {
        if !matched_vertices.contains(&cand.id) {
            journal.created(cand.id);
        }
    }

    journal
}

fn cut_planar_plate(target: &Body, tool: &Body, tolerance: Tolerance) -> Result<Body, KernelError> {
    let operation = BooleanOperation::Removal;
    let unsupported =
        |reason: &'static str| KernelError::unsupported(Capability::Boolean(operation), reason);

    let bounds = plate_of(target, operation, tolerance.linear)?;
    let (x0, x1, y0, y1, z0, z1) = bounds;
    let cylinder = cylinder_tool(tool, operation, tolerance)?;

    // The two hole rims: each cap plane against the tool's lateral surface. A section
    // that is an ellipse, a pair of lines or nothing means the axis does not pass
    // perpendicularly through both caps, and that is refused with the section's own
    // shape as the evidence.
    let mut sections = Vec::with_capacity(2);
    for surface in &target.surfaces {
        let SurfaceDef::Plane { normal, .. } = *surface else {
            continue;
        };
        if normal.dot(Vector3::new(0.0, 0.0, 1.0)).abs() < 1.0 - tolerance.angular {
            continue;
        }
        // Perpendicular to the cap: the rim is a circle, read from the intersection module.
        // Oblique: the rim is an ellipse, and its axes are stated here because a section is
        // not a curve the module returns as data.
        let perpendicular = normal.dot(cylinder.axis).abs() >= 1.0 - tolerance.angular;
        let section = if perpendicular {
            let curves = surface_intersection(surface, &cylinder.lateral, tolerance.linear)
                .map_err(|error| refused(error, operation))?;
            cap_section(&curves, cylinder.axis, tolerance.linear, operation)?
        } else {
            let SurfaceDef::Plane { origin, normal } = *surface else {
                unreachable!("the loop only visits planes")
            };
            let SurfaceDef::Cylinder { radius, .. } = cylinder.lateral else {
                return Err(unsupported(
                    "the tool must be a cylinder: one cylindrical wall and two planar ends",
                ));
            };
            oblique_section(
                origin,
                normal,
                cylinder.origin,
                cylinder.axis,
                radius,
                tolerance.linear,
                operation,
            )?
        };
        sections.push(section);
    }
    if sections.len() != 2 {
        return Err(unsupported(
            "the target must be a plate: two caps perpendicular to the tool's axis",
        ));
    }
    sections.sort_by(|one, other| one.centre.z.total_cmp(&other.centre.z));
    let (bottom, top) = (&sections[0], &sections[1]);

    // The tool's own ends, as heights on its axis. Both have to clear the plate: a tool
    // that stops inside makes a blind pocket, whose floor this closure does not build.
    let end = |distance: f64| cylinder.origin.z + cylinder.axis.z * distance;
    let (tool_low, tool_high) = {
        let (one, other) = (end(cylinder.from), end(cylinder.to));
        (one.min(other), one.max(other))
    };
    for end in [tool_low, tool_high] {
        if (end - z0).abs() <= tolerance.linear || (end - z1).abs() <= tolerance.linear {
            return Err(unsupported(
                "a tool end lies in the plane of a plate cap: coincident faces are outside \
                 this closure",
            ));
        }
    }
    if tool_high < z0 - tolerance.linear || tool_low > z1 + tolerance.linear {
        return Err(unsupported(
            "the tool lies entirely outside the plate along its axis, so it removes nothing",
        ));
    }
    if tool_low >= z0 - tolerance.linear || tool_high <= z1 + tolerance.linear {
        return Err(unsupported(
            "the tool is not fully penetrating: a blind pocket needs a floor this closure \
             does not build",
        ));
    }

    // The tool has to leave all four walls intact. Its rims are the ruler: sampled, because an
    // ellipse's reach is not its semi-axes along x and y, so the bounding box is measured on
    // the curve rather than assumed from its parameters.
    let mut reach = (
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
    );
    for rim in [&bottom.rim, &top.rim] {
        for point in rim_points(rim) {
            reach.0 = reach.0.min(point.x);
            reach.1 = reach.1.max(point.x);
            reach.2 = reach.2.min(point.y);
            reach.3 = reach.3.max(point.y);
        }
    }
    if reach.1 <= x0 + tolerance.linear
        || reach.0 >= x1 - tolerance.linear
        || reach.3 <= y0 + tolerance.linear
        || reach.2 >= y1 - tolerance.linear
    {
        return Err(unsupported(
            "the tool lies entirely outside the plate's outline, so it removes nothing",
        ));
    }
    for surface in &target.surfaces {
        let SurfaceDef::Plane { normal, .. } = *surface else {
            continue;
        };
        if normal.dot(Vector3::new(0.0, 0.0, 1.0)).abs() >= 1.0 - tolerance.angular {
            continue;
        }
        match surface_intersection(surface, &cylinder.lateral, tolerance.linear) {
            Ok(curves) if curves.is_empty() => {}
            Ok(_) => {
                return Err(unsupported(
                    "the tool's axis is not strictly inside the plate's outline by more than \
                     its radius, so it would exit through a side wall",
                ));
            }
            Err(IntersectError::Tangent) => {
                return Err(unsupported(
                    "the tool is tangent to a side wall of the plate",
                ));
            }
            Err(error) => return Err(refused(error, operation)),
        }
    }

    // The seam is the axial line where the plane through the tool's axis meets its wall.
    // The module returns both lines of that plane; the positive side of the wall's own
    // first in-plane direction is the one the rims start on.
    let (across, along_seam) = CurveDef::basis(cylinder.axis);
    let seam_plane = SurfaceDef::plane(cylinder.origin, along_seam);
    let lines = surface_intersection(&seam_plane, &cylinder.lateral, tolerance.linear)
        .map_err(|error| refused(error, operation))?;
    if lines.len() != 2 {
        return Err(unsupported(
            "the seam plane does not cut the tool's wall in two axial lines",
        ));
    }
    let not_two_lines =
        || unsupported("the seam plane does not cut the tool's wall in two axial lines");
    let mut on_positive_side = false;
    for line in &lines {
        if line.closed || line.points.len() != 2 {
            return Err(not_two_lines());
        }
        let radial = line.points[0] - cylinder.origin;
        let radial = radial - cylinder.axis * radial.dot(cylinder.axis);
        if radial.dot(across) <= 0.0 {
            continue;
        }
        let direction = line.points[1] - line.points[0];
        if direction
            .normalized()
            .is_none_or(|direction| direction.dot(cylinder.axis).abs() < 1.0 - tolerance.angular)
        {
            return Err(not_two_lines());
        }
        on_positive_side = true;
    }
    if !on_positive_side {
        return Err(not_two_lines());
    }

    let SurfaceDef::Cylinder { .. } = cylinder.lateral else {
        return Err(unsupported(
            "the tool must be a cylinder: one cylindrical wall and two planar ends",
        ));
    };
    let mut body = build_through(bounds, bottom, top, cylinder.axis, cylinder.lateral);
    crate::pcurve::fill_pcurves(&mut body);
    crate::validate::validate(&body).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(body)
}

/// A round feature on a plate, as the closure reads it and builds it.
///
/// A feature opens on one horizontal plane and ends on another: a boss stands up from the plane
/// it opens on, a pocket is cut down from it, and the plane it opens on is the plate's top face,
/// another feature's top, or another feature's floor. That is what makes a pocket in the top of
/// a boss an ordinary feature rather than a new closure.
#[derive(Clone, Copy, Debug, PartialEq)]
enum RoundFeature {
    /// Material standing up from `rim` to `top`.
    Boss {
        centre: (f64, f64),
        radius: f64,
        rim: f64,
        top: f64,
    },
    /// Material cut down from `rim` to `floor`.
    Pocket {
        centre: (f64, f64),
        radius: f64,
        rim: f64,
        floor: f64,
    },
    /// Material removed from `top` down to `bottom`: a hole whose ends are both holes in faces,
    /// so it has no floor of its own. A hole through the whole plate is the case where the two
    /// faces are its caps.
    Hole {
        centre: (f64, f64),
        radius: f64,
        top: f64,
        bottom: f64,
    },
}

impl RoundFeature {
    fn centre(self) -> (f64, f64) {
        match self {
            RoundFeature::Boss { centre, .. }
            | RoundFeature::Pocket { centre, .. }
            | RoundFeature::Hole { centre, .. } => centre,
        }
    }

    fn radius(self) -> f64 {
        match self {
            RoundFeature::Boss { radius, .. }
            | RoundFeature::Pocket { radius, .. }
            | RoundFeature::Hole { radius, .. } => radius,
        }
    }

    /// The plane the feature ends at, which is the face the closure writes as a disc.
    fn end(self) -> Option<f64> {
        match self {
            RoundFeature::Boss { top, .. } => Some(top),
            RoundFeature::Pocket { floor, .. } => Some(floor),
            RoundFeature::Hole { .. } => None,
        }
    }

    /// Every plane the feature opens on: one for a boss or a pocket, two for a hole.
    fn openings(self) -> Vec<f64> {
        match self {
            RoundFeature::Boss { rim, .. } | RoundFeature::Pocket { rim, .. } => vec![rim],
            RoundFeature::Hole { top, bottom, .. } => vec![top, bottom],
        }
    }
}

/// A circle read off a face: where it is, how big, and which height it sits at.
#[derive(Clone, Copy, Debug)]
struct ReadCircle {
    centre: (f64, f64),
    radius: f64,
    z: f64,
}

/// A wall read off a body: the two heights its rims sit at, the circle they share, and which way
/// the material lies — a boss's wall faces away from its axis, a pocket's at it.
#[derive(Clone, Copy, Debug)]
struct ReadWall {
    low: f64,
    high: f64,
    centre: (f64, f64),
    radius: f64,
    outward: bool,
}

/// A plate with round features on its horizontal faces.
#[derive(Clone, Debug)]
struct PlateLike {
    bounds: (f64, f64, f64, f64, f64, f64),
    features: Vec<RoundFeature>,
}

fn cylinder_surface(centre: (f64, f64), z: f64, radius: f64) -> SurfaceDef {
    SurfaceDef::Cylinder {
        origin: Point3::new(centre.0, centre.1, z),
        axis: Vector3::new(0.0, 0.0, 1.0),
        radius,
    }
}

fn same_point(centre: (f64, f64), other: (f64, f64), tolerance: f64) -> bool {
    (centre.0 - other.0).abs() <= tolerance && (centre.1 - other.1).abs() <= tolerance
}

/// Read a plate with round features out of a body.
///
/// The closure builds these bodies itself, so reading one is a matter of naming the pieces it
/// wrote: the box's two caps, the circles that bound the solid on every other horizontal plane,
/// the holes those planes carry, and the walls between. A body with anything else in it is
/// refused rather than interpreted.
fn read_plate(
    body: &Body,
    operation: BooleanOperation,
    tolerance: Tolerance,
) -> Result<PlateLike, KernelError> {
    let unsupported =
        |reason: &'static str| KernelError::unsupported(Capability::Boolean(operation), reason);
    let not_a_plate = || {
        unsupported(
            "the target must be a plate: six planar faces, twelve straight edges and eight \
             corners, or that plate with round features on its horizontal faces",
        )
    };
    if body.shells.len() != 1 {
        return Err(not_a_plate());
    }

    // Horizontal faces: a rectangle at a cap, a circle on any other plane, and the circles each
    // carries as inner loops.
    let mut caps: Vec<(f64, Vec<Point3>)> = Vec::new();
    let mut circles: Vec<ReadCircle> = Vec::new();
    let mut holes: Vec<ReadCircle> = Vec::new();
    let mut walls: Vec<ReadWall> = Vec::new();
    let mut sides = 0usize;
    for face in &body.shells[0].faces {
        let Some(surface) = body.surfaces.get(face.surface.0) else {
            return Err(not_a_plate());
        };
        match surface {
            SurfaceDef::Plane { normal, origin } => {
                let flat = normal
                    .normalized()
                    .is_some_and(|normal| normal.z.abs() >= 1.0 - tolerance.angular);
                if !flat {
                    sides += 1;
                    continue;
                }
                let z = origin.z;
                let Some(outer) = face.loops.first() else {
                    return Err(not_a_plate());
                };
                // The outer loop is the rectangle of a cap or one circle.
                let mut rectangle = true;
                let mut corners = Vec::new();
                let mut outer_circle = None;
                for coedge in &outer.coedges {
                    let Some(edge) = body.edge(coedge.edge) else {
                        return Err(not_a_plate());
                    };
                    match body.curves.get(edge.curve.0) {
                        Some(CurveDef::Line { .. }) => {
                            for vertex in edge.vertices {
                                if let Some(vertex) = body.vertex(vertex) {
                                    corners.push(vertex.point);
                                }
                            }
                        }
                        Some(CurveDef::Circle { centre, radius, .. }) => {
                            if outer.coedges.len() != 1 || outer_circle.is_some() {
                                return Err(not_a_plate());
                            }
                            outer_circle = Some(ReadCircle {
                                centre: (centre.x, centre.y),
                                radius: *radius,
                                z,
                            });
                            rectangle = false;
                        }
                        _ => return Err(not_a_plate()),
                    }
                }
                if rectangle && outer.coedges.len() >= 4 {
                    caps.push((z, corners));
                } else if let Some(circle) = outer_circle {
                    circles.push(circle);
                } else {
                    return Err(not_a_plate());
                }
                // Every further loop is a hole in the plane.
                for loop_ in face.loops.iter().skip(1) {
                    if loop_.coedges.len() != 1 {
                        return Err(not_a_plate());
                    }
                    let Some(edge) = body.edge(loop_.coedges[0].edge) else {
                        return Err(not_a_plate());
                    };
                    match body.curves.get(edge.curve.0) {
                        Some(CurveDef::Circle { centre, radius, .. }) => holes.push(ReadCircle {
                            centre: (centre.x, centre.y),
                            radius: *radius,
                            z,
                        }),
                        _ => return Err(not_a_plate()),
                    }
                }
            }
            SurfaceDef::Cylinder { .. } => {
                let mut rim_circles: Vec<((f64, f64), f64, f64)> = Vec::new();
                for loop_ in &face.loops {
                    for coedge in &loop_.coedges {
                        let Some(edge) = body.edge(coedge.edge) else {
                            return Err(not_a_plate());
                        };
                        if let Some(CurveDef::Circle { centre, radius, .. }) =
                            body.curves.get(edge.curve.0)
                        {
                            let found = ((centre.x, centre.y), *radius, centre.z);
                            if !rim_circles.iter().any(|existing| {
                                same_point(existing.0, found.0, tolerance.linear)
                                    && (existing.1 - found.1).abs() <= tolerance.linear
                                    && (existing.2 - found.2).abs() <= tolerance.linear
                            }) {
                                rim_circles.push(found);
                            }
                        }
                    }
                }
                if rim_circles.len() != 2 {
                    return Err(not_a_plate());
                }
                let (low, high) = if rim_circles[0].2 <= rim_circles[1].2 {
                    (rim_circles[0], rim_circles[1])
                } else {
                    (rim_circles[1], rim_circles[0])
                };
                if !same_point(low.0, high.0, tolerance.linear)
                    || (low.1 - high.1).abs() > tolerance.linear
                {
                    return Err(not_a_plate());
                }
                walls.push(ReadWall {
                    low: low.2,
                    high: high.2,
                    centre: low.0,
                    radius: low.1,
                    outward: face.sense == Sense::Forward,
                });
            }
            _ => return Err(not_a_plate()),
        }
    }
    if caps.len() != 2 || sides != 4 {
        return Err(not_a_plate());
    }
    caps.sort_by(|one, other| one.0.total_cmp(&other.0));
    let (z0, z1) = (caps[0].0, caps[1].0);
    let (mut x0, mut x1) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut y0, mut y1) = (f64::INFINITY, f64::NEG_INFINITY);
    for point in caps.iter().flat_map(|(_, corners)| corners.iter()) {
        x0 = x0.min(point.x);
        x1 = x1.max(point.x);
        y0 = y0.min(point.y);
        y1 = y1.max(point.y);
    }
    if !(x0 < x1 && y0 < y1 && z0 < z1) {
        return Err(not_a_plate());
    }
    for x in [x0, x1] {
        for y in [y0, y1] {
            for z in [z0, z1] {
                let corner = Point3::new(x, y, z);
                if !body
                    .vertices
                    .iter()
                    .any(|vertex| vertex.point.distance(corner) <= tolerance.linear)
                {
                    return Err(not_a_plate());
                }
            }
        }
    }

    // A feature is a run of walls along one axis. A hole that opens on a boss's top and ends in
    // the plate passes the plate's own top face, and that crossing is a level two walls share
    // rather than a face the hole opens on. Walls that share an axis and touch are one run.
    struct Run {
        low: f64,
        high: f64,
        centre: (f64, f64),
        radius: f64,
        outward: bool,
    }
    let mut runs: Vec<Run> = Vec::new();
    for wall in walls {
        let mut merged = None;
        for (index, run) in runs.iter().enumerate() {
            let same_axis = same_point(run.centre, wall.centre, tolerance.linear)
                && (run.radius - wall.radius).abs() <= tolerance.linear
                && run.outward == wall.outward;
            let touches = (wall.low - run.high).abs() <= tolerance.linear
                || (wall.high - run.low).abs() <= tolerance.linear;
            if same_axis && touches {
                merged = Some(index);
                break;
            }
        }
        match merged {
            Some(index) => {
                runs[index].low = runs[index].low.min(wall.low);
                runs[index].high = runs[index].high.max(wall.high);
            }
            None => runs.push(Run {
                low: wall.low,
                high: wall.high,
                centre: wall.centre,
                radius: wall.radius,
                outward: wall.outward,
            }),
        }
    }

    let matches = |circle: &ReadCircle, centre: (f64, f64), radius: f64, z: f64| {
        same_point(circle.centre, centre, tolerance.linear)
            && (circle.radius - radius).abs() <= tolerance.linear
            && (circle.z - z).abs() <= tolerance.linear
    };
    let mut used_end = vec![false; circles.len()];
    let mut used_rim = vec![false; holes.len()];
    let mut features = Vec::new();
    for run in runs {
        let (low, high, centre, radius) = (run.low, run.high, run.centre, run.radius);
        let disc_at = |z: f64| {
            circles
                .iter()
                .position(|circle| matches(circle, centre, radius, z))
        };
        let rim_at_plane = |z: f64| {
            holes
                .iter()
                .position(|hole| matches(hole, centre, radius, z))
        };
        let no_disc = disc_at(low).is_none() && disc_at(high).is_none();
        if !run.outward && no_disc {
            // A run with no disc ends at two holes in faces: a hole through whatever it crosses.
            for z in [low, high] {
                let Some(index) = rim_at_plane(z) else {
                    return Err(not_a_plate());
                };
                if used_rim[index] {
                    return Err(not_a_plate());
                }
                used_rim[index] = true;
            }
            features.push(RoundFeature::Hole {
                centre,
                radius,
                top: high,
                bottom: low,
            });
            continue;
        }
        // One end is the face the run ends at, the other is the rim it opens on: a boss stops at
        // its top and opens where it stands, a pocket stops at its floor and opens above it.
        let (rim_z, end_z) = if run.outward {
            (low, high)
        } else {
            (high, low)
        };
        let Some(end_index) = disc_at(end_z) else {
            return Err(not_a_plate());
        };
        if used_end[end_index] {
            return Err(not_a_plate());
        }
        used_end[end_index] = true;
        let Some(rim_index) = rim_at_plane(rim_z) else {
            return Err(not_a_plate());
        };
        used_rim[rim_index] = true;
        if run.outward {
            features.push(RoundFeature::Boss {
                centre,
                radius,
                rim: rim_z,
                top: end_z,
            });
        } else {
            features.push(RoundFeature::Pocket {
                centre,
                radius,
                rim: rim_z,
                floor: end_z,
            });
        }
    }
    if used_end.iter().any(|used| !used) || used_rim.iter().any(|used| !used) {
        return Err(not_a_plate());
    }
    Ok(PlateLike {
        bounds: (x0, x1, y0, y1, z0, z1),
        features,
    })
}

/// Build a plate with the round features it was read with.
///
/// Every horizontal plane becomes one face: the two caps, and the plane each boss ends at or each
/// pocket ends at. A feature is a run of one or more walls along its axis: a hole that opens on a
/// boss's top and ends in the plate crosses the plate's top face, and that face is a level of the
/// run, with a circle the two walls share and no hole in the face itself.
fn build_plate(
    plate: &PlateLike,
    operation: BooleanOperation,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let (x0, x1, y0, y1, z0, z1) = plate.bounds;
    let mut builder = Builder::new();
    let mut body = Body {
        kind: cadio_model::BodyKind::Solid,
        id: EntityId::new(0),
        // A boolean rebuilds faces and loops rather than sweeping a profile, so it has no
        // sweep to record; that is what makes a fillet refuse it by name.
        sweep: None,
        shells: Vec::new(),
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: Vec::new(),
        curves: Vec::new(),
        tolerance: Tolerance::for_scale(2.0 * ((x1 - x0).max(y1 - y0).max(z1 - z0)).max(1.0)),
    };
    body.id = builder.id();
    let frame = box_frame(&mut builder, &mut body, (x0, x1, y0, y1, z0, z1));
    let up = Vector3::new(0.0, 0.0, 1.0);

    // The heights a circle can sit at: the caps, and every plane a feature ends at.
    let mut heights = vec![z0, z1];
    for feature in &plate.features {
        if let Some(end) = feature.end() {
            heights.push(end);
        }
    }
    heights.sort_by(f64::total_cmp);
    heights.dedup_by(|one, other| (*one - *other).abs() <= 1e-9);

    /// One plane's face: its outline circle (a disc) and the holes that open on it.
    struct Plane {
        z: f64,
        outline: Option<EntityId>,
        holes: Vec<EntityId>,
    }
    let mut planes: Vec<Plane> = vec![
        Plane {
            z: z0,
            outline: None,
            holes: Vec::new(),
        },
        Plane {
            z: z1,
            outline: None,
            holes: Vec::new(),
        },
    ];

    // The walls, each between two levels, and the plane faces they end at.
    struct Wall {
        lower: EntityId,
        upper: EntityId,
        seam: EntityId,
        surface: SurfaceDef,
        outward: bool,
    }
    let mut walls: Vec<Wall> = Vec::new();
    for feature in &plate.features {
        let (low, high) = match *feature {
            RoundFeature::Boss { rim, top, .. } => (rim, top),
            RoundFeature::Pocket { rim, floor, .. } => (floor, rim),
            RoundFeature::Hole { top, bottom, .. } => (bottom, top),
        };
        let (centre, radius) = (feature.centre(), feature.radius());
        let surface = cylinder_surface(centre, z0, radius);
        // One rim, moved: every level of a run is sampled at the same angles, so a wall's two
        // rims pair point for point and the strip between them does not twist.
        let base = rim_at(&surface, low, up, tolerance, operation)?;
        let mut levels: Vec<f64> = vec![low];
        levels.extend(
            heights
                .iter()
                .copied()
                .filter(|height| *height > low + 1e-9 && *height < high - 1e-9),
        );
        levels.push(high);
        let mut circles: Vec<(f64, EntityId, Point3)> = Vec::new();
        for level in &levels {
            let curve = shift_rim(base.clone(), *level);
            let start = curve.point_at(0.0);
            let edge = circle_edge(&mut builder, &mut body, &curve);
            circles.push((*level, edge, start));
        }
        for pair in circles.windows(2) {
            let (lower, upper) = (&pair[0], &pair[1]);
            let seam = line(&mut builder, &mut body, lower.2, upper.2);
            walls.push(Wall {
                lower: lower.1,
                upper: upper.1,
                seam,
                surface: surface.clone(),
                outward: matches!(*feature, RoundFeature::Boss { .. }),
            });
        }
        // The plane a run ends at carries its own circle as an outline: a boss's top, a pocket's
        // floor. The plane a run opens on gets that circle as a hole, and a hole through both
        // caps opens on each of them.
        let openings: Vec<f64> = match *feature {
            RoundFeature::Boss { rim, .. } => vec![rim],
            RoundFeature::Pocket { rim, .. } => vec![rim],
            RoundFeature::Hole { top, bottom, .. } => vec![top, bottom],
        };
        let disc = match *feature {
            RoundFeature::Boss { top, .. } => Some(top),
            RoundFeature::Pocket { floor, .. } => Some(floor),
            RoundFeature::Hole { .. } => None,
        };
        let add_hole = |z: f64, edge: EntityId, planes: &mut Vec<Plane>| match planes
            .iter_mut()
            .find(|plane| (plane.z - z).abs() < 1e-9)
        {
            Some(plane) => plane.holes.push(edge),
            None => planes.push(Plane {
                z,
                outline: None,
                holes: vec![edge],
            }),
        };
        for (level, edge, _) in &circles {
            if let Some(disc) = disc
                && (disc - level).abs() < 1e-9
            {
                match planes
                    .iter_mut()
                    .find(|plane| (plane.z - *level).abs() < 1e-9)
                {
                    Some(plane) => plane.outline = Some(*edge),
                    None => planes.push(Plane {
                        z: *level,
                        outline: Some(*edge),
                        holes: Vec::new(),
                    }),
                }
                continue;
            }
            let opens_here = openings
                .iter()
                .any(|opening| (opening - level).abs() < 1e-9);
            if opens_here {
                add_hole(*level, *edge, &mut planes);
            }
        }
    }

    // The planes, one face each: the caps carry the box's rectangle, every other plane its own
    // circle, and each carries the rims that open on it.
    planes.sort_by(|one, other| one.z.total_cmp(&other.z));
    let mut faces: Vec<Face> = Vec::new();
    for plane in &planes {
        let mut loops: Vec<Vec<(EntityId, Sense)>> = Vec::new();
        match plane.outline {
            Some(outline) => loops.push(vec![(outline, Sense::Forward)]),
            None if (plane.z - z0).abs() < 1e-9 => loops.push(
                frame
                    .bottom
                    .iter()
                    .rev()
                    .map(|id| (*id, Sense::Reversed))
                    .collect(),
            ),
            None => loops.push(frame.top.iter().map(|id| (*id, Sense::Forward)).collect()),
        }
        // A hole runs against the curve on an upward face and with it on the bottom cap, which
        // is the same rule that makes a wall's two circles opposite senses.
        let hole_sense = if (plane.z - z0).abs() < 1e-9 {
            Sense::Forward
        } else {
            Sense::Reversed
        };
        loops.extend(plane.holes.iter().map(|hole| vec![(*hole, hole_sense)]));
        let normal = if (plane.z - z0).abs() < 1e-9 {
            Vector3::new(0.0, 0.0, -1.0)
        } else {
            up
        };
        faces.push(face_with_loops(
            &mut builder,
            &mut body,
            SurfaceDef::plane(Point3::new(0.0, 0.0, plane.z), normal),
            Sense::Forward,
            loops,
        ));
    }

    // A wall's loop runs up one seam, around the upper rim, down the other seam and back along
    // the lower one. Which circle runs with the curve depends on where the material is: a boss's
    // material is inside its wall, so its top runs against the curve and its base with it; a
    // pocket's material is outside, so the two swap. A level inside a run is then one wall's
    // upper circle and the next wall's lower one, and the two senses meet there.
    for wall in &walls {
        let (lower, upper) = if wall.outward {
            (Sense::Forward, Sense::Reversed)
        } else {
            (Sense::Reversed, Sense::Forward)
        };
        faces.push(face_with_loops(
            &mut builder,
            &mut body,
            wall.surface.clone(),
            if wall.outward {
                Sense::Forward
            } else {
                Sense::Reversed
            },
            vec![vec![
                (wall.seam, Sense::Forward),
                (wall.upper, upper),
                (wall.seam, Sense::Reversed),
                (wall.lower, lower),
            ]],
        ));
    }
    faces.extend(box_sides(&mut builder, &mut body, &frame));
    body.shells.push(Shell { faces });
    crate::pcurve::fill_pcurves(&mut body);
    Ok(body)
}

/// An edge on a rim, with the vertex its own parametrisation starts at.
fn circle_edge(builder: &mut Builder, body: &mut Body, curve: &CurveDef) -> EntityId {
    let start = vertex(builder, body, curve.point_at(0.0));
    rim_curve(builder, body, curve, start)
}

/// The same rim at another height along its own axis: every level of a run is the rim moved, so
/// the walls above and below it are sampled at the same points.
fn shift_rim(rim: CurveDef, z: f64) -> CurveDef {
    match rim {
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => CurveDef::Circle {
            centre: Point3::new(centre.x, centre.y, z),
            normal,
            radius,
            start,
            span,
        },
        other => other,
    }
}

/// Every rim has to fit inside the face it opens on, and two rims on one plane must stand apart.
///
/// This is what a pocket in the top of a boss needs: its rim is a hole in the boss's own face, so
/// the circle has to be inside that face rather than merely inside the plate.
fn check_planes(
    plate: &PlateLike,
    operation: BooleanOperation,
    tolerance: Tolerance,
) -> Result<(), KernelError> {
    let (x0, x1, y0, y1, z0, z1) = plate.bounds;
    let at_cap = |height: f64| (height - z0).abs() <= 1e-9 || (height - z1).abs() <= 1e-9;
    let mut rims: Vec<(f64, (f64, f64), f64)> = Vec::new();
    for feature in &plate.features {
        for opening in feature.openings() {
            rims.push((opening, feature.centre(), feature.radius()));
        }
    }
    for (height, centre, radius) in &rims {
        if at_cap(*height) {
            let inside = centre.0 - radius > x0 + tolerance.linear
                && centre.0 + radius < x1 - tolerance.linear
                && centre.1 - radius > y0 + tolerance.linear
                && centre.1 + radius < y1 - tolerance.linear;
            if !inside {
                return Err(KernelError::unsupported(
                    Capability::Boolean(operation),
                    "a round feature does not fit inside the cap it opens on: this closure needs \
                     its rim strictly inside the face, away from the outline",
                ));
            }
        } else {
            let outline = plate
                .features
                .iter()
                .find(|feature| feature.end().is_some_and(|end| (end - height).abs() < 1e-9));
            let Some(outline) = outline else {
                return Err(KernelError::unsupported(
                    Capability::Boolean(operation),
                    "a round feature opens on a plane that is not a face of the body: a boss's \
                     top or a pocket's floor is the face it can open on",
                ));
            };
            let (outline_centre, outline_radius) = (outline.centre(), outline.radius());
            let apart = ((centre.0 - outline_centre.0).powi(2)
                + (centre.1 - outline_centre.1).powi(2))
            .sqrt();
            if apart + radius >= outline_radius - tolerance.linear {
                return Err(KernelError::unsupported(
                    Capability::Boolean(operation),
                    "a round feature opens on a face no bigger than itself: this closure needs \
                     its rim inside the face it opens on",
                ));
            }
        }
    }
    for (index, (height, centre, radius)) in rims.iter().enumerate() {
        for (other_height, other_centre, other_radius) in rims.iter().skip(index + 1) {
            if (height - other_height).abs() > 1e-9 {
                continue;
            }
            let apart =
                ((centre.0 - other_centre.0).powi(2) + (centre.1 - other_centre.1).powi(2)).sqrt();
            if apart <= radius + other_radius + tolerance.linear {
                return Err(KernelError::unsupported(
                    Capability::Boolean(operation),
                    "two round features overlap on one face: this closure builds them there only \
                     where their circles stand apart",
                ));
            }
        }
    }
    Ok(())
}

/// The rim where a horizontal plane meets a cylinder's wall, read from the kernel's own section.
fn rim_at(
    surface: &SurfaceDef,
    z: f64,
    axis: Vector3,
    tolerance: Tolerance,
    operation: BooleanOperation,
) -> Result<CurveDef, KernelError> {
    let plane = SurfaceDef::plane(Point3::new(0.0, 0.0, z), axis);
    let curves = surface_intersection(&plane, surface, tolerance.linear)
        .map_err(|error| refused(error, operation))?;
    Ok(cap_section(&curves, axis, tolerance.linear, operation)?.rim)
}

/// Union or pocket between a plate and a cylinder standing on one of its caps.
///
/// The boundary this builds is the plate with a circular hole in its top cap for each round
/// feature, the cylinder's wall from that rim to a disc, and the disc itself. Which tool end the
/// disc is depends on the operation: a union raises the boss to the end that stands outside the
/// plate, and a removal cuts the pocket down to the end that lies inside it. The other end is
/// absorbed by the plate, which is why the volume is `plate ± π r² d` with `d` the distance from
/// the top face to the disc, rather than a sum of two whole bodies.
///
/// A plate that already has features is read back and rebuilt with one more: the pieces the
/// closure wrote are the pieces it can name, so a boss and then a pocket on one plate is a
/// sequence rather than a second closure. Features must stand apart — two circles that overlap
/// share a rim and are refused by name.
///
/// The closure is stated where it is checked: the target is a plate (with or without round
/// features), the tool is one cylinder with two planar ends, its axis is perpendicular to the
/// plate's caps, and the circle it sweeps is strictly inside the plate's outline. A tool that
/// passes through both caps is a hole through both faces; otherwise one end lies strictly inside
/// the plate and the other strictly outside it past the top cap. An oblique axis, an end in a
/// cap plane, a tool that leaves the outline or touches a side wall, a conical tool, a feature on
/// the bottom face, two features that overlap, and any operation other than union or removal are
/// each refused by name.
/// Combine `target` and `tool` under `operation`: uses the exact planar-plate cylinder
/// fast-path when applicable, and routes out-of-shortcut solid operands through
/// [`crate::fuse::general_fuse`].
pub fn combine_cylinder(
    target: &Body,
    tool: &Body,
    operation: BooleanOperation,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let single_shell = target.shells.len() == 1;
    let is_planar_plate = read_plate(target, operation, tolerance).is_ok();
    let is_general_curved_tool = tool.surfaces.iter().any(|surface| {
        !matches!(
            surface,
            SurfaceDef::Plane { .. } | SurfaceDef::Cylinder { .. } | SurfaceDef::Cone { .. }
        )
    }) && crate::solid_boolean::is_closed_manifold(tool);
    if single_shell && (!is_planar_plate || is_general_curved_tool) {
        return crate::fuse::general_fuse(target, tool, operation, tolerance).map(|res| res.body);
    }
    combine_cylinder_on_plate(target, tool, operation, tolerance)
}

/// Analytic cylinder-on-plate closure only (without falling back to `general_fuse`).
pub(crate) fn combine_cylinder_closure(
    target: &Body,
    tool: &Body,
    operation: BooleanOperation,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let is_general_curved_tool = tool.surfaces.iter().any(|surface| {
        !matches!(
            surface,
            SurfaceDef::Plane { .. } | SurfaceDef::Cylinder { .. } | SurfaceDef::Cone { .. }
        )
    });
    if is_general_curved_tool {
        return Err(KernelError::unsupported(
            Capability::Boolean(operation),
            "general curved tools route through general_fuse",
        ));
    }
    combine_cylinder_on_plate(target, tool, operation, tolerance)
}

fn combine_cylinder_on_plate(
    target: &Body,
    tool: &Body,
    operation: BooleanOperation,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let unsupported =
        |reason: &'static str| KernelError::unsupported(Capability::Boolean(operation), reason);
    if !matches!(
        operation,
        BooleanOperation::Union | BooleanOperation::Removal
    ) {
        return Err(unsupported(
            "a cylinder standing on a plate combines by union or removal; an intersection is \
             outside this closure",
        ));
    }
    let plate = read_plate(target, operation, tolerance)?;
    let (x0, x1, y0, y1, z0, z1) = plate.bounds;

    // A cone's radius changes along its axis, so the disc the operation would end at could not
    // meet its wall: the rim this closure builds is a circle and the wall has to be a cylinder.
    if tool
        .surfaces
        .iter()
        .any(|surface| matches!(surface, SurfaceDef::Cone { .. }))
    {
        return Err(unsupported(
            "the tool's wall is conical: this closure builds a prism with a circular rim, so \
             the tool is a cylinder",
        ));
    }
    let cylinder = cylinder_tool(tool, operation, tolerance)?;

    // The axis has to be the plate's own normal, which is what makes every rim a circle.
    let up = Vector3::new(0.0, 0.0, 1.0);
    if cylinder.axis.dot(up).abs() < 1.0 - tolerance.angular {
        return Err(unsupported(
            "the tool's axis is not perpendicular to the plate's caps: this closure builds a \
             cylinder standing on a face",
        ));
    }
    let end = |distance: f64| cylinder.origin.z + cylinder.axis.z * distance;
    let (one, other) = (end(cylinder.from), end(cylinder.to));
    let (near, far) = (one.min(other), one.max(other));

    // The circle the tool sweeps, from the tool itself: the axis is the plate's normal, so the
    // circle is its origin's x and y with its radius.
    let (centre, radius) = match &cylinder.lateral {
        SurfaceDef::Cylinder { origin, radius, .. } => ((origin.x, origin.y), *radius),
        other => {
            return Err(unsupported(match *other {
                SurfaceDef::Cone { .. } => {
                    "the tool's wall is conical: this closure builds a prism with a circular rim, \
                     so the tool is a cylinder"
                }
                _ => "the tool must be a cylinder: one cylindrical wall and two planar ends",
            }));
        }
    };

    // The circle has to stay strictly inside the plate's outline, and it may not touch it.
    let left = centre.0 - radius;
    let right = centre.0 + radius;
    let bottom = centre.1 - radius;
    let top = centre.1 + radius;
    let touches = (left - x0).abs() <= tolerance.linear
        || (right - x1).abs() <= tolerance.linear
        || (bottom - y0).abs() <= tolerance.linear
        || (top - y1).abs() <= tolerance.linear;
    if touches {
        return Err(unsupported(
            "the cylinder is tangent to a side wall of the plate",
        ));
    }
    if left <= x0 || right >= x1 || bottom <= y0 || top >= y1 {
        return Err(unsupported(
            "the cylinder would exit through a side wall of the plate",
        ));
    }

    // The planes of this body that the circle stands on: the two caps, and every face a feature
    // ends at that the circle fits inside. A tool ends inside one slab and opens on the plane
    // above it, so the slab decides whether this is a boss, a pocket, or a hole.
    let mut stack: Vec<f64> = vec![z0, z1];
    for feature in &plate.features {
        let Some(end) = feature.end() else {
            continue;
        };
        let apart = ((centre.0 - feature.centre().0).powi(2)
            + (centre.1 - feature.centre().1).powi(2))
        .sqrt();
        if apart + radius < feature.radius() - tolerance.linear {
            stack.push(end);
        }
    }
    stack.sort_by(f64::total_cmp);
    stack.dedup_by(|one, other| (*one - *other).abs() <= tolerance.linear);

    // A tool end in a face's plane is a coincident face, whichever face it is.
    for plane in &stack {
        if (near - plane).abs() <= tolerance.linear || (far - plane).abs() <= tolerance.linear {
            return Err(unsupported(
                "a tool end lies in the plane of a face: coincident faces are outside this \
                 closure",
            ));
        }
    }
    // The faces the tool crosses, low to high. They are the levels of the run: a hole that opens
    // on a boss's top and ends in the plate crosses the plate's own top face, and each level is a
    // circle two walls share rather than a face the feature opens on.
    let crossed: Vec<f64> = stack
        .iter()
        .copied()
        .filter(|z| *z > near && *z < far)
        .collect();
    let below: Vec<f64> = stack.iter().copied().filter(|z| *z < near).collect();
    // A face above the tool's end that the circle does not fit inside is the face it would open
    // on, and a feature that is wider than its own face is refused in those words rather than
    // reported as opening on nothing.
    let mut too_wide = false;
    for feature in &plate.features {
        let Some(end) = feature.end() else {
            continue;
        };
        if !(end > near && end < far) {
            continue;
        }
        let apart = ((centre.0 - feature.centre().0).powi(2)
            + (centre.1 - feature.centre().1).powi(2))
        .sqrt();
        if apart + radius >= feature.radius() - tolerance.linear {
            too_wide = true;
        }
    }
    if too_wide {
        return Err(unsupported(
            "a round feature opens on a face no bigger than itself: this closure needs its rim \
             inside the face it opens on",
        ));
    }
    // A crossed level that is a pocket's floor has void above it, so the run would pass through
    // air: a feature is material the whole way from where it opens to where it ends.
    for level in &crossed {
        for feature in &plate.features {
            if let RoundFeature::Pocket {
                centre: pocket_centre,
                radius: pocket_radius,
                floor,
                ..
            } = *feature
                && (floor - level).abs() <= tolerance.linear
            {
                let apart = ((centre.0 - pocket_centre.0).powi(2)
                    + (centre.1 - pocket_centre.1).powi(2))
                .sqrt();
                if apart + radius < pocket_radius - tolerance.linear {
                    return Err(unsupported(
                        "the feature would cross a pocket's floor, where there is no material: a \
                         feature is material from the face it opens on to the face it ends at",
                    ));
                }
            }
        }
    }
    let opens_on_nothing = || {
        unsupported(
            "the tool crosses no face of the body, so it opens on nothing: a feature has to \
             reach a face the material ends at",
        )
    };

    let feature = match operation {
        // A boss stands on the highest face it crosses and reaches to the tool's far end: below
        // that face the tool's material is inside the body, where a union changes nothing.
        BooleanOperation::Union => {
            let Some(rim) = crossed.last().copied() else {
                return Err(opens_on_nothing());
            };
            RoundFeature::Boss {
                centre,
                radius,
                rim,
                top: far,
            }
        }
        _ => {
            if below.is_empty() {
                // The tool runs below the body's bottom face: a hole through whatever it crosses,
                // out of the bottom.
                let Some(top) = crossed.last().copied() else {
                    return Err(opens_on_nothing());
                };
                if plate.features.is_empty() {
                    // The through-hole closure builds the same hole at any angle, so a plate is
                    // left to it rather than rebuilt here.
                    return cut(target, tool);
                }
                RoundFeature::Hole {
                    centre,
                    radius,
                    top,
                    bottom: z0,
                }
            } else {
                // A pocket opens on the highest face the tool crosses and ends at the tool's own
                // near end, which lies inside the material below that face.
                let Some(rim) = crossed.last().copied() else {
                    return Err(opens_on_nothing());
                };
                RoundFeature::Pocket {
                    centre,
                    radius,
                    rim,
                    floor: near,
                }
            }
        }
    };

    let mut grown = plate;
    grown.features.push(feature);
    check_planes(&grown, operation, tolerance)?;
    let mut body = build_plate(&grown, operation, tolerance)?;
    crate::pcurve::fill_pcurves(&mut body);
    // A result of two separate solids would be a body this closure does not return; the only
    // way to ask for one is a feature that reaches the outline, which is refused above as
    // tangent or as leaving it, so this names the outcome rather than expecting it.
    crate::validate::validate(&body).map_err(|error| match error.check() {
        "Euler characteristic" => unsupported(
            "the result is more than one separate solid, which this closure does not return",
        ),
        other => KernelError::InvalidTopology { check: other },
    })?;
    crate::pcurve::fill_pcurves(&mut body);
    Ok(body)
}

/// Whether two surfaces are one wall: the same radius about the same line.
fn same_wall(one: &SurfaceDef, other: &SurfaceDef, tolerance: Tolerance) -> bool {
    match (one, other) {
        (
            SurfaceDef::Cylinder {
                origin: one_origin,
                axis: one_axis,
                radius: one_radius,
            },
            SurfaceDef::Cylinder {
                origin: other_origin,
                axis: other_axis,
                radius: other_radius,
            },
        ) => {
            if (one_radius - other_radius).abs() > tolerance.linear {
                return false;
            }
            let (Some(one_axis), Some(other_axis)) =
                (one_axis.normalized(), other_axis.normalized())
            else {
                return false;
            };
            if one_axis.dot(other_axis).abs() < 1.0 - tolerance.angular {
                return false;
            }
            let apart = *other_origin - *one_origin;
            let along = one_axis * apart.dot(one_axis);
            let across = apart - along;
            across.dot(across).sqrt() <= tolerance.linear
        }
        (SurfaceDef::Cone { .. }, SurfaceDef::Cone { .. }) => one == other,
        _ => false,
    }
}

/// The plate's extents, or a refusal naming what the target is.
///
/// A plate is checked by its structure: six axis-aligned planes at these bounds, twelve
/// straight edges and the eight corners between them. Rebuilding it from the extents is
/// only honest if it *is* that box, so a body that differs is refused rather than
/// replaced by a box it is not.
fn plate_of(
    target: &Body,
    operation: BooleanOperation,
    tolerance: f64,
) -> Result<(f64, f64, f64, f64, f64, f64), KernelError> {
    let unsupported =
        |reason: &'static str| KernelError::unsupported(Capability::Boolean(operation), reason);
    let must_be_a_plate = || {
        unsupported(
            "the target must be a plate: six planar faces, twelve straight edges and eight \
             corners",
        )
    };
    if target.shells.len() != 1
        || target.face_count() != 6
        || target.edges.len() != 12
        || target.vertices.len() != 8
    {
        return Err(must_be_a_plate());
    }
    if target
        .surfaces
        .iter()
        .any(|surface| !matches!(surface, SurfaceDef::Plane { .. }))
        || target
            .curves
            .iter()
            .any(|curve| !matches!(curve, CurveDef::Line { .. }))
    {
        return Err(must_be_a_plate());
    }
    let mut bounds = (
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
    );
    for vertex in &target.vertices {
        let point = vertex.point;
        bounds.0 = bounds.0.min(point.x);
        bounds.1 = bounds.1.max(point.x);
        bounds.2 = bounds.2.min(point.y);
        bounds.3 = bounds.3.max(point.y);
        bounds.4 = bounds.4.min(point.z);
        bounds.5 = bounds.5.max(point.z);
    }
    for x in [bounds.0, bounds.1] {
        for y in [bounds.2, bounds.3] {
            for z in [bounds.4, bounds.5] {
                let corner = Point3::new(x, y, z);
                if !target
                    .vertices
                    .iter()
                    .any(|vertex| vertex.point.distance(corner) <= tolerance)
                {
                    return Err(must_be_a_plate());
                }
            }
        }
    }
    let sides = [
        (0usize, -1.0, bounds.0),
        (0, 1.0, bounds.1),
        (1, -1.0, bounds.2),
        (1, 1.0, bounds.3),
        (2, -1.0, bounds.4),
        (2, 1.0, bounds.5),
    ];
    let mut matched = [false; 6];
    for surface in &target.surfaces {
        let SurfaceDef::Plane { origin, normal } = *surface else {
            return Err(must_be_a_plate());
        };
        let Some(normal) = normal.normalized() else {
            return Err(KernelError::Degenerate {
                what: "a plane needs a non-zero normal",
            });
        };
        let found = sides.iter().position(|(axis, sign, offset)| {
            let (component, value, others) = match axis {
                0 => (normal.x, origin.x, (normal.y.abs(), normal.z.abs())),
                1 => (normal.y, origin.y, (normal.x.abs(), normal.z.abs())),
                _ => (normal.z, origin.z, (normal.x.abs(), normal.y.abs())),
            };
            (component - sign).abs() <= 1e-9
                && others.0 <= 1e-9
                && others.1 <= 1e-9
                && (value - offset).abs() <= tolerance
        });
        match found {
            Some(index) if !matched[index] => matched[index] = true,
            _ => return Err(must_be_a_plate()),
        }
    }
    Ok(bounds)
}

/// A cylindrical tool and its two ends, read from the body rather than guessed.
struct CylinderTool {
    /// The tool's one non-planar surface. A cone is kept as a cone so that the
    /// intersection module refuses it in its own words instead of this function
    /// pretending it is a cylinder.
    lateral: SurfaceDef,
    /// A point on the tool's axis.
    origin: Point3,
    axis: Vector3,
    /// The two planar ends, as distances along the axis.
    from: f64,
    to: f64,
}

fn cylinder_tool(
    tool: &Body,
    operation: BooleanOperation,
    tolerance: Tolerance,
) -> Result<CylinderTool, KernelError> {
    let unsupported =
        |reason: &'static str| KernelError::unsupported(Capability::Boolean(operation), reason);
    let must_be_a_cylinder =
        || unsupported("the tool must be a cylinder: one cylindrical wall and two planar ends");
    // The wall may be several faces on one surface: a circle drawn as two half arcs sweeps into
    // two lateral faces, and they are one cylinder. What the closure needs is the surface, not
    // the face count, so faces that disagree about the wall are what is refused.
    if tool.shells.len() != 1 {
        return Err(must_be_a_cylinder());
    }
    let mut ends: Vec<(Point3, Vector3)> = Vec::with_capacity(2);
    let mut lateral: Option<SurfaceDef> = None;
    for surface in &tool.surfaces {
        match surface {
            SurfaceDef::Plane { origin, normal } => ends.push((*origin, *normal)),
            SurfaceDef::Extrusion { .. } => return Err(must_be_a_cylinder()),
            SurfaceDef::Cylinder { .. } | SurfaceDef::Cone { .. } => match &lateral {
                Some(existing) if !same_wall(existing, surface, tolerance) => {
                    return Err(must_be_a_cylinder());
                }
                Some(_) => {}
                None => lateral = Some(surface.clone()),
            },
            // A free-form tool is outside this closure: `cut` states a cylinder.
            SurfaceDef::Nurbs(_) => return Err(must_be_a_cylinder()),
            // A sphere is the patch a rounded corner is; nothing constructs one as a tool yet,
            // and `cut` states a cylinder. A torus and a surface of revolution are cell-decomposition
            // surfaces this closure does not walk either.
            SurfaceDef::Sphere { .. }
            | SurfaceDef::Torus { .. }
            | SurfaceDef::Revolution { .. }
            | SurfaceDef::Offset { .. } => return Err(must_be_a_cylinder()),
        }
    }
    let (Some(lateral), 2) = (lateral, ends.len()) else {
        return Err(must_be_a_cylinder());
    };
    let (axis_origin, axis) = match lateral {
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            if !(radius.is_finite() && radius > 0.0) {
                return Err(KernelError::Degenerate {
                    what: "a cylinder needs a positive radius",
                });
            }
            (origin, axis)
        }
        SurfaceDef::Cone { apex, axis, .. } => (apex, axis),
        _ => return Err(must_be_a_cylinder()),
    };
    let axis = axis.normalized().ok_or(KernelError::Degenerate {
        what: "the tool's axis is zero",
    })?;
    let mut distances = Vec::with_capacity(2);
    for (origin, normal) in ends {
        let Some(normal) = normal.normalized() else {
            return Err(KernelError::Degenerate {
                what: "a plane needs a non-zero normal",
            });
        };
        if normal.dot(axis).abs() < 1.0 - tolerance.angular {
            return Err(unsupported(
                "the tool's ends must be planes across its axis",
            ));
        }
        distances.push((origin - axis_origin).dot(axis));
    }
    let (from, to) = (
        distances[0].min(distances[1]),
        distances[0].max(distances[1]),
    );
    if to - from <= tolerance.linear {
        return Err(KernelError::Degenerate {
            what: "the tool has no length along its axis",
        });
    }
    Ok(CylinderTool {
        lateral,
        origin: axis_origin,
        axis,
        from,
        to,
    })
}

/// One circular rim where a cap plane meets the tool's wall, reconstructed from the
/// module's exact samples: opposite samples straddle the centre, and every other sample
/// has to lie on the same circle in the same plane or the section is not one.
struct CapSection {
    centre: Point3,
    /// Where the rim's own parametrisation starts. The seam meets it there.
    start: Point3,
    /// The rim itself: a circle when the axis is perpendicular to the cap, an ellipse when it
    /// is not. One field, so the body builder has one path.
    rim: CurveDef,
}

fn cap_section(
    curves: &[IntersectionCurve],
    axis: Vector3,
    tolerance: f64,
    operation: BooleanOperation,
) -> Result<CapSection, KernelError> {
    let perpendicular = || {
        KernelError::unsupported(
            Capability::Boolean(operation),
            "the cap section is not a circle, so the tool's axis does not pass \
             perpendicularly through both caps",
        )
    };
    let mut closed = curves.iter().filter(|curve| curve.closed);
    let (Some(curve), None) = (closed.next(), closed.next()) else {
        return Err(perpendicular());
    };
    let count = curve.points.len();
    if count < 4 || !count.is_multiple_of(2) {
        return Err(perpendicular());
    }
    let first = curve.points[0];
    let opposite = curve.points[count / 2];
    let centre = first.midpoint(opposite);
    let radius = first.distance(opposite) * 0.5;
    if !(radius.is_finite() && radius > 0.0) {
        return Err(perpendicular());
    }
    if curve.points.iter().any(|point| {
        (point.distance(centre) - radius).abs() > tolerance
            || (*point - centre).dot(axis).abs() > tolerance
    }) {
        return Err(perpendicular());
    }
    let (across, _) = CurveDef::basis(axis);
    Ok(CapSection {
        centre,
        start: centre + across * radius,
        rim: CurveDef::circle(centre, axis, radius),
    })
}

/// Turn an intersection refusal into the kernel's own, quoting the module's words. A
/// pair outside the closure is named by the module, never worked around here.
fn refused(error: IntersectError, operation: BooleanOperation) -> KernelError {
    match error {
        IntersectError::Degenerate(what) => KernelError::Degenerate { what },
        other => KernelError::unsupported(Capability::Boolean(operation), other.words()),
    }
}

/// The plate with a through hole whose rims and seam were read from the tool's surface:
/// four walls, two punctured caps and the tool's own wall.
/// The rim where a cap plane meets the tool's wall obliquely: an ellipse whose major axis runs
/// along the projection of the tool's axis into the cap.
fn oblique_section(
    plane_origin: Point3,
    plane_normal: Vector3,
    axis_origin: Point3,
    axis: Vector3,
    radius: f64,
    tolerance: f64,
    operation: BooleanOperation,
) -> Result<CapSection, KernelError> {
    let unsupported =
        |reason: &'static str| KernelError::unsupported(Capability::Boolean(operation), reason);
    let normal = plane_normal
        .normalized()
        .ok_or_else(|| unsupported("the cap has no normal"))?;
    let along = normal.dot(axis);
    if along.abs() <= tolerance {
        return Err(unsupported(
            "a cap plane parallel to the tool's axis meets its wall in lines, not a rim",
        ));
    }
    let distance = normal.dot(plane_origin - axis_origin) / along;
    let centre = axis_origin + axis * distance;
    let in_plane = axis - normal * along;
    let sine = in_plane.length();
    if sine <= tolerance {
        return Err(unsupported(
            "the tool's axis is perpendicular to the cap, which is the other construction",
        ));
    }
    // A plane meeting a cylinder at angle φ makes an ellipse of semi-axes r and r/sin φ, the
    // longer one along the axis's projection into the plane.
    let x_axis = in_plane * (1.0 / sine);
    let major = radius / sine;
    let rim = CurveDef::ellipse(centre, normal, x_axis, major, radius);
    Ok(CapSection {
        centre,
        start: rim.point_at(0.0),
        rim,
    })
}

/// The points a rim is sampled at, for the outline check.
fn rim_points(rim: &CurveDef) -> Vec<Point3> {
    (0..64)
        .map(|step| rim.point_at(step as f64 / 64.0))
        .collect()
}

fn build_through(
    (x0, x1, y0, y1, z0, z1): (f64, f64, f64, f64, f64, f64),
    bottom: &CapSection,
    top: &CapSection,
    _axis: Vector3,
    wall: SurfaceDef,
) -> Body {
    let mut builder = Builder::new();
    let mut body = Body {
        kind: cadio_model::BodyKind::Solid,
        id: EntityId::new(0),
        // A boolean rebuilds faces and loops rather than sweeping a profile, so it has no
        // sweep to record; that is what makes a fillet refuse it by name.
        sweep: None,
        shells: Vec::new(),
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: Vec::new(),
        curves: Vec::new(),
        tolerance: Tolerance::for_scale(2.0 * ((x1 - x0).max(y1 - y0).max(z1 - z0)).max(1.0)),
    };
    body.id = builder.id();
    let frame = box_frame(&mut builder, &mut body, (x0, x1, y0, y1, z0, z1));

    let v_bottom = vertex(&mut builder, &mut body, bottom.start);
    let v_top = vertex(&mut builder, &mut body, top.start);
    let circle_bottom = rim_curve(&mut builder, &mut body, &bottom.rim, v_bottom);
    let circle_top = rim_curve(&mut builder, &mut body, &top.rim, v_top);
    let seam = line(&mut builder, &mut body, bottom.start, top.start);

    let bottom_face = face_with_loops(
        &mut builder,
        &mut body,
        SurfaceDef::plane(Point3::new(0.0, 0.0, z0), Vector3::new(0.0, 0.0, -1.0)),
        Sense::Forward,
        vec![
            frame
                .bottom
                .iter()
                .rev()
                .map(|id| (*id, Sense::Reversed))
                .collect(),
            vec![(circle_bottom, Sense::Forward)],
        ],
    );
    let top_face = face_with_loops(
        &mut builder,
        &mut body,
        SurfaceDef::plane(Point3::new(0.0, 0.0, z1), Vector3::new(0.0, 0.0, 1.0)),
        Sense::Forward,
        vec![
            frame.top.iter().map(|id| (*id, Sense::Forward)).collect(),
            vec![(circle_top, Sense::Reversed)],
        ],
    );
    let wall = face_with_loops(
        &mut builder,
        &mut body,
        wall,
        // The material is outside the hole, so the wall's outward normal points at the
        // axis: the face runs against the surface.
        Sense::Reversed,
        vec![vec![
            (seam, Sense::Forward),
            (circle_top, Sense::Forward),
            (seam, Sense::Reversed),
            (circle_bottom, Sense::Reversed),
        ]],
    );

    let mut faces = vec![bottom_face, top_face, wall];
    faces.extend(box_sides(&mut builder, &mut body, &frame));
    body.shells.push(Shell { faces });
    body
}

/// The box's extents, or a refusal naming what the target is.
///
/// The closure is checked by structure, not by trust: six planar faces, twelve
/// line edges and eight vertices is a box, and anything else is reported.
fn bounds_of(
    target: &Body,
    operation: BooleanOperation,
) -> Result<(f64, f64, f64, f64, f64, f64), KernelError> {
    let unsupported =
        |reason: &'static str| KernelError::unsupported(Capability::Boolean(operation), reason);
    if target.shells.len() != 1 || target.face_count() != 6 || target.vertices.len() != 8 {
        return Err(unsupported("the target must be a box"));
    }
    if target
        .surfaces
        .iter()
        .any(|surface| !matches!(surface, SurfaceDef::Plane { .. }))
    {
        return Err(unsupported("the target must be bounded by planes"));
    }
    if target
        .curves
        .iter()
        .any(|curve| !matches!(curve, CurveDef::Line { .. }))
    {
        return Err(unsupported("the target's edges must be straight"));
    }
    let mut bounds = (
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
    );
    for vertex in &target.vertices {
        let point = vertex.point;
        bounds.0 = bounds.0.min(point.x);
        bounds.1 = bounds.1.max(point.x);
        bounds.2 = bounds.2.min(point.y);
        bounds.3 = bounds.3.max(point.y);
        bounds.4 = bounds.4.min(point.z);
        bounds.5 = bounds.5.max(point.z);
    }
    Ok(bounds)
}

/// The box's own edges, shared by both operations: twelve lines joining eight
/// vertices, and the four corner columns each side wall is built from.
struct BoxFrame {
    corners_bottom: [Point3; 4],
    bottom: Vec<EntityId>,
    top: Vec<EntityId>,
    sides: Vec<EntityId>,
}

fn box_frame(
    builder: &mut Builder,
    body: &mut Body,
    (x0, x1, y0, y1, z0, z1): (f64, f64, f64, f64, f64, f64),
) -> BoxFrame {
    let corners_bottom = [
        Point3::new(x0, y0, z0),
        Point3::new(x1, y0, z0),
        Point3::new(x1, y1, z0),
        Point3::new(x0, y1, z0),
    ];
    let corners_top = |index: usize| {
        let corner = corners_bottom[index];
        Point3::new(corner.x, corner.y, z1)
    };
    let mut bottom = Vec::new();
    let mut top = Vec::new();
    let mut sides = Vec::new();
    for index in 0..4 {
        let next = (index + 1) % 4;
        bottom.push(line(
            builder,
            body,
            corners_bottom[index],
            corners_bottom[next],
        ));
        top.push(line(builder, body, corners_top(index), corners_top(next)));
        sides.push(line(
            builder,
            body,
            corners_bottom[index],
            corners_top(index),
        ));
    }
    BoxFrame {
        corners_bottom,
        bottom,
        top,
        sides,
    }
}

/// The four side walls of a box, bounded by its bottom and top edges.
fn box_sides(builder: &mut Builder, body: &mut Body, frame: &BoxFrame) -> Vec<Face> {
    let normals = [
        Vector3::new(0.0, -1.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
        Vector3::new(-1.0, 0.0, 0.0),
    ];
    let mut walls = Vec::new();
    for (index, normal) in normals.iter().enumerate() {
        let next = (index + 1) % 4;
        walls.push(face_with_loops(
            builder,
            body,
            SurfaceDef::plane(frame.corners_bottom[index], *normal),
            Sense::Forward,
            vec![vec![
                (frame.bottom[index], Sense::Forward),
                (frame.sides[next], Sense::Forward),
                (frame.top[index], Sense::Reversed),
                (frame.sides[index], Sense::Reversed),
            ]],
        ));
    }
    walls
}

/// The box with a through hole: four walls, two caps each with an inner loop, and
/// the hole's own wall.
fn build((x0, x1, y0, y1, z0, z1): (f64, f64, f64, f64, f64, f64), hole: Hole) -> Body {
    let mut builder = Builder::new();
    let mut body = Body {
        kind: cadio_model::BodyKind::Solid,
        id: EntityId::new(0),
        // A boolean rebuilds faces and loops rather than sweeping a profile, so it has no
        // sweep to record; that is what makes a fillet refuse it by name.
        sweep: None,
        shells: Vec::new(),
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: Vec::new(),
        curves: Vec::new(),
        tolerance: Tolerance::for_scale(2.0 * ((x1 - x0).max(y1 - y0).max(z1 - z0)).max(1.0)),
    };
    body.id = builder.id();
    let frame = box_frame(&mut builder, &mut body, (x0, x1, y0, y1, z0, z1));

    // The hole's seam gives each circle a vertex, and gives the wall a boundary.
    let seam_bottom = Point3::new(hole.centre_x + hole.radius, hole.centre_y, z0);
    let seam_top = Point3::new(hole.centre_x + hole.radius, hole.centre_y, z1);
    let v_bottom = vertex(&mut builder, &mut body, seam_bottom);
    let v_top = vertex(&mut builder, &mut body, seam_top);
    let circle_bottom = circle(
        &mut builder,
        &mut body,
        Point3::new(hole.centre_x, hole.centre_y, z0),
        Vector3::new(0.0, 0.0, -1.0),
        hole.radius,
        v_bottom,
    );
    let circle_top = circle(
        &mut builder,
        &mut body,
        Point3::new(hole.centre_x, hole.centre_y, z1),
        Vector3::new(0.0, 0.0, 1.0),
        hole.radius,
        v_top,
    );
    let seam = line(&mut builder, &mut body, seam_bottom, seam_top);

    // Bottom cap: outer rectangle reversed, inner circle the other way.
    let bottom_face = face_with_loops(
        &mut builder,
        &mut body,
        SurfaceDef::plane(Point3::new(0.0, 0.0, z0), Vector3::new(0.0, 0.0, -1.0)),
        Sense::Forward,
        vec![
            frame
                .bottom
                .iter()
                .rev()
                .map(|id| (*id, Sense::Reversed))
                .collect(),
            vec![(circle_bottom, Sense::Forward)],
        ],
    );
    let top_face = face_with_loops(
        &mut builder,
        &mut body,
        SurfaceDef::plane(Point3::new(0.0, 0.0, z1), Vector3::new(0.0, 0.0, 1.0)),
        Sense::Forward,
        vec![
            frame.top.iter().map(|id| (*id, Sense::Forward)).collect(),
            vec![(circle_top, Sense::Reversed)],
        ],
    );
    let wall = face_with_loops(
        &mut builder,
        &mut body,
        SurfaceDef::cylinder(
            Point3::new(hole.centre_x, hole.centre_y, z0),
            Vector3::new(0.0, 0.0, 1.0),
            hole.radius,
        ),
        // The material is outside the hole, so the wall's outward normal points at
        // the axis: the face runs against its surface.
        Sense::Reversed,
        vec![vec![
            (seam, Sense::Forward),
            (circle_top, Sense::Forward),
            (seam, Sense::Reversed),
            (circle_bottom, Sense::Reversed),
        ]],
    );

    let mut faces = vec![bottom_face, top_face, wall];
    faces.extend(box_sides(&mut builder, &mut body, &frame));
    body.shells.push(Shell { faces });
    body
}

/// The box with a rod through it: the same walls and punctured caps, the tool's
/// wall split into the part above the box and the part below it, and the tool's
/// two ends capped.
fn build_union((x0, x1, y0, y1, z0, z1): (f64, f64, f64, f64, f64, f64), rod: Rod) -> Body {
    let hole = rod.hole;
    let mut builder = Builder::new();
    let mut body = Body {
        kind: cadio_model::BodyKind::Solid,
        id: EntityId::new(0),
        // A boolean rebuilds faces and loops rather than sweeping a profile, so it has no
        // sweep to record; that is what makes a fillet refuse it by name.
        sweep: None,
        shells: Vec::new(),
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: Vec::new(),
        curves: Vec::new(),
        tolerance: Tolerance::for_scale(
            2.0 * ((x1 - x0)
                .max(y1 - y0)
                .max(z1 - z0)
                .max(rod.to_z - rod.from_z))
            .max(1.0),
        ),
    };
    body.id = builder.id();
    let frame = box_frame(&mut builder, &mut body, (x0, x1, y0, y1, z0, z1));

    let seam = |z: f64| Point3::new(hole.centre_x + hole.radius, hole.centre_y, z);
    let at_bottom = vertex(&mut builder, &mut body, seam(z0));
    let at_top = vertex(&mut builder, &mut body, seam(z1));
    let at_from = vertex(&mut builder, &mut body, seam(rod.from_z));
    let at_to = vertex(&mut builder, &mut body, seam(rod.to_z));

    let circle = |builder: &mut Builder, body: &mut Body, z: f64, vertex: EntityId| {
        circle(
            builder,
            body,
            Point3::new(hole.centre_x, hole.centre_y, z),
            Vector3::new(0.0, 0.0, 1.0),
            hole.radius,
            vertex,
        )
    };
    // The two circles where the tool passes through the box's caps, and the two
    // at the tool's own ends.
    let inner_bottom = circle(&mut builder, &mut body, z0, at_bottom);
    let inner_top = circle(&mut builder, &mut body, z1, at_top);
    let end_from = circle(&mut builder, &mut body, rod.from_z, at_from);
    let end_to = circle(&mut builder, &mut body, rod.to_z, at_to);

    let seam_below = line(&mut builder, &mut body, seam(rod.from_z), seam(z0));
    let seam_above = line(&mut builder, &mut body, seam(z1), seam(rod.to_z));

    // The caps keep their outline and lose the disc the tool passes through.
    let bottom_face = face_with_loops(
        &mut builder,
        &mut body,
        SurfaceDef::plane(Point3::new(0.0, 0.0, z0), Vector3::new(0.0, 0.0, -1.0)),
        Sense::Forward,
        vec![
            frame
                .bottom
                .iter()
                .rev()
                .map(|id| (*id, Sense::Reversed))
                .collect(),
            vec![(inner_bottom, Sense::Forward)],
        ],
    );
    let top_face = face_with_loops(
        &mut builder,
        &mut body,
        SurfaceDef::plane(Point3::new(0.0, 0.0, z1), Vector3::new(0.0, 0.0, 1.0)),
        Sense::Forward,
        vec![
            frame.top.iter().map(|id| (*id, Sense::Forward)).collect(),
            vec![(inner_top, Sense::Reversed)],
        ],
    );

    // The tool's wall, in two bands: below the box and above it. The material is
    // inside the cylinder, so each face runs with its surface, and each circle is
    // used once in each direction: forward where the cap below it uses it
    // reversed, and the other way round.
    let cylinder = |z: f64| {
        SurfaceDef::cylinder(
            Point3::new(hole.centre_x, hole.centre_y, z),
            Vector3::new(0.0, 0.0, 1.0),
            hole.radius,
        )
    };
    let below = face_with_loops(
        &mut builder,
        &mut body,
        cylinder(rod.from_z),
        Sense::Forward,
        vec![vec![
            (seam_below, Sense::Forward),
            (inner_bottom, Sense::Reversed),
            (seam_below, Sense::Reversed),
            (end_from, Sense::Forward),
        ]],
    );
    let above = face_with_loops(
        &mut builder,
        &mut body,
        cylinder(z1),
        Sense::Forward,
        vec![vec![
            (seam_above, Sense::Forward),
            (end_to, Sense::Reversed),
            (seam_above, Sense::Reversed),
            (inner_top, Sense::Forward),
        ]],
    );

    // The rod's own ends. Each takes the sense its band left free.
    let start_cap = face_with_loops(
        &mut builder,
        &mut body,
        SurfaceDef::plane(
            Point3::new(0.0, 0.0, rod.from_z),
            Vector3::new(0.0, 0.0, -1.0),
        ),
        Sense::Forward,
        vec![vec![(end_from, Sense::Reversed)]],
    );
    let end_cap = face_with_loops(
        &mut builder,
        &mut body,
        SurfaceDef::plane(Point3::new(0.0, 0.0, rod.to_z), Vector3::new(0.0, 0.0, 1.0)),
        Sense::Forward,
        vec![vec![(end_to, Sense::Forward)]],
    );

    let mut faces = vec![bottom_face, top_face, below, above, start_cap, end_cap];
    faces.extend(box_sides(&mut builder, &mut body, &frame));
    body.shells.push(Shell { faces });
    body
}

fn vertex(builder: &mut Builder, body: &mut Body, point: Point3) -> EntityId {
    if let Some(existing) = body
        .vertices
        .iter()
        .find(|existing| existing.point == point)
    {
        return existing.id;
    }
    let id = builder.id();
    body.vertices.push(Vertex {
        id,
        point,
        tolerance: body.tolerance,
    });
    id
}

fn line(builder: &mut Builder, body: &mut Body, a: Point3, b: Point3) -> EntityId {
    let start = vertex(builder, body, a);
    let end = vertex(builder, body, b);
    let id = builder.id();
    let curve = CurveRef(body.curves.len());
    body.curves.push(CurveDef::line(a, b));
    body.edges.push(Edge {
        id,
        curve,
        vertices: [start, end],
        tolerance: body.tolerance,
    });
    id
}

fn circle(
    builder: &mut Builder,
    body: &mut Body,
    centre: Point3,
    normal: Vector3,
    radius: f64,
    vertex: EntityId,
) -> EntityId {
    let id = builder.id();
    let curve = CurveRef(body.curves.len());
    let start = body
        .vertex(vertex)
        .map(|found| CurveDef::angle_of(centre, normal, found.point))
        .unwrap_or(0.0);
    body.curves.push(CurveDef::arc(
        centre,
        normal,
        radius,
        start,
        std::f64::consts::TAU,
    ));
    body.edges.push(Edge {
        id,
        curve,
        vertices: [vertex, vertex],
        tolerance: body.tolerance,
    });
    id
}

/// An edge on a closed rim: one vertex, used at both ends, and the rim's own curve.
fn rim_curve(builder: &mut Builder, body: &mut Body, rim: &CurveDef, vertex: EntityId) -> EntityId {
    let id = builder.id();
    let curve = CurveRef(body.curves.len());
    body.curves.push(rim.clone());
    body.edges.push(Edge {
        id,
        curve,
        vertices: [vertex, vertex],
        tolerance: body.tolerance,
    });
    id
}

/// One loop of a cell's boundary, ordered into a chain: each coedge ends where the next begins.
///
/// The boolean collects a face's coedges from the *cell* it bounds, which knows which edges lie on that face but
/// not in what order they run. Handing them to `Face` unordered produced a 64-coedge loop whose consecutive ends
/// were not adjacent — a body that closed, weighed correctly and failed only when a check asked whether a loop was
/// a loop. Walking the vertices puts them in order; a set that will not walk is left as it came, and `validate`
/// says so by name rather than a caller discovering it from a mesh.
fn chained_loop(body: &Body, pairs: Vec<(EntityId, Sense)>) -> Vec<(EntityId, Sense)> {
    let ends = |pair: &(EntityId, Sense)| -> Option<(EntityId, EntityId)> {
        let edge = body.edge(pair.0)?;
        Some(match pair.1 {
            Sense::Forward => (edge.vertices[0], edge.vertices[1]),
            Sense::Reversed => (edge.vertices[1], edge.vertices[0]),
        })
    };
    let mut remaining = pairs;
    let mut ordered = Vec::with_capacity(remaining.len());
    let Some(mut current) = remaining.first().and_then(ends).map(|(start, _)| start) else {
        return remaining;
    };
    while !remaining.is_empty() {
        let Some(at) = remaining
            .iter()
            .position(|pair| ends(pair).is_some_and(|(start, _)| start == current))
        else {
            // Not a chain: leave what is left in the order it came, so the body says so rather than a walk
            // inventing an edge that is not there.
            ordered.append(&mut remaining);
            break;
        };
        let pair = remaining.remove(at);
        if let Some((_, end)) = ends(&pair) {
            current = end;
        }
        ordered.push(pair);
    }
    ordered
}

fn face_with_loops(
    builder: &mut Builder,
    body: &mut Body,
    surface: SurfaceDef,
    sense: Sense,
    loops: Vec<Vec<(EntityId, Sense)>>,
) -> Face {
    let id = builder.id();
    let reference = SurfaceRef(body.surfaces.len());
    // On a **plane** a face is a region: its first loop bounds it and the rest are holes in it — a cap with a
    // bore, a plate with a pocket. A curved surface's face can be a **band** whose two loops are both its
    // boundary, so the rule is the surface's kind, not the loop count.
    let holes = matches!(surface, SurfaceDef::Plane { .. });
    // The cell knows which edges bound a face and not in what order they run; a loop has to be a chain.
    let loops: Vec<Vec<(EntityId, Sense)>> = loops
        .into_iter()
        .map(|coedges| chained_loop(body, coedges))
        .collect();
    body.surfaces.push(surface);
    Face {
        domain: None,
        id,
        surface: reference,
        sense,
        loops: loops
            .into_iter()
            .enumerate()
            .map(|(index, coedges)| Loop {
                internal: holes && index > 0,
                split: None,
                coedges: coedges
                    .into_iter()
                    .map(|(edge, sense)| Coedge {
                        pcurve: None,
                        edge,
                        sense,
                    })
                    .collect(),
            })
            .collect(),
        tolerance: body.tolerance,
    }
}

#[cfg(test)]
mod chain_tests {
    use super::*;
    use cadio_model::{CurveDef, CurveRef, Edge, Point3, Vector3, Vertex};

    /// A square of four edges over four vertices, and nothing else: enough to ask whether a set of pairs walks.
    fn square() -> Body {
        let points = [
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
        ];
        let mut body = Body {
            kind: cadio_model::BodyKind::Solid,
            id: EntityId::new(1),
            sweep: None,
            shells: Vec::new(),
            edges: Vec::new(),
            vertices: Vec::new(),
            surfaces: Vec::new(),
            curves: vec![CurveDef::Line {
                origin: points[0],
                direction: Vector3::new(1.0, 0.0, 0.0),
                length: 1.0,
            }],
            tolerance: cadio_model::Tolerance::default(),
        };
        for (index, point) in points.iter().enumerate() {
            body.vertices.push(Vertex {
                id: EntityId::new(10 + index as u64),
                point: *point,
                tolerance: cadio_model::Tolerance::default(),
            });
        }
        for index in 0..4u64 {
            body.edges.push(Edge {
                id: EntityId::new(20 + index),
                curve: CurveRef(0),
                vertices: [
                    EntityId::new(10 + index),
                    EntityId::new(10 + (index + 1) % 4),
                ],
                tolerance: cadio_model::Tolerance::default(),
            });
        }
        body.curves.push(CurveDef::Line {
            origin: Point3::new(0.0, 0.0, 0.0),
            direction: Vector3::new(1.0, 0.0, 0.0),
            length: 1.0,
        });
        body
    }

    #[test]
    fn a_set_of_coedges_becomes_a_chain_and_a_set_that_will_not_walk_is_left_alone() {
        let body = square();
        let pair = |edge: u64, sense: Sense| (EntityId::new(20 + edge), sense);

        // Scrambled input, chained output: each coedge ends where the next begins.
        let ordered = chained_loop(
            &body,
            vec![
                pair(2, Sense::Forward),
                pair(0, Sense::Forward),
                pair(3, Sense::Forward),
                pair(1, Sense::Forward),
            ],
        );
        let ends: Vec<(EntityId, EntityId)> = ordered
            .iter()
            .map(|pair| {
                let edge = body.edge(pair.0).expect("an edge");
                match pair.1 {
                    Sense::Forward => (edge.vertices[0], edge.vertices[1]),
                    Sense::Reversed => (edge.vertices[1], edge.vertices[0]),
                }
            })
            .collect();
        for index in 0..ends.len() {
            assert_eq!(
                ends[index].1,
                ends[(index + 1) % ends.len()].0,
                "coedge {index} ends where the next begins"
            );
        }

        // Reversed senses chain too, and a set that cannot walk is returned as it came rather than invented into
        // an order it does not have.
        let reversed = chained_loop(
            &body,
            vec![pair(0, Sense::Reversed), pair(3, Sense::Reversed)],
        );
        assert_eq!(reversed.len(), 2);
        assert_eq!(reversed[0], pair(0, Sense::Reversed));
        assert_eq!(reversed[1], pair(3, Sense::Reversed));

        let unchainable = chained_loop(
            &body,
            vec![pair(0, Sense::Forward), pair(2, Sense::Forward)],
        );
        assert_eq!(
            unchainable,
            vec![pair(0, Sense::Forward), pair(2, Sense::Forward)],
            "a set that will not walk keeps the order it came in"
        );
    }
}
