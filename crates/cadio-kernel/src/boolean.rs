//! Cylindrical feature commands check their own limits before calling cellular fusion.
//! Both tool solids and parameter-defined tools use the same intersection, selection
//! and assembly code. Oblique drill sections are ellipses.

use cadio_model::{
    Body, CurveDef, Plane, Point3, Profile, Sense, SurfaceDef, Tolerance, TopologyJournal, Vector3,
};

use crate::capability::{BooleanOperation, Capability};
use crate::error::KernelError;
use crate::fuse::FuseResult;
use crate::intersect::{IntersectError, surface_intersection};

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
    let bounds = plate_of(target, BooleanOperation::Union, target.tolerance.linear())?;
    union_rod(target, bounds, rod).map(|result| result.body)
}

/// Extend a Z-parallel rod past both stock faces, independent of the sketch axis.
pub fn union_rod_with_reach(
    target: &Body,
    hole: Hole,
    reach: f64,
) -> Result<FuseResult, KernelError> {
    let bounds = plate_of(target, BooleanOperation::Union, target.tolerance.linear())?;
    let rod = Rod::new(hole, bounds.4 - reach, bounds.5 + reach);
    union_rod(target, bounds, rod)
}

fn union_rod(
    target: &Body,
    bounds: (f64, f64, f64, f64, f64, f64),
    rod: Rod,
) -> Result<FuseResult, KernelError> {
    let operation = BooleanOperation::Union;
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
    let margin = target.tolerance.linear().max(radius * 1e-6);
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
    combine_rod(target, rod, operation)
}

fn combine_rod(
    target: &Body,
    rod: Rod,
    operation: BooleanOperation,
) -> Result<FuseResult, KernelError> {
    let half = (rod.to_z - rod.from_z) * 0.5;
    let plane = Plane {
        origin: Point3::new(rod.hole.centre_x, rod.hole.centre_y, rod.from_z + half),
        ..Plane::xy()
    };
    let tool = crate::extrude_on(
        &Profile::circle(rod.hole.radius),
        plane,
        crate::Limit::offset(half),
        crate::Limit::offset(half),
        target.tolerance,
    )?;
    crate::fuse::general_fuse(target, &tool, operation, target.tolerance)
}

/// Remove a cylindrical hole that passes entirely through an axis-aligned box.
pub fn cut_through_hole(target: &Body, hole: Hole) -> Result<Body, KernelError> {
    cut_through_hole_journalled(target, hole).map(|result| result.body)
}

/// Drill the stock and retain the lineage of its boundary for later edits.
pub fn cut_through_hole_journalled(target: &Body, hole: Hole) -> Result<FuseResult, KernelError> {
    let bounds = plate_of(target, BooleanOperation::Removal, target.tolerance.linear())?;
    if !(hole.radius.is_finite() && hole.radius > 0.0) {
        return Err(KernelError::Degenerate {
            what: "the hole radius must be a positive distance",
        });
    }
    // A hole that breaks the wall is not a hole: it is a notch, which this
    // closure does not cover.
    let margin = target.tolerance.linear().max(hole.radius * 1e-6);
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
    // Span the stock with both tool ends clear of the cap planes.
    let clearance = bounds.5 - bounds.4;
    let drill = Rod::new(hole, bounds.4 - clearance, bounds.5 + clearance);
    combine_rod(target, drill, BooleanOperation::Removal)
}

/// Remove the tool using cellular fusion. Plate drilling requires a fully penetrating tool.
pub fn cut(target: &Body, tool: &Body) -> Result<Body, KernelError> {
    cut_journalled(target, tool).map(|(body, _)| body)
}

/// Cut and retain the cell decomposition's topology history.
pub fn cut_journalled(target: &Body, tool: &Body) -> Result<(Body, TopologyJournal), KernelError> {
    let operation = BooleanOperation::Removal;
    let tolerance = Tolerance::for_scale(target.extent().max(tool.extent()));
    let plate_tol = Tolerance::for_scale(target.extent());
    if uses_round_surfaces(target)
        && uses_round_surfaces(tool)
        && let Ok(bounds) = plate_of(target, operation, plate_tol.linear())
    {
        check_drill(bounds, target, tool, plate_tol)?;
    }
    let result = crate::fuse::fuse_region(
        target,
        tool,
        crate::fuse::Selection::Cut,
        Default::default(),
        tolerance,
    )?
    .ok_or_else(|| {
        KernelError::unsupported(
            Capability::Boolean(operation),
            "the cut leaves no boundary: the tool removes the entire stock",
        )
    })?;
    Ok((result.body, result.journal))
}

