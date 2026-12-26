//! Documented admission checks for plate drilling (`boolean::cut`) and cylindrical feature
//! composition (`boolean::combine_cylinder`) ahead of unified cellular [`crate::fuse`].

use cadio_model::{Body, Point3, SurfaceDef, Tolerance, Vector3};

use super::plate::{PlateBounds, PlateLike, RoundFeature, xy_distance};
use crate::capability::{BooleanOperation, Capability};
use crate::error::KernelError;
use crate::intersect::{IntersectError, surface_intersection};

/// A cylindrical (or conical) tool and its two planar ends, read directly from the body.
struct CylinderTool {
    /// The tool's one non-planar surface. A cone is preserved so `check_drill` can let
    /// `surface_intersection` report the hyperbola refusal verbatim.
    lateral: SurfaceDef,
    /// A point on the tool's axis.
    origin: Point3,
    axis: Vector3,
    /// The two planar ends, as signed distances along `axis`.
    from: f64,
    to: f64,
}

impl CylinderTool {
    /// Ordered Z heights of the tool's two end centres.
    fn z_range(&self) -> (f64, f64) {
        let end = |distance: f64| self.origin.z + self.axis.z * distance;
        let (one, other) = (end(self.from), end(self.to));
        (one.min(other), one.max(other))
    }
}

