//! Single-pipeline solid Boolean facades for cylindrical and plate-drilling commands.
//!
//! Every solid Boolean entry point here enforces solid-only operands and its documented
//! admission checks, then delegates 100% of geometric splitting, classification, and shell
//! assembly to [`crate::fuse`] with zero legacy assemblers or secondary fallbacks.

mod admission;
mod bore;
mod plate;

pub use bore::OrientedHole;

use cadio_model::{Body, Plane, Point3, Profile, Tolerance, TopologyJournal};

use crate::capability::{BooleanOperation, Capability};
use crate::error::KernelError;
use crate::fuse::FuseResult;
use crate::solid_boolean::require_solids;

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
    require_solids(&[target], operation)?;
    let bounds = plate::plate_of(target, operation, target.tolerance.linear())?;
    union_rod(target, bounds, rod).map(|result| result.body)
}

/// Extend a Z-parallel rod past both stock faces, independent of the sketch axis.
pub fn union_rod_with_reach(
    target: &Body,
    hole: Hole,
    reach: f64,
) -> Result<FuseResult, KernelError> {
    let operation = BooleanOperation::Union;
    require_solids(&[target], operation)?;
    let bounds = plate::plate_of(target, operation, target.tolerance.linear())?;
    let rod = Rod::new(hole, bounds.z0 - reach, bounds.z1 + reach);
    union_rod(target, bounds, rod)
}

fn union_rod(
    target: &Body,
    bounds: plate::PlateBounds,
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
    let margin = target.tolerance.linear().max(radius * 1e-6);
    if !bounds.contains_circle((centre_x, centre_y), radius, margin) {
        return Err(KernelError::unsupported(
            Capability::Boolean(operation),
            "a rod that breaks the wall of the box is not implemented: the intersection would \
             not be a through cylinder",
        ));
    }
    // A rod that ends inside the box is a bump, whose cylinder would have to be
    // trimmed against a cap. Refused, not approximated by a full band.
    if !(rod.from_z < bounds.z0 - margin && rod.to_z > bounds.z1 + margin) {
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

/// Remove a cylindrical hole that passes entirely through a closed solid along Z.
///
/// Axis-aligned six-face rectangular plates use the fast plate admission path (preserving
/// notch refusal); any other valid closed solid is subtracted with an exact cylindrical tool
/// via the unified cellular boolean pipeline.
pub fn cut_through_hole(target: &Body, hole: Hole) -> Result<Body, KernelError> {
    cut_through_hole_journalled(target, hole).map(|result| result.body)
}

/// Drill the stock along Z and retain the lineage of its boundary for later edits.
pub fn cut_through_hole_journalled(target: &Body, hole: Hole) -> Result<FuseResult, KernelError> {
    let operation = BooleanOperation::Removal;
    require_solids(&[target], operation)?;
    bore::validate_hole_2d(hole)?;
    match plate::plate_of(target, operation, target.tolerance.linear()) {
        Ok(bounds) => {
            // A hole that breaks the wall is not a hole: it is a notch, which this
            // closure does not cover.
            let margin = target.tolerance.linear().max(hole.radius * 1e-6);
            if !bounds.contains_circle((hole.centre_x, hole.centre_y), hole.radius, margin) {
                return Err(KernelError::unsupported(
                    Capability::Boolean(operation),
                    "a hole that breaks the wall of the box is a notch, which is not implemented",
                ));
            }
            // Span the stock with both tool ends clear of the cap planes.
            let clearance = bounds.z1 - bounds.z0;
            let drill = Rod::new(hole, bounds.z0 - clearance, bounds.z1 + clearance);
            combine_rod(target, drill, operation)
        }
        Err(KernelError::Unsupported { .. }) => {
            bore::cut_general_through_hole_journalled(target, OrientedHole::from_hole(hole))
        }
        Err(other) => Err(other),
    }
}

/// Remove a cylindrical through-hole along an arbitrary axis from any closed valid solid.
pub fn cut_through_hole_along(target: &Body, hole: OrientedHole) -> Result<Body, KernelError> {
    cut_through_hole_along_journalled(target, hole).map(|result| result.body)
}

/// Drill a cylindrical through-hole along an arbitrary axis and retain topology lineage.
pub fn cut_through_hole_along_journalled(
    target: &Body,
    hole: OrientedHole,
) -> Result<FuseResult, KernelError> {
    bore::cut_general_through_hole_journalled(target, hole)
}

/// Remove the tool using cellular fusion. Plate drilling enforces cylindrical tool admission
/// on axis-aligned plates while supporting both through holes and blind pockets.
pub fn cut(target: &Body, tool: &Body) -> Result<Body, KernelError> {
    cut_journalled(target, tool).map(|(body, _)| body)
}

/// Cut and retain the cell decomposition's topology history.
pub fn cut_journalled(target: &Body, tool: &Body) -> Result<(Body, TopologyJournal), KernelError> {
    let operation = BooleanOperation::Removal;
    require_solids(&[target, tool], operation)?;
    let tolerance = Tolerance::for_scale(target.extent().max(tool.extent()));
    let plate_tol = Tolerance::for_scale(target.extent());
    if plate::uses_round_surfaces(target)
        && plate::uses_round_surfaces(tool)
        && let Ok(bounds) = plate::plate_of(target, operation, plate_tol.linear())
    {
        admission::check_drill(bounds, target, tool, plate_tol)?;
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

/// Check the cylindrical-feature admission rules, then delegate directly to cellular fusion.
pub fn combine_cylinder(
    target: &Body,
    tool: &Body,
    operation: BooleanOperation,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    require_solids(&[target, tool], operation)?;
    match plate::read_plate(target, operation, tolerance) {
        Err(error) if target.shells.len() != 1 => return Err(error),
        Ok(plate)
            if plate::uses_round_surfaces(tool)
                || !crate::solid_boolean::is_closed_manifold(tool) =>
        {
            admission::check_cylinder(plate, tool, operation, tolerance)?;
        }
        _ => {}
    }
    crate::fuse::general_fuse(target, tool, operation, tolerance).map(|result| result.body)
}
