//! Generalized cylindrical through-hole removal on arbitrary closed B-Rep solids.
//!
//! Unlike the axis-aligned rectangular plate fast path in [`super::plate`], this module admits
//! any closed manifold solid — stepped brackets, filleted housings, curved primitives, or
//! imported STEP parts — constructs an exact analytic cylindrical tool spanning beyond the
//! target's bounding envelope along the hole axis, and delegates subtraction, validation, and
//! topology-journal lineage strictly to [`crate::fuse::fuse_region`].

use cadio_model::{Body, CurveDef, Plane, Point3, Profile, SurfaceDef, Tolerance, Vector3};

use super::Hole;
use crate::capability::{BooleanOperation, Capability};
use crate::error::KernelError;
use crate::fuse::{FuseOptions, FuseResult, Selection};
use crate::solid_boolean::require_solids;
use crate::spatial::Aabb3;

/// A cylindrical through-hole defined by an axis point, axis direction, and radius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrientedHole {
    pub origin: Point3,
    pub axis: Vector3,
    pub radius: f64,
}

impl OrientedHole {
    /// Construct an oriented cylindrical through-hole passing through `origin` along `axis`.
    pub const fn new(origin: Point3, axis: Vector3, radius: f64) -> Self {
        Self {
            origin,
            axis,
            radius,
        }
    }

    /// Lift a Z-aligned [`Hole`] into an [`OrientedHole`] along `+Z`.
    pub const fn from_hole(hole: Hole) -> Self {
        Self {
            origin: Point3::new(hole.centre_x, hole.centre_y, 0.0),
            axis: Vector3::new(0.0, 0.0, 1.0),
            radius: hole.radius,
        }
    }

    /// Construct a through-hole parallel to the world X axis at `(y, z)`.
    pub const fn along_x(y: f64, z: f64, radius: f64) -> Self {
        Self::new(Point3::new(0.0, y, z), Vector3::new(1.0, 0.0, 0.0), radius)
    }

    /// Construct a through-hole parallel to the world Y axis at `(x, z)`.
    pub const fn along_y(x: f64, z: f64, radius: f64) -> Self {
        Self::new(Point3::new(x, 0.0, z), Vector3::new(0.0, 1.0, 0.0), radius)
    }

    /// Construct a through-hole parallel to the world Z axis at `(x, y)`.
    pub const fn along_z(x: f64, y: f64, radius: f64) -> Self {
        Self::new(Point3::new(x, y, 0.0), Vector3::new(0.0, 0.0, 1.0), radius)
    }
}

/// Strictly validate a 2D Z-aligned [`Hole`] specification.
pub(super) fn validate_hole_2d(hole: Hole) -> Result<(), KernelError> {
    if !(hole.centre_x.is_finite() && hole.centre_y.is_finite()) {
        return Err(KernelError::Degenerate {
            what: "the hole centre coordinates must be finite",
        });
    }
    if !(hole.radius.is_finite() && hole.radius > 0.0) {
        return Err(KernelError::Degenerate {
            what: "the hole radius must be a positive distance",
        });
    }
    Ok(())
}

/// Strictly validate an [`OrientedHole`], returning its normalized unit axis.
fn validate_oriented_hole(hole: OrientedHole) -> Result<Vector3, KernelError> {
    if !(hole.origin.x.is_finite() && hole.origin.y.is_finite() && hole.origin.z.is_finite()) {
        return Err(KernelError::Degenerate {
            what: "the hole origin must have finite coordinates",
        });
    }
    if !(hole.axis.x.is_finite() && hole.axis.y.is_finite() && hole.axis.z.is_finite()) {
        return Err(KernelError::Degenerate {
            what: "the hole axis must be a finite non-zero direction",
        });
    }
    let max_abs = hole
        .axis
        .x
        .abs()
        .max(hole.axis.y.abs())
        .max(hole.axis.z.abs());
    if !(max_abs.is_finite() && max_abs > 0.0) {
        return Err(KernelError::Degenerate {
            what: "the hole axis must be a finite non-zero direction",
        });
    }
    let scaled = Vector3::new(
        hole.axis.x / max_abs,
        hole.axis.y / max_abs,
        hole.axis.z / max_abs,
    );
    let unit_axis = scaled.normalized().ok_or(KernelError::Degenerate {
        what: "the hole axis must be a finite non-zero direction",
    })?;
    if !(hole.radius.is_finite() && hole.radius > 0.0) {
        return Err(KernelError::Degenerate {
            what: "the hole radius must be a positive distance",
        });
    }
    Ok(unit_axis)
}

