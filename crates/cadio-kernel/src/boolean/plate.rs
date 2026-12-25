//! Plate and cylindrical-feature structure recognition for Boolean admission checks.
//!
//! These read-only recognizers inspect target bodies before [`crate::fuse`] runs so
//! feature-specific commands (`cut`, `cut_through_hole`, `union_through_rod`,
//! `combine_cylinder`) enforce their documented refusal contracts without constructing
//! any geometry of their own.

use cadio_model::{Body, CurveDef, Point3, Sense, SurfaceDef, Tolerance};

use crate::capability::{BooleanOperation, Capability};
use crate::error::KernelError;

/// Axis-aligned extents of a rectangular plate target.
#[derive(Clone, Copy, Debug)]
pub(super) struct PlateBounds {
    pub(super) x0: f64,
    pub(super) x1: f64,
    pub(super) y0: f64,
    pub(super) y1: f64,
    pub(super) z0: f64,
    pub(super) z1: f64,
}

impl PlateBounds {
    /// Whether every one of the eight box corners is present in `body.vertices` within `tolerance`.
    pub(super) fn has_all_corners(self, body: &Body, tolerance: f64) -> bool {
        for x in [self.x0, self.x1] {
            for y in [self.y0, self.y1] {
                for z in [self.z0, self.z1] {
                    let corner = Point3::new(x, y, z);
                    if !body
                        .vertices
                        .iter()
                        .any(|vertex| vertex.point.distance(corner) <= tolerance)
                    {
                        return false;
                    }
                }
            }
        }
        true
    }

    /// Whether a circle `(centre, radius)` lies strictly inside the plate's XY outline by `margin`.
    pub(super) fn contains_circle(self, centre: (f64, f64), radius: f64, margin: f64) -> bool {
        centre.0 - radius > self.x0 + margin
            && centre.0 + radius < self.x1 - margin
            && centre.1 - radius > self.y0 + margin
            && centre.1 + radius < self.y1 - margin
    }

    /// Whether a circle `(centre, radius)` is tangent to any side wall within `tolerance`.
    pub(super) fn touches_side_wall(self, centre: (f64, f64), radius: f64, tolerance: f64) -> bool {
        let left = centre.0 - radius;
        let right = centre.0 + radius;
        let bottom = centre.1 - radius;
        let top = centre.1 + radius;
        (left - self.x0).abs() <= tolerance
            || (right - self.x1).abs() <= tolerance
            || (bottom - self.y0).abs() <= tolerance
            || (top - self.y1).abs() <= tolerance
    }

    /// Whether a circle `(centre, radius)` crosses or touches the plate's XY side walls.
    pub(super) fn exits_side_wall(self, centre: (f64, f64), radius: f64) -> bool {
        centre.0 - radius <= self.x0
            || centre.0 + radius >= self.x1
            || centre.1 - radius <= self.y0
            || centre.1 + radius >= self.y1
    }

    /// Whether `height` coincides with either horizontal cap plane.
    pub(super) fn at_cap(self, height: f64) -> bool {
        (height - self.z0).abs() <= 1e-9 || (height - self.z1).abs() <= 1e-9
    }
}

/// A round feature recognized on a plate's horizontal faces for admission checks.
///
/// A feature opens on one horizontal plane and ends on another: a boss stands up from the plane
/// it opens on, a pocket is cut down from it, and the plane it opens on is the plate's top face,
/// another feature's top, or another feature's floor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum RoundFeature {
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
    /// Material removed from `top` down to `bottom`: a hole whose ends are both openings in faces.
    Hole {
        centre: (f64, f64),
        radius: f64,
        top: f64,
        bottom: f64,
    },
}

impl RoundFeature {
    pub(super) fn centre(self) -> (f64, f64) {
        match self {
            RoundFeature::Boss { centre, .. }
            | RoundFeature::Pocket { centre, .. }
            | RoundFeature::Hole { centre, .. } => centre,
        }
    }

    pub(super) fn radius(self) -> f64 {
        match self {
            RoundFeature::Boss { radius, .. }
            | RoundFeature::Pocket { radius, .. }
            | RoundFeature::Hole { radius, .. } => radius,
        }
    }

    /// The disc plane the feature ends at (`None` for a through hole).
    pub(super) fn end(self) -> Option<f64> {
        match self {
            RoundFeature::Boss { top, .. } => Some(top),
            RoundFeature::Pocket { floor, .. } => Some(floor),
            RoundFeature::Hole { .. } => None,
        }
    }

    /// Every horizontal plane the feature opens on: one for a boss or pocket, two for a hole.
    pub(super) fn openings(self) -> Vec<f64> {
        match self {
            RoundFeature::Boss { rim, .. } | RoundFeature::Pocket { rim, .. } => vec![rim],
            RoundFeature::Hole { top, bottom, .. } => vec![top, bottom],
        }
    }
}