/// Enforce the documented cylindrical drilling admission checks on a rectangular plate target.
pub(super) fn check_drill(
    bounds: PlateBounds,
    target: &Body,
    tool: &Body,
    tolerance: Tolerance,
) -> Result<(), KernelError> {
    let operation = BooleanOperation::Removal;
    let unsupported =
        |reason: &'static str| KernelError::unsupported(Capability::Boolean(operation), reason);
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
    let (bottom, top) = (section_at(bounds.z0), section_at(bounds.z1));
    // Coincident cap ends and tools strictly outside the plate are refused before cellular fusion;
    // blind pockets stop inside the plate and are subtracted directly by `fuse`.
    let (tool_low, tool_high) = cylinder.z_range();
    let end_relief = radius * cylinder.axis.x.hypot(cylinder.axis.y);
    if end_relief <= tolerance.linear() {
        for end in [tool_low, tool_high] {
            if (end - bounds.z0).abs() <= tolerance.linear()
                || (end - bounds.z1).abs() <= tolerance.linear()
            {
                return Err(unsupported(
                    "a tool end lies in the plane of a plate cap: coincident faces are outside \
                     this closure",
                ));
            }
        }
    }
    if tool_high + end_relief < bounds.z0 - tolerance.linear()
        || tool_low - end_relief > bounds.z1 + tolerance.linear()
    {
        return Err(unsupported(
            "the tool lies entirely outside the plate along its axis, so it removes nothing",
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
    if reach.1 <= bounds.x0 + tolerance.linear()
        || reach.0 >= bounds.x1 - tolerance.linear()
        || reach.3 <= bounds.y0 + tolerance.linear()
        || reach.2 >= bounds.y1 - tolerance.linear()
    {
        return Err(unsupported(
            "the tool lies entirely outside the plate's outline, so it removes nothing",
        ));
    }
    let clearance = (reach.0 - bounds.x0)
        .min(bounds.x1 - reach.1)
        .min(reach.2 - bounds.y0)
        .min(bounds.y1 - reach.3);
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

/// Enforce the documented cylindrical boss/pocket/hole admission checks on a plate target.
pub(super) fn check_cylinder(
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

    // Conical tools are refused by name for cylindrical plate-feature commands.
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

    let up = Vector3::new(0.0, 0.0, 1.0);
    if cylinder.axis.dot(up).abs() < 1.0 - tolerance.angular() {
        return Err(unsupported(
            "the tool's axis is not perpendicular to the plate's caps: this closure builds a \
             cylinder standing on a face",
        ));
    }
    let (near, far) = cylinder.z_range();
    let SurfaceDef::Cylinder { origin, radius, .. } = cylinder.lateral else {
        return Err(unsupported(
            "the tool must be a cylinder: one cylindrical wall and two planar ends",
        ));
    };
    let centre = (origin.x, origin.y);

    if plate
        .bounds
        .touches_side_wall(centre, radius, tolerance.linear())
    {
        return Err(unsupported(
            "the cylinder is tangent to a side wall of the plate",
        ));
    }
    if plate.bounds.exits_side_wall(centre, radius) {
        return Err(unsupported(
            "the cylinder would exit through a side wall of the plate",
        ));
    }

    // Collect the horizontal planes this circle fits strictly inside: plate caps plus feature ends.
    let mut stack: Vec<f64> = vec![plate.bounds.z0, plate.bounds.z1];
    for feature in &plate.features {
        let Some(end) = feature.end() else {
            continue;
        };
        if xy_distance(centre, feature.centre()) + radius < feature.radius() - tolerance.linear() {
            stack.push(end);
        }
    }
    stack.sort_by(f64::total_cmp);
    stack.dedup_by(|one, other| (*one - *other).abs() <= tolerance.linear());

    for plane in &stack {
        if (near - plane).abs() <= tolerance.linear() || (far - plane).abs() <= tolerance.linear() {
            return Err(unsupported(
                "a tool end lies in the plane of a face: coincident faces are outside this \
                 closure",
            ));
        }
    }

    let crossed: Vec<f64> = stack
        .iter()
        .copied()
        .filter(|z| *z > near && *z < far)
        .collect();
    let below: Vec<f64> = stack.iter().copied().filter(|z| *z < near).collect();

    // Refuse features wider than a feature end plane they straddle.
    let too_wide = plate.features.iter().any(|feature| {
        feature.end().is_some_and(|end| {
            end > near
                && end < far
                && xy_distance(centre, feature.centre()) + radius
                    >= feature.radius() - tolerance.linear()
        })
    });
    if too_wide {
        return Err(unsupported(
            "a round feature opens on a face no bigger than itself: this closure needs its rim \
             inside the face it opens on",
        ));
    }

    // Refuse runs that cross a pocket floor where void lies above it.
    for level in &crossed {
        for feature in &plate.features {
            if let RoundFeature::Pocket {
                centre: pocket_centre,
                radius: pocket_radius,
                floor,
                ..
            } = *feature
                && (floor - level).abs() <= tolerance.linear()
                && xy_distance(centre, pocket_centre) + radius < pocket_radius - tolerance.linear()
            {
                return Err(unsupported(
                    "the feature would cross a pocket's floor, where there is no material: a \
                     feature is material from the face it opens on to the face it ends at",
                ));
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
        _ if below.is_empty() => {
            let Some(top) = crossed.last().copied() else {
                return Err(opens_on_nothing());
            };
            RoundFeature::Hole {
                centre,
                radius,
                top,
                bottom: plate.bounds.z0,
            }
        }
        _ => {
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
    };

    let mut grown = plate;
    grown.features.push(feature);
    check_planes(&grown, operation, tolerance)
}

/// Every rim must fit inside the horizontal face it opens on, and rims on one plane must not overlap.
fn check_planes(
    plate: &PlateLike,
    operation: BooleanOperation,
    tolerance: Tolerance,
) -> Result<(), KernelError> {
    let mut rims: Vec<(f64, (f64, f64), f64)> = Vec::new();
    for feature in &plate.features {
        for opening in feature.openings() {
            rims.push((opening, feature.centre(), feature.radius()));
        }
    }
    for &(height, centre, radius) in &rims {
        if plate.bounds.at_cap(height) {
            if !plate
                .bounds
                .contains_circle(centre, radius, tolerance.linear())
            {
                return Err(KernelError::unsupported(
                    Capability::Boolean(operation),
                    "a round feature does not fit inside the cap it opens on: this closure needs \
                     its rim strictly inside the face, away from the outline",
                ));
            }
        } else {
            let Some(outline) = plate
                .features
                .iter()
                .find(|feature| feature.end().is_some_and(|end| (end - height).abs() < 1e-9))
            else {
                return Err(KernelError::unsupported(
                    Capability::Boolean(operation),
                    "a round feature opens on a plane that is not a face of the body: a boss's \
                     top or a pocket's floor is the face it can open on",
                ));
            };
            if xy_distance(centre, outline.centre()) + radius
                >= outline.radius() - tolerance.linear()
            {
                return Err(KernelError::unsupported(
                    Capability::Boolean(operation),
                    "a round feature opens on a face no bigger than itself: this closure needs \
                     its rim inside the face it opens on",
                ));
            }
        }
    }
    for (index, &(height, centre, radius)) in rims.iter().enumerate() {
        for &(other_height, other_centre, other_radius) in rims.iter().skip(index + 1) {
            if (height - other_height).abs() > 1e-9 {
                continue;
            }
            if xy_distance(centre, other_centre) <= radius + other_radius + tolerance.linear() {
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

/// Whether two surfaces belong to one cylindrical (or identical conical) wall.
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
            let across = apart - one_axis * apart.dot(one_axis);
            across.length() <= tolerance.linear()
        }
        (SurfaceDef::Cone { .. }, SurfaceDef::Cone { .. }) => one == other,
        _ => false,
    }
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
    if tool.shells.len() != 1 {
        return Err(must_be_a_cylinder());
    }
    let mut ends: Vec<(Point3, Vector3)> = Vec::with_capacity(2);
    let mut lateral: Option<SurfaceDef> = None;
    for surface in &tool.surfaces {
        match surface {
            SurfaceDef::Plane { origin, normal } => ends.push((*origin, *normal)),
            SurfaceDef::Cylinder { .. } | SurfaceDef::Cone { .. } => match &lateral {
                Some(existing) if !same_wall(existing, surface, tolerance) => {
                    return Err(must_be_a_cylinder());
                }
                Some(_) => {}
                None => lateral = Some(surface.clone()),
            },
            SurfaceDef::Extrusion { .. }
            | SurfaceDef::Nurbs(_)
            | SurfaceDef::Sphere { .. }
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