/// Subtract an arbitrary-axis cylindrical through-hole from any valid closed B-Rep solid,
/// retaining its [`cadio_model::TopologyJournal`] evolution.
pub(super) fn cut_general_through_hole_journalled(
    target: &Body,
    hole: OrientedHole,
) -> Result<FuseResult, KernelError> {
    let operation = BooleanOperation::Removal;
    require_solids(&[target], operation)?;
    if !(target.tolerance.linear().is_finite()
        && target.tolerance.linear() > 0.0
        && target.tolerance.angular().is_finite()
        && target.tolerance.angular() > 0.0)
    {
        return Err(KernelError::Degenerate {
            what: "the target body tolerance must be finite and positive",
        });
    }
    let unit_axis = validate_oriented_hole(hole)?;

    if target.shells.iter().all(|shell| shell.faces.is_empty()) {
        return Err(KernelError::unsupported(
            Capability::Boolean(operation),
            "a solid with no face bounds nothing",
        ));
    }
    if !crate::solid_boolean::is_closed_manifold(target) {
        return Err(KernelError::unsupported(
            Capability::Boolean(operation),
            "an operand has an open boundary or degenerate topology and cannot bound a closed solid",
        ));
    }

    let bounds = enclosing_bounds(target, target.tolerance).ok_or(KernelError::Degenerate {
        what: "the target solid has no finite geometric bounds",
    })?;
    if !is_finite_aabb(&bounds) {
        return Err(KernelError::Degenerate {
            what: "the target solid has non-finite bounds",
        });
    }
    let geometric_scale = bounds.diagonal();
    let tolerance = if geometric_scale.is_finite() && geometric_scale > 0.0 {
        target
            .tolerance
            .union(Tolerance::for_scale(geometric_scale))
    } else {
        target.tolerance
    };
    if hole.radius <= tolerance.linear() * 2.0 {
        return Err(KernelError::Degenerate {
            what: "the hole radius is smaller than the body's linear tolerance",
        });
    }

    let box_center = Point3::new(
        0.5 * (bounds.min.x + bounds.max.x),
        0.5 * (bounds.min.y + bounds.max.y),
        0.5 * (bounds.min.z + bounds.max.z),
    );
    let anchor_offset = (box_center - hole.origin).dot(unit_axis);
    let axis_anchor = hole.origin + unit_axis * anchor_offset;
    let ref_x = if unit_axis.x.abs() < 0.9 {
        Vector3::new(1.0, 0.0, 0.0)
    } else {
        Vector3::new(0.0, 1.0, 0.0)
    };
    let plane = Plane::new(axis_anchor, unit_axis, ref_x);
    let u_axis = plane.x_axis;
    let v_axis = plane.y_axis();

    let (mut u_min, mut u_max) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut v_min, mut v_max) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut t_min, mut t_max) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut max_corner_radius = 0.0_f64;

    for x in [bounds.min.x, bounds.max.x] {
        for y in [bounds.min.y, bounds.max.y] {
            for z in [bounds.min.z, bounds.max.z] {
                let d = Point3::new(x, y, z) - axis_anchor;
                let u = d.dot(u_axis);
                let v = d.dot(v_axis);
                let t = d.dot(unit_axis);
                u_min = u_min.min(u);
                u_max = u_max.max(u);
                v_min = v_min.min(v);
                v_max = v_max.max(v);
                t_min = t_min.min(t);
                t_max = t_max.max(t);
                max_corner_radius = max_corner_radius.max(u.hypot(v));
            }
        }
    }

    let margin = tolerance.linear().max(bounds.diagonal() * 1e-7) * 10.0;

    // Fast exact AABB disjointness check: cylinder cannot reach any corner-enclosing box point.
    let nearest_u = 0.0_f64.clamp(u_min, u_max);
    let nearest_v = 0.0_f64.clamp(v_min, v_max);
    if nearest_u.hypot(nearest_v) > hole.radius + margin {
        return Err(KernelError::unsupported(
            Capability::Boolean(operation),
            "the hole lies outside the target solid and removes nothing",
        ));
    }

    // Fast exact AABB engulfment check: by convexity, every point of `target` lies inside the
    // cylinder when all eight corners of its enclosing box sit strictly inside the bore radius.
    if max_corner_radius < hole.radius - margin {
        return Err(KernelError::unsupported(
            Capability::Boolean(operation),
            "the cut leaves no boundary: the hole removes the entire solid",
        ));
    }

    let span = (t_max - t_min).max(0.0);
    let clearance = span
        .max(bounds.diagonal() * 0.5)
        .max(tolerance.linear() * 100.0);
    let half_length = t_min.abs().max(t_max.abs()) + clearance;
    if !(half_length.is_finite()
        && half_length > 0.0
        && axis_anchor.x.is_finite()
        && axis_anchor.y.is_finite()
        && axis_anchor.z.is_finite())
    {
        return Err(KernelError::Degenerate {
            what: "the cylindrical tool extents overflow finite coordinates",
        });
    }

    let mut tool = crate::extrude_on(
        &Profile::circle(hole.radius),
        plane,
        crate::Limit::offset(half_length),
        crate::Limit::offset(half_length),
        tolerance,
    )?;
    if tool.tolerance.linear() > tolerance.linear() {
        tool.tolerance = tolerance;
        for vertex in &mut tool.vertices {
            vertex.tolerance = tolerance;
        }
        for edge in &mut tool.edges {
            edge.tolerance = tolerance;
        }
        for face in tool.shells.iter_mut().flat_map(|shell| &mut shell.faces) {
            face.tolerance = tolerance;
        }
    }

    let result = crate::fuse::fuse_region(
        target,
        &tool,
        Selection::Cut,
        FuseOptions::default(),
        tolerance,
    )?
    .ok_or_else(|| {
        KernelError::unsupported(
            Capability::Boolean(operation),
            "the cut leaves no boundary: the hole removes the entire solid",
        )
    })?;

    if let (Ok(vol_before), Ok(vol_after)) = (
        crate::mass::try_volume(target),
        crate::mass::try_volume(&result.body),
    ) && vol_before.is_finite()
        && vol_before > 0.0
        && vol_after.is_finite()
    {
        if vol_after <= 0.0 {
            return Err(KernelError::unsupported(
                Capability::Boolean(operation),
                "the cut leaves no boundary: the hole removes the entire solid",
            ));
        }
        if vol_after >= vol_before {
            return Err(KernelError::unsupported(
                Capability::Boolean(operation),
                "the hole did not remove measurable material from the target solid",
            ));
        }
    }

    Ok(result)
}