/// A plate with cylindrical round features recognized on its horizontal faces.
#[derive(Clone, Debug)]
pub(super) struct PlateLike {
    pub(super) bounds: PlateBounds,
    pub(super) features: Vec<RoundFeature>,
}

/// A circle read off a horizontal face: centre, radius, and Z height.
#[derive(Clone, Copy, Debug)]
struct ReadCircle {
    centre: (f64, f64),
    radius: f64,
    z: f64,
}

/// A cylindrical wall read off a body: low/high Z heights, circle, and outward orientation.
#[derive(Clone, Copy, Debug)]
struct ReadWall {
    low: f64,
    high: f64,
    centre: (f64, f64),
    radius: f64,
    outward: bool,
}

/// Euclidean distance in the XY plane.
pub(super) fn xy_distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn same_point(centre: (f64, f64), other: (f64, f64), tolerance: f64) -> bool {
    (centre.0 - other.0).abs() <= tolerance && (centre.1 - other.1).abs() <= tolerance
}

/// Whether `body` carries only planar, cylindrical, or conical surfaces.
pub(super) fn uses_round_surfaces(body: &Body) -> bool {
    body.surfaces.iter().all(|s| {
        matches!(
            s,
            SurfaceDef::Plane { .. } | SurfaceDef::Cylinder { .. } | SurfaceDef::Cone { .. }
        )
    })
}

/// Read an axis-aligned rectangular plate's extents, or refuse naming the mismatch.
pub(super) fn plate_of(
    target: &Body,
    operation: BooleanOperation,
    tolerance: f64,
) -> Result<PlateBounds, KernelError> {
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
    let mut bounds = PlateBounds {
        x0: f64::INFINITY,
        x1: f64::NEG_INFINITY,
        y0: f64::INFINITY,
        y1: f64::NEG_INFINITY,
        z0: f64::INFINITY,
        z1: f64::NEG_INFINITY,
    };
    for vertex in &target.vertices {
        let point = vertex.point;
        bounds.x0 = bounds.x0.min(point.x);
        bounds.x1 = bounds.x1.max(point.x);
        bounds.y0 = bounds.y0.min(point.y);
        bounds.y1 = bounds.y1.max(point.y);
        bounds.z0 = bounds.z0.min(point.z);
        bounds.z1 = bounds.z1.max(point.z);
    }
    let misaligned = || unsupported("the target must be an axis-aligned plate");
    if !bounds.has_all_corners(target, tolerance) {
        return Err(misaligned());
    }
    let sides = [
        (0usize, -1.0, bounds.x0),
        (0, 1.0, bounds.x1),
        (1, -1.0, bounds.y0),
        (1, 1.0, bounds.y1),
        (2, -1.0, bounds.z0),
        (2, 1.0, bounds.z1),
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

/// Recognize a plate with cylindrical round features on its horizontal faces.
pub(super) fn read_plate(
    body: &Body,
    operation: BooleanOperation,
    tolerance: Tolerance,
) -> Result<PlateLike, KernelError> {
    let not_a_plate = || {
        KernelError::unsupported(
            Capability::Boolean(operation),
            "the target must be a plate: six planar faces, twelve straight edges and eight \
             corners, or that plate with round features on its horizontal faces",
        )
    };
    if body.shells.len() != 1 {
        return Err(not_a_plate());
    }
    let extracted = extract_plate_geometry(body, tolerance).ok_or_else(not_a_plate)?;
    let runs = group_wall_runs(extracted.walls, tolerance.linear());
    let features = match_runs_to_features(
        runs,
        &extracted.circles,
        &extracted.holes,
        tolerance.linear(),
    )
    .ok_or_else(not_a_plate)?;
    Ok(PlateLike {
        bounds: extracted.bounds,
        features,
    })
}

struct ExtractedPlate {
    bounds: PlateBounds,
    circles: Vec<ReadCircle>,
    holes: Vec<ReadCircle>,
    walls: Vec<ReadWall>,
}

fn extract_plate_geometry(body: &Body, tolerance: Tolerance) -> Option<ExtractedPlate> {
    let mut caps: Vec<(f64, Vec<Point3>)> = Vec::new();
    let mut circles: Vec<ReadCircle> = Vec::new();
    let mut holes: Vec<ReadCircle> = Vec::new();
    let mut walls: Vec<ReadWall> = Vec::new();
    let mut sides = 0usize;

    for face in &body.shells[0].faces {
        let surface = body.surfaces.get(face.surface.0)?;
        match surface {
            SurfaceDef::Plane { normal, origin } => {
                let flat = normal
                    .normalized()
                    .is_some_and(|n| n.z.abs() >= 1.0 - tolerance.angular());
                if !flat {
                    sides += 1;
                    continue;
                }
                let z = origin.z;
                let outer = face.loops.first()?;
                let mut rectangle = true;
                let mut corners = Vec::new();
                let mut outer_circle = None;
                for coedge in &outer.coedges {
                    let edge = body.edge(coedge.edge)?;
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
                                return None;
                            }
                            outer_circle = Some(ReadCircle {
                                centre: (centre.x, centre.y),
                                radius: *radius,
                                z,
                            });
                            rectangle = false;
                        }
                        _ => return None,
                    }
                }
                if rectangle && outer.coedges.len() >= 4 {
                    caps.push((z, corners));
                } else {
                    circles.push(outer_circle?);
                }
                for loop_ in face.loops.iter().skip(1) {
                    if loop_.coedges.len() != 1 {
                        return None;
                    }
                    let edge = body.edge(loop_.coedges[0].edge)?;
                    match body.curves.get(edge.curve.0) {
                        Some(CurveDef::Circle { centre, radius, .. }) => holes.push(ReadCircle {
                            centre: (centre.x, centre.y),
                            radius: *radius,
                            z,
                        }),
                        _ => return None,
                    }
                }
            }
            SurfaceDef::Cylinder { .. } => {
                let mut rim_circles: Vec<((f64, f64), f64, f64)> = Vec::new();
                for loop_ in &face.loops {
                    for coedge in &loop_.coedges {
                        let edge = body.edge(coedge.edge)?;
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
                    return None;
                }
                let (low, high) = if rim_circles[0].2 <= rim_circles[1].2 {
                    (rim_circles[0], rim_circles[1])
                } else {
                    (rim_circles[1], rim_circles[0])
                };
                if !same_point(low.0, high.0, tolerance.linear())
                    || (low.1 - high.1).abs() > tolerance.linear()
                {
                    return None;
                }
                walls.push(ReadWall {
                    low: low.2,
                    high: high.2,
                    centre: low.0,
                    radius: low.1,
                    outward: face.sense == Sense::Forward,
                });
            }
            _ => return None,
        }
    }

    if caps.len() != 2 || sides != 4 {
        return None;
    }
    caps.sort_by(|one, other| one.0.total_cmp(&other.0));
    let mut bounds = PlateBounds {
        x0: f64::INFINITY,
        x1: f64::NEG_INFINITY,
        y0: f64::INFINITY,
        y1: f64::NEG_INFINITY,
        z0: caps[0].0,
        z1: caps[1].0,
    };
    for point in caps.iter().flat_map(|(_, corners)| corners.iter()) {
        bounds.x0 = bounds.x0.min(point.x);
        bounds.x1 = bounds.x1.max(point.x);
        bounds.y0 = bounds.y0.min(point.y);
        bounds.y1 = bounds.y1.max(point.y);
    }
    if !(bounds.x0 < bounds.x1 && bounds.y0 < bounds.y1 && bounds.z0 < bounds.z1)
        || !bounds.has_all_corners(body, tolerance.linear())
    {
        return None;
    }

    Some(ExtractedPlate {
        bounds,
        circles,
        holes,
        walls,
    })
}