fn check_drill(
    bounds: (f64, f64, f64, f64, f64, f64),
    target: &Body,
    tool: &Body,
    tolerance: Tolerance,
) -> Result<(), KernelError> {
    let operation = BooleanOperation::Removal;
    let unsupported =
        |reason: &'static str| KernelError::unsupported(Capability::Boolean(operation), reason);
    let (x0, x1, y0, y1, z0, z1) = bounds;
    let cylinder = cylinder_tool(tool, operation, tolerance)?;
    if cylinder.axis.z.abs() <= tolerance.angular() {
        return Err(unsupported(
            "a cap plane parallel to the tool's axis meets its wall in lines, not a rim",
        ));
    }
    let SurfaceDef::Cylinder { radius, .. } = cylinder.lateral else {
        for surface in &target.surfaces {
            surface_intersection(surface, &cylinder.lateral, tolerance.linear())
                .map_err(|error| refused(error, operation))?;
        }
        return Err(unsupported(
            "the tool must be a cylinder: one cylindrical wall and two planar ends",
        ));
    };
    let section_at =
        |z| cylinder.origin + cylinder.axis * ((z - cylinder.origin.z) / cylinder.axis.z);
    let (bottom, top) = (section_at(z0), section_at(z1));
    // The tool's own ends, as heights on its axis. Both have to clear the plate: a tool
    // that stops inside makes a blind pocket, whose floor this closure does not build.
    let end = |distance: f64| cylinder.origin.z + cylinder.axis.z * distance;
    let (tool_low, tool_high) = {
        let (one, other) = (end(cylinder.from), end(cylinder.to));
        (one.min(other), one.max(other))
    };
    let end_relief = radius * cylinder.axis.x.hypot(cylinder.axis.y);
    if end_relief <= tolerance.linear() {
        for end in [tool_low, tool_high] {
            if (end - z0).abs() <= tolerance.linear() || (end - z1).abs() <= tolerance.linear() {
                return Err(unsupported(
                    "a tool end lies in the plane of a plate cap: coincident faces are outside \
                 this closure",
                ));
            }
        }
    }
    if tool_high + end_relief < z0 - tolerance.linear()
        || tool_low - end_relief > z1 + tolerance.linear()
    {
        return Err(unsupported(
            "the tool lies entirely outside the plate along its axis, so it removes nothing",
        ));
    }
    if tool_low + end_relief >= z0 - tolerance.linear()
        || tool_high - end_relief <= z1 + tolerance.linear()
    {
        return Err(unsupported(
            "the tool is not fully penetrating: a blind pocket needs a floor this closure \
             does not build",
        ));
    }

    // A horizontal section has x/y half-widths r·hypot(1, axis_i/axis_z).
    // Between the plate caps only its centre moves, linearly along the tool axis.
    let rx = radius * (cylinder.axis.x / cylinder.axis.z).hypot(1.0);
    let ry = radius * (cylinder.axis.y / cylinder.axis.z).hypot(1.0);
    let reach = (
        bottom.x.min(top.x) - rx,
        bottom.x.max(top.x) + rx,
        bottom.y.min(top.y) - ry,
        bottom.y.max(top.y) + ry,
    );
    if reach.1 <= x0 + tolerance.linear()
        || reach.0 >= x1 - tolerance.linear()
        || reach.3 <= y0 + tolerance.linear()
        || reach.2 >= y1 - tolerance.linear()
    {
        return Err(unsupported(
            "the tool lies entirely outside the plate's outline, so it removes nothing",
        ));
    }
    let clearance = (reach.0 - x0)
        .min(x1 - reach.1)
        .min(reach.2 - y0)
        .min(y1 - reach.3);
    if clearance < -tolerance.linear() {
        return Err(unsupported(
            "the tool's axis is not strictly inside the plate's outline by more than \
             its radius, so it would exit through a side wall",
        ));
    }
    if clearance <= tolerance.linear() {
        return Err(unsupported(
            "the tool is tangent to a side wall of the plate",
        ));
    }

    Ok(())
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

fn same_point(centre: (f64, f64), other: (f64, f64), tolerance: f64) -> bool {
    (centre.0 - other.0).abs() <= tolerance && (centre.1 - other.1).abs() <= tolerance
}

/// Read a plate with round features out of a body.
///
/// Recognize caps, openings and runs of walls for the command's admission checks.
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
                    .is_some_and(|normal| normal.z.abs() >= 1.0 - tolerance.angular());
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
                                same_point(existing.0, found.0, tolerance.linear())
                                    && (existing.1 - found.1).abs() <= tolerance.linear()
                                    && (existing.2 - found.2).abs() <= tolerance.linear()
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
                if !same_point(low.0, high.0, tolerance.linear())
                    || (low.1 - high.1).abs() > tolerance.linear()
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
                    .any(|vertex| vertex.point.distance(corner) <= tolerance.linear())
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
            let same_axis = same_point(run.centre, wall.centre, tolerance.linear())
                && (run.radius - wall.radius).abs() <= tolerance.linear()
                && run.outward == wall.outward;
            let touches = (wall.low - run.high).abs() <= tolerance.linear()
                || (wall.high - run.low).abs() <= tolerance.linear();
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
        same_point(circle.centre, centre, tolerance.linear())
            && (circle.radius - radius).abs() <= tolerance.linear()
            && (circle.z - z).abs() <= tolerance.linear()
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
            let inside = centre.0 - radius > x0 + tolerance.linear()
                && centre.0 + radius < x1 - tolerance.linear()
                && centre.1 - radius > y0 + tolerance.linear()
                && centre.1 + radius < y1 - tolerance.linear();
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
            if apart + radius >= outline_radius - tolerance.linear() {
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
            if apart <= radius + other_radius + tolerance.linear() {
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

fn uses_round_surfaces(body: &Body) -> bool {
    body.surfaces.iter().all(|s| {
        matches!(
            s,
            SurfaceDef::Plane { .. } | SurfaceDef::Cylinder { .. } | SurfaceDef::Cone { .. }
        )
    })
}

/// Check the feature command's admission rules, then use cellular fusion.
pub fn combine_cylinder(
    target: &Body,
    tool: &Body,
    operation: BooleanOperation,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    match read_plate(target, operation, tolerance) {
        Err(error) if target.shells.len() != 1 => return Err(error),
        Ok(plate)
            if uses_round_surfaces(tool) || !crate::solid_boolean::is_closed_manifold(tool) =>
        {
            check_cylinder(plate, tool, operation, tolerance)?;
        }
        _ => {}
    }
    crate::fuse::general_fuse(target, tool, operation, tolerance).map(|result| result.body)
}

fn check_cylinder(
    plate: PlateLike,
    tool: &Body,
    operation: BooleanOperation,
    tolerance: Tolerance,
) -> Result<(), KernelError> {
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
    if cylinder.axis.dot(up).abs() < 1.0 - tolerance.angular() {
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
    let SurfaceDef::Cylinder { origin, radius, .. } = cylinder.lateral else {
        return Err(unsupported(
            "the tool must be a cylinder: one cylindrical wall and two planar ends",
        ));
    };
    let centre = (origin.x, origin.y);

    // The circle has to stay strictly inside the plate's outline, and it may not touch it.
    let left = centre.0 - radius;
    let right = centre.0 + radius;
    let bottom = centre.1 - radius;
    let top = centre.1 + radius;
    let touches = (left - x0).abs() <= tolerance.linear()
        || (right - x1).abs() <= tolerance.linear()
        || (bottom - y0).abs() <= tolerance.linear()
        || (top - y1).abs() <= tolerance.linear();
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
        if apart + radius < feature.radius() - tolerance.linear() {
            stack.push(end);
        }
    }
    stack.sort_by(f64::total_cmp);
    stack.dedup_by(|one, other| (*one - *other).abs() <= tolerance.linear());

    // A tool end in a face's plane is a coincident face, whichever face it is.
    for plane in &stack {
        if (near - plane).abs() <= tolerance.linear() || (far - plane).abs() <= tolerance.linear() {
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
        if apart + radius >= feature.radius() - tolerance.linear() {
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
                && (floor - level).abs() <= tolerance.linear()
            {
                let apart = ((centre.0 - pocket_centre.0).powi(2)
                    + (centre.1 - pocket_centre.1).powi(2))
                .sqrt();
                if apart + radius < pocket_radius - tolerance.linear() {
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
    check_planes(&grown, operation, tolerance)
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
            if (one_radius - other_radius).abs() > tolerance.linear() {
                return false;
            }
            let (Some(one_axis), Some(other_axis)) =
                (one_axis.normalized(), other_axis.normalized())
            else {
                return false;
            };
            if one_axis.dot(other_axis).abs() < 1.0 - tolerance.angular() {
                return false;
            }
            let apart = *other_origin - *one_origin;
            let along = one_axis * apart.dot(one_axis);
            let across = apart - along;
            across.dot(across).sqrt() <= tolerance.linear()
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
    let misaligned = || unsupported("the target must be an axis-aligned plate");
    for x in [bounds.0, bounds.1] {
        for y in [bounds.2, bounds.3] {
            for z in [bounds.4, bounds.5] {
                let corner = Point3::new(x, y, z);
                if !target
                    .vertices
                    .iter()
                    .any(|vertex| vertex.point.distance(corner) <= tolerance)
                {
                    return Err(misaligned());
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
    for face in &target.shells[0].faces {
        let Some(SurfaceDef::Plane { origin, normal }) = target.surface(face.surface) else {
            return Err(must_be_a_plate());
        };
        let Some(normal) = normal.normalized() else {
            return Err(KernelError::Degenerate {
                what: "a plane needs a non-zero normal",
            });
        };
        let normal = if face.sense == Sense::Forward {
            normal
        } else {
            normal * -1.0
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
            _ => return Err(misaligned()),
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
        if normal.dot(axis).abs() < 1.0 - tolerance.angular() {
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
    if to - from <= tolerance.linear() {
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

fn refused(error: IntersectError, operation: BooleanOperation) -> KernelError {
    match error {
        IntersectError::Degenerate(what) => KernelError::Degenerate { what },
        other => KernelError::unsupported(Capability::Boolean(operation), other.words()),
    }
}