/// Compute a conservative enclosing AABB for `target` covering vertices, edges, and curved surfaces.
fn enclosing_bounds(target: &Body, tolerance: Tolerance) -> Option<Aabb3> {
    let mut bounds: Option<Aabb3> = None;
    for face in target.shells.iter().flat_map(|shell| &shell.faces) {
        if let Some(surface) = target.surface(face.surface) {
            let box_ = crate::wall::face_box(target, face, surface, tolerance);
            if is_finite_aabb(&box_) {
                bounds = Some(match bounds {
                    Some(acc) => acc.union(box_),
                    None => box_,
                });
            }
        }
    }
    let mut include = |point: Point3| {
        if !(point.x.is_finite() && point.y.is_finite() && point.z.is_finite()) {
            return;
        }
        let point_box = Aabb3::new(point, point);
        bounds = Some(match bounds {
            Some(acc) => acc.union(point_box),
            None => point_box,
        });
    };

    for vertex in &target.vertices {
        include(vertex.point);
    }
    for edge in &target.edges {
        match target.curve(edge.curve) {
            Some(CurveDef::Circle { centre, radius, .. })
                if radius.is_finite() && *radius > 0.0 =>
            {
                include(Point3::new(
                    centre.x - radius,
                    centre.y - radius,
                    centre.z - radius,
                ));
                include(Point3::new(
                    centre.x + radius,
                    centre.y + radius,
                    centre.z + radius,
                ));
            }
            Some(CurveDef::Ellipse { centre, major, .. }) if major.is_finite() && *major > 0.0 => {
                include(Point3::new(
                    centre.x - major,
                    centre.y - major,
                    centre.z - major,
                ));
                include(Point3::new(
                    centre.x + major,
                    centre.y + major,
                    centre.z + major,
                ));
            }
            _ => {}
        }
    }
    for face in target.shells.iter().flat_map(|shell| &shell.faces) {
        let Some(surface) = target.surface(face.surface) else {
            continue;
        };
        match surface {
            SurfaceDef::Nurbs(patch) => {
                for row in &patch.control {
                    for &pt in row {
                        include(pt);
                    }
                }
            }
            SurfaceDef::Sphere { centre, radius } if radius.is_finite() && *radius > 0.0 => {
                include(Point3::new(
                    centre.x - radius,
                    centre.y - radius,
                    centre.z - radius,
                ));
                include(Point3::new(
                    centre.x + radius,
                    centre.y + radius,
                    centre.z + radius,
                ));
            }
            SurfaceDef::Torus {
                centre,
                major_radius,
                minor_radius,
                ..
            } if major_radius.is_finite()
                && minor_radius.is_finite()
                && *major_radius > 0.0
                && *minor_radius > 0.0 =>
            {
                let reach = major_radius + minor_radius;
                include(Point3::new(
                    centre.x - reach,
                    centre.y - reach,
                    centre.z - reach,
                ));
                include(Point3::new(
                    centre.x + reach,
                    centre.y + reach,
                    centre.z + reach,
                ));
            }
            _ => {}
        }
    }

    bounds
}

fn is_finite_aabb(bounds: &Aabb3) -> bool {
    bounds.min.x.is_finite()
        && bounds.min.y.is_finite()
        && bounds.min.z.is_finite()
        && bounds.max.x.is_finite()
        && bounds.max.y.is_finite()
        && bounds.max.z.is_finite()
        && bounds.min.x <= bounds.max.x
        && bounds.min.y <= bounds.max.y
        && bounds.min.z <= bounds.max.z
}