fn group_wall_runs(walls: Vec<ReadWall>, linear: f64) -> Vec<ReadWall> {
    let mut runs: Vec<ReadWall> = Vec::new();
    for wall in walls {
        let merged = runs.iter().position(|run| {
            let same_axis = same_point(run.centre, wall.centre, linear)
                && (run.radius - wall.radius).abs() <= linear
                && run.outward == wall.outward;
            let touches =
                (wall.low - run.high).abs() <= linear || (wall.high - run.low).abs() <= linear;
            same_axis && touches
        });
        match merged {
            Some(index) => {
                runs[index].low = runs[index].low.min(wall.low);
                runs[index].high = runs[index].high.max(wall.high);
            }
            None => runs.push(wall),
        }
    }
    runs
}

fn match_runs_to_features(
    runs: Vec<ReadWall>,
    circles: &[ReadCircle],
    holes: &[ReadCircle],
    linear: f64,
) -> Option<Vec<RoundFeature>> {
    let matches = |circle: &ReadCircle, centre: (f64, f64), radius: f64, z: f64| {
        same_point(circle.centre, centre, linear)
            && (circle.radius - radius).abs() <= linear
            && (circle.z - z).abs() <= linear
    };
    let mut used_end = vec![false; circles.len()];
    let mut used_rim = vec![false; holes.len()];
    let mut features = Vec::new();

    for run in runs {
        let (low, high, centre, radius) = (run.low, run.high, run.centre, run.radius);
        let disc_at = |z: f64| circles.iter().position(|c| matches(c, centre, radius, z));
        let rim_at_plane = |z: f64| holes.iter().position(|h| matches(h, centre, radius, z));
        let no_disc = disc_at(low).is_none() && disc_at(high).is_none();
        if !run.outward && no_disc {
            for z in [low, high] {
                let index = rim_at_plane(z)?;
                if used_rim[index] {
                    return None;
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
        let (rim_z, end_z) = if run.outward {
            (low, high)
        } else {
            (high, low)
        };
        let end_index = disc_at(end_z)?;
        if used_end[end_index] {
            return None;
        }
        used_end[end_index] = true;
        let rim_index = rim_at_plane(rim_z)?;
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
        return None;
    }
    Some(features)
}
